//! Hotplug supervisor, reader threads, and the public gamepad service.

use super::GamepadEvent;
use super::context::{OutputLedger, PadContext, QueuedItem};
use super::discovery::hotplug_diff;
use super::handoff::{ModeHandoff, Outgoing};
use super::navi::NaviRuntime;
use super::presets::{binding_map_for, has_gamepad_input, record_controller};
use super::reader::{ReaderLoopArgs, reader_loop};
use super::shared::{
    DeviceCandidate, DiscoverySnapshot, NodeId, discover_snapshot, resolve_identity,
};
use super::status::{
    GamepadDeviceStatus, GamepadDiscoveryError, GamepadDiscoveryStatus, GamepadLive, GamepadShared,
    GamepadSharedState, GamepadStatus, build_status, gamepad_publisher_loop,
    live_session_is_active,
};
use crate::config::{GamepadConfig, GamepadHints, GamepadMode, GamepadPreset};
use crate::wake::{WakeHandle, WakePipe};
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use evdev::Device;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const HOTPLUG_POLL_INTERVAL: Duration = Duration::from_millis(500);
const HOTPLUG_INOTIFY_FALLBACK: Duration = Duration::from_secs(60);
const READER_RETRY_BACKOFF: Duration = Duration::from_secs(2);
/// How long every controller must stay gone before `reset_on_disconnect`
/// returns the requested mode to `gamepad.mode.default`. A radio dropout, a
/// power cycle, a cable swap, and FlyDigi configuration access all remove the
/// pad for a few seconds and bring it back.
pub(super) const DISCONNECT_RESET_GRACE: Duration = Duration::from_secs(10);
const MAX_DISCOVERY_ERRORS: usize = 8;

/// Non-blocking Linux `inotify` watcher for `/dev/input` hotplug events.
struct InputDirWatcher {
    fd: OwnedFd,
    watching_by_id: bool,
}

impl InputDirWatcher {
    fn new(dirs: &[&Path]) -> Option<Self> {
        let raw = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if raw < 0 {
            return None;
        }
        // SAFETY: `raw` is a fresh valid file descriptor returned by `inotify_init1`.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let mut added = false;
        for dir in dirs {
            if add_inotify_watch(&fd, dir) {
                added = true;
            }
        }
        if !added {
            return None;
        }
        let watching_by_id = add_inotify_watch(&fd, Path::new("/dev/input/by-id"));
        Some(Self { fd, watching_by_id })
    }

    fn ensure_by_id_watch(&mut self) {
        if !self.watching_by_id {
            self.watching_by_id = add_inotify_watch(&self.fd, Path::new("/dev/input/by-id"));
        }
    }

    fn drain(&self) {
        let mut buf = [0u8; 4096];
        loop {
            let n = unsafe { libc::read(self.fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
        }
    }
}

fn add_inotify_watch(fd: &OwnedFd, path: &Path) -> bool {
    let Ok(cpath) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mask = libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_MOVED_TO
        | libc::IN_MOVED_FROM
        | libc::IN_ATTRIB;
    let wd = unsafe { libc::inotify_add_watch(fd.as_raw_fd(), cpath.as_ptr(), mask) };
    wd >= 0
}

fn paths_under_dev_input(configured: &[String]) -> bool {
    configured.iter().all(|raw| {
        let trimmed = raw.trim();
        trimmed.is_empty() || Path::new(trimmed).starts_with("/dev/input")
    })
}

struct SupervisorExit {
    had_active: bool,
    away_for: Option<Duration>,
}

/// A running gamepad hotplug watcher.
///
/// Dropping the service stops the watcher and joins every reader. The receiver
/// is drained by the daemon loop after it is woken.
pub struct GamepadService {
    rx: Receiver<QueuedItem>,
    outputs: Mutex<OutputLedger>,
    shared: GamepadShared,
    default_mode: GamepadMode,
    supervisor_wake: Option<WakeHandle>,
    supervisor: Option<JoinHandle<SupervisorExit>>,
    publisher: Option<JoinHandle<()>>,
}

/// Centrally retire a stopped or panicked reader's registration and output ownership.
pub(super) fn retire_reader_source(source: &str, shared: &GamepadShared, tx: &Sender<QueuedItem>) {
    let mut removed = false;
    if let Ok(mut state) = shared.state.lock() {
        removed |= state.readers.remove(source).is_some();
        state.reader_wakes.remove(source);
        removed |= state.live.remove(source).is_some();
    }
    let _ = tx.send(QueuedItem::SourceClosed {
        source: source.to_string(),
    });
    if removed {
        let _ = shared.live_notify.try_send(());
    }
    shared.wake.wake();
}

/// Ensures reader exit—including panic unwind—retires registration and held outputs.
struct ReaderCleanupGuard {
    source: String,
    shared: GamepadShared,
    tx: Sender<QueuedItem>,
    supervisor_wake: Option<WakeHandle>,
}

impl Drop for ReaderCleanupGuard {
    fn drop(&mut self) {
        retire_reader_source(&self.source, &self.shared, &self.tx);
        if let Some(wake) = &self.supervisor_wake {
            wake.wake();
        }
    }
}

struct ActiveReader {
    stop: Arc<AtomicBool>,
    wake: Option<WakeHandle>,
    handle: JoinHandle<()>,
    path: PathBuf,
    name: String,
    preset: GamepadPreset,
    vendor: u16,
    product: u16,
    hints: GamepadHints,
}

/// Pure hotplug reconciliation state machine, decoupled from evdev and OS threads.
///
/// Tracks debounce, retry backoff, per-device failure logging, skipped devices,
/// and disconnect-mode-reset state so hotplug behavior can be tested deterministically.
pub(super) struct SupervisorState {
    first_scan: bool,
    seen_previous: HashSet<NodeId>,
    retry_at: HashMap<NodeId, Instant>,
    failures: HashSet<NodeId>,
    skipped: HashSet<NodeId>,
    had_active: bool,
    /// Since when no controller has been connected, after one was.
    disconnected_since: Option<Instant>,
    /// Away time carried across a daemon restart before `disconnected_since`.
    disconnected_prior: Duration,
}

impl Default for SupervisorState {
    fn default() -> Self {
        Self::new()
    }
}

pub(super) struct SupervisorPlan {
    pub(super) stop_nodes: Vec<NodeId>,
    pub(super) start_candidates: Vec<DeviceCandidate>,
    pub(super) desired_empty: bool,
    pub(super) discovery: GamepadDiscoveryStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StartOutcome {
    Started,
    Skipped,
    Failed,
}

pub(super) struct StartRecord {
    pub(super) log_failure: bool,
    pub(super) error: Option<GamepadDiscoveryError>,
}

fn push_bounded_error(errors: &mut Vec<GamepadDiscoveryError>, error: GamepadDiscoveryError) {
    errors.push(error);
    if errors.len() > MAX_DISCOVERY_ERRORS {
        let keep = errors.len() - MAX_DISCOVERY_ERRORS;
        errors.drain(0..keep);
    }
}

impl SupervisorState {
    pub(super) fn new() -> Self {
        Self {
            first_scan: true,
            seen_previous: HashSet::new(),
            retry_at: HashMap::new(),
            failures: HashSet::new(),
            skipped: HashSet::new(),
            had_active: false,
            disconnected_since: None,
            disconnected_prior: Duration::ZERO,
        }
    }

    /// Seed the state machine from a stopping daemon's handoff so a restart
    /// while a controller is away continues the remaining disconnect grace
    /// instead of freezing or restarting it.
    pub(super) fn from_restart(had_active: bool, away_for: Option<Duration>, now: Instant) -> Self {
        let disconnected_prior = away_for.unwrap_or(Duration::ZERO);
        let disconnected_since = (had_active && away_for.is_some()).then_some(now);
        Self {
            had_active,
            disconnected_since,
            disconnected_prior,
            ..Self::new()
        }
    }

    pub(super) fn disconnect_away_duration(&self, now: Instant) -> Option<Duration> {
        self.disconnected_since.map(|since| {
            self.disconnected_prior
                .saturating_add(now.saturating_duration_since(since))
        })
    }

    /// Reconcile a fresh discovery snapshot against the currently running and
    /// recently finished reader nodes at virtual time `now`.
    pub(super) fn reconcile(
        &mut self,
        snap: DiscoverySnapshot,
        mode: &str,
        active_nodes: &HashSet<NodeId>,
        finished_nodes: &[NodeId],
        now: Instant,
    ) -> SupervisorPlan {
        let accepted_count = snap.candidates.len();
        let current_nodes: HashSet<NodeId> =
            snap.candidates.iter().map(|c| c.node.clone()).collect();
        // Accept all candidates immediately on the first startup scan; every
        // subsequent scan requires a candidate to appear in two consecutive
        // cycles so transient udev/USB churn does not spawn throwaway readers.
        // Using an explicit `first_scan` flag prevents an empty scan (all pads
        // unplugged) from disabling debounce on the next plug event.
        let desired_candidates: Vec<DeviceCandidate> = snap
            .candidates
            .into_iter()
            .filter(|c| self.first_scan || self.seen_previous.contains(&c.node))
            .collect();
        self.first_scan = false;
        self.seen_previous = current_nodes;

        let desired_set: HashSet<NodeId> =
            desired_candidates.iter().map(|c| c.node.clone()).collect();

        let mut errors = snap.errors;
        if errors.len() > MAX_DISCOVERY_ERRORS {
            let keep = errors.len() - MAX_DISCOVERY_ERRORS;
            errors.drain(0..keep);
        }

        self.retry_at.retain(|node, _| desired_set.contains(node));
        self.failures.retain(|node| desired_set.contains(node));
        self.skipped.retain(|node| desired_set.contains(node));

        let finished_set: HashSet<&NodeId> = finished_nodes.iter().collect();
        for node in finished_nodes {
            if desired_set.contains(node) {
                self.retry_at
                    .insert(node.clone(), now + READER_RETRY_BACKOFF);
                push_bounded_error(
                    &mut errors,
                    GamepadDiscoveryError {
                        kind: "reader_exited".to_string(),
                        path: node.path.display().to_string(),
                    },
                );
            }
        }

        let remaining_active: HashSet<NodeId> = active_nodes
            .iter()
            .filter(|node| !finished_set.contains(node))
            .cloned()
            .collect();
        let desired_nodes: Vec<NodeId> =
            desired_candidates.iter().map(|c| c.node.clone()).collect();
        let (start_nodes, stop_nodes) = hotplug_diff(&desired_nodes, &remaining_active);
        let start_set: HashSet<NodeId> = start_nodes.into_iter().collect();

        for node in &stop_nodes {
            self.retry_at.remove(node);
            self.failures.remove(node);
            self.skipped.remove(node);
        }

        let start_candidates = desired_candidates
            .into_iter()
            .filter(|cand| {
                let node = &cand.node;
                start_set.contains(node)
                    && !self.skipped.contains(node)
                    && !self.retry_at.get(node).is_some_and(|until| now < *until)
            })
            .collect();

        SupervisorPlan {
            stop_nodes,
            start_candidates,
            desired_empty: desired_set.is_empty(),
            discovery: GamepadDiscoveryStatus {
                mode: mode.to_string(),
                last_scan_ms: snap.scan_ms,
                candidates: accepted_count + snap.rejected,
                accepted: accepted_count,
                rejected: snap.rejected,
                errors,
            },
        }
    }

    pub(super) fn record_start_result(
        &mut self,
        node: &NodeId,
        display_path: &Path,
        outcome: StartOutcome,
        now: Instant,
    ) -> StartRecord {
        match outcome {
            StartOutcome::Started => {
                self.had_active = true;
                self.retry_at.remove(node);
                self.failures.remove(node);
                self.skipped.remove(node);
                StartRecord {
                    log_failure: false,
                    error: None,
                }
            }
            StartOutcome::Skipped => {
                self.retry_at.remove(node);
                self.failures.remove(node);
                self.skipped.insert(node.clone());
                StartRecord {
                    log_failure: false,
                    error: None,
                }
            }
            StartOutcome::Failed => {
                let first_failure = self.failures.insert(node.clone());
                self.retry_at
                    .insert(node.clone(), now + READER_RETRY_BACKOFF);
                StartRecord {
                    log_failure: first_failure,
                    error: Some(GamepadDiscoveryError {
                        kind: "open_failed".to_string(),
                        path: display_path.display().to_string(),
                    }),
                }
            }
        }
    }

    /// Whether the supervisor should reset the requested mode back to
    /// `gamepad.mode.default`: the last active controller disconnected, and
    /// none came back within [`DISCONNECT_RESET_GRACE`].
    pub(super) fn should_reset_mode(
        &mut self,
        active_is_empty: bool,
        desired_is_empty: bool,
        reset_on_disconnect: bool,
        now: Instant,
    ) -> bool {
        if !(self.had_active && active_is_empty && desired_is_empty && reset_on_disconnect) {
            self.disconnected_since = None;
            self.disconnected_prior = Duration::ZERO;
            return false;
        }
        let since = *self.disconnected_since.get_or_insert(now);
        let away = self
            .disconnected_prior
            .saturating_add(now.saturating_duration_since(since));
        if away < DISCONNECT_RESET_GRACE {
            return false;
        }
        self.disconnected_since = None;
        self.disconnected_prior = Duration::ZERO;
        self.had_active = false;
        true
    }

    /// How long the supervisor should sleep before its next scan.
    ///
    /// With Linux `inotify` watching `/dev/input`, an idle supervisor sleeps up
    /// to 60s instead of polling at 10 Hz unless a newly seen device still
    /// needs a debounce confirmation scan, a failed open is in retry backoff, or
    /// a disconnected pad still has time to come back.
    pub(super) fn next_wait(
        &self,
        has_inotify: bool,
        active_nodes: &HashSet<NodeId>,
        now: Instant,
    ) -> Duration {
        let pending_debounce = self.seen_previous.iter().any(|node| {
            !active_nodes.contains(node)
                && !self.skipped.contains(node)
                && !self.retry_at.contains_key(node)
        });
        if pending_debounce {
            return HOTPLUG_POLL_INTERVAL;
        }
        let retry_wait = self
            .retry_at
            .values()
            .copied()
            .chain(self.disconnected_since.map(|since| {
                since + DISCONNECT_RESET_GRACE.saturating_sub(self.disconnected_prior)
            }))
            .map(|until| until.saturating_duration_since(now))
            .min();
        let base = if has_inotify {
            HOTPLUG_INOTIFY_FALLBACK
        } else {
            HOTPLUG_POLL_INTERVAL
        };
        match retry_wait {
            Some(wait) => base.min(wait.max(Duration::from_millis(10))),
            None => base,
        }
    }
}

impl GamepadService {
    /// Start the hotplug watcher when the feature is enabled.
    ///
    /// Configuration errors are already rejected by `Config::validate`, so a
    /// failure here is only logged. An absent, unreadable, or unplugged device
    /// must not stop the daemon; the watcher retries while it stays present.
    pub fn start(
        config: &GamepadConfig,
        wake: WakeHandle,
        hub: Option<Arc<crate::subscribe::SubscriptionHub>>,
    ) -> Option<Self> {
        Self::start_with_handoff(config, wake, hub, None)
    }

    /// Start the hotplug watcher, consuming any restart handoff from a
    /// stopping daemon in the same Niri session.
    pub fn start_with_handoff(
        config: &GamepadConfig,
        wake: WakeHandle,
        hub: Option<Arc<crate::subscribe::SubscriptionHub>>,
        handoff: Option<&ModeHandoff>,
    ) -> Option<Self> {
        // Consume any prior handoff even when gamepad input is disabled now,
        // so re-enabling it later starts cleanly in the configured default.
        let restored =
            handoff.and_then(|h| h.take(config.mode.default, config.mode.reset_on_disconnect));
        if !config.enabled {
            return None;
        }
        let combo_codes = match config.open_combo_codes() {
            Ok(codes) => codes,
            Err(error) => {
                tracing::error!(%error, "gamepad open combo is invalid; gamepad input disabled");
                return None;
            }
        };
        let navi = match NaviRuntime::from_config(config) {
            Ok(navi) => Arc::new(navi),
            Err(error) => {
                tracing::error!(%error, "gamepad navi config is invalid; gamepad input disabled");
                return None;
            }
        };
        // Releases must never be dropped or block a reader being joined.
        let (tx, rx) = unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let default_mode = navi.default_mode;
        let initial_mode = restored.map_or(default_mode, |r| r.mode);
        let initial_supervisor = restored.map(|r| (r.had_pad, r.away_for));
        let context =
            PadContext::new(initial_mode).with_studio_navigation(config.studio_navigation);
        let initial_generation = context.generation;
        let initial_revision = context.revision;
        let discovery = GamepadDiscoveryStatus {
            mode: if config.devices.is_empty() {
                "automatic".to_string()
            } else {
                "explicit".to_string()
            },
            last_scan_ms: 0,
            candidates: 0,
            accepted: 0,
            rejected: 0,
            errors: Vec::new(),
        };
        let preset = config.preset;
        let open_combo = !combo_codes.is_empty();
        // Bounded(1): readers only signal "live state changed"; extra
        // signals while one is pending add nothing.
        let (live_notify, notify_rx) = bounded::<()>(1);
        let shared = GamepadShared {
            stop,
            generation: Arc::new(AtomicU64::new(initial_generation)),
            revision: Arc::new(AtomicU64::new(initial_revision)),
            state: Arc::new(Mutex::new(GamepadSharedState {
                context,
                readers: HashMap::new(),
                reader_wakes: HashMap::new(),
                connected: Vec::new(),
                live: HashMap::new(),
                discovery,
            })),
            hints: config.button_glyphs,
            preset,
            open_combo,
            live_notify: live_notify.clone(),
            wake: wake.clone(),
        };
        let config = Arc::new(config.clone());
        let combo_codes = Arc::new(combo_codes);
        let publisher = hub.and_then(|hub| {
            let notify_rx = notify_rx;
            let shared = shared.clone();
            thread::Builder::new()
                .name("niri-xmb-gamepad-publisher".into())
                .spawn(move || gamepad_publisher_loop(hub, notify_rx, shared))
                .map_err(|error| {
                    tracing::error!(%error, "failed to start gamepad publisher; live stream disabled");
                })
                .ok()
        });
        let supervisor_pipe = WakePipe::new().ok();
        let supervisor_wake = supervisor_pipe.as_ref().map(WakePipe::handle);
        let supervisor = {
            let tx = tx.clone();
            let shared = shared.clone();
            let wake_handle = supervisor_wake.clone();
            thread::Builder::new()
                .name("niri-xmb-gamepad-hotplug".into())
                .spawn(move || {
                    supervisor_loop(SupervisorLoopArgs {
                        config,
                        combo_codes,
                        navi,
                        shared,
                        tx,
                        wake_pipe: supervisor_pipe,
                        supervisor_wake: wake_handle,
                        initial_supervisor,
                    })
                })
        };
        match supervisor {
            Ok(handle) => Some(Self {
                rx,
                outputs: Mutex::new(OutputLedger::default()),
                shared,
                default_mode,
                supervisor_wake,
                supervisor: Some(handle),
                publisher,
            }),
            Err(error) => {
                tracing::error!(
                    %error,
                    "failed to start gamepad hotplug watcher; gamepad input disabled"
                );
                None
            }
        }
    }

    /// Current game/navi mode.
    pub fn mode(&self) -> GamepadMode {
        self.shared.state.lock().unwrap().context.mode()
    }

    /// Current mode, configured preset, combo availability, and reader count.
    pub fn status(&self) -> GamepadStatus {
        build_status(&self.shared)
    }

    pub fn set_context(&self, focus: Option<(u64, String)>, popup: bool) {
        let mut state = self.shared.state.lock().unwrap();
        let prev_generation = state.context.generation;
        let prev_revision = state.context.revision;
        state.context.focus(focus, popup);
        let generation_changed = prev_generation != state.context.generation;
        let revision_changed = prev_revision != state.context.revision;
        if revision_changed {
            self.shared.publish_context(&state.context);
            state.wake_all_readers();
        }
        drop(state);
        if generation_changed {
            let _ = self.shared.live_notify.try_send(());
        }
    }

    pub fn default_controls(&self, enabled: Option<bool>) -> bool {
        let mut state = self.shared.state.lock().unwrap();
        if let Some(enabled) = enabled {
            state.context.defaults(enabled);
            self.shared.publish_context(&state.context);
            state.wake_all_readers();
        }
        let active = state.context.default_controls;
        drop(state);
        let _ = self.shared.live_notify.try_send(());
        self.shared.wake.wake();
        active
    }

    pub fn try_recv(&self) -> Option<GamepadEvent> {
        loop {
            let generation = self.shared.generation();
            let mut outputs = self.outputs.lock().unwrap();
            if let Some(event) = outputs.next_release(generation) {
                return Some(event);
            }
            match self.rx.try_recv().ok()? {
                QueuedItem::Event(queued) => {
                    if let Some(event) = outputs.accept(queued, generation) {
                        return Some(event);
                    }
                }
                QueuedItem::SourceClosed { source } => {
                    outputs.release_source(&source);
                }
            }
        }
    }
    fn stop_supervisor(&mut self) -> Option<SupervisorExit> {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Ok(state) = self.shared.state.lock() {
            state.wake_all_readers();
        }
        if let Some(wake) = &self.supervisor_wake {
            wake.wake();
        }
        let _ = self.shared.live_notify.try_send(());
        self.supervisor.take().and_then(|handle| handle.join().ok())
    }

    /// Stop the hotplug supervisor and write the current requested pad mode
    /// and disconnect grace state for the replacement daemon.
    pub fn save_handoff(&mut self, handoff: &ModeHandoff) {
        let exit = self.stop_supervisor();
        let mode = self
            .shared
            .state
            .lock()
            .map(|state| state.context.requested)
            .unwrap_or(self.default_mode);
        let (had_pad, away_for) = exit.map_or((false, None), |e| (e.had_active, e.away_for));
        handoff.store(Outgoing {
            mode,
            default: self.default_mode,
            had_pad,
            away_for,
        });
    }
}

impl Drop for GamepadService {
    fn drop(&mut self) {
        let _ = self.stop_supervisor();
        let _ = self.shared.live_notify.try_send(());
        if let Some(publisher) = self.publisher.take() {
            let _ = publisher.join();
        }
    }
}

fn apply_disconnect_reset(state: &mut GamepadSharedState, default_mode: GamepadMode) -> bool {
    state.context.reset_requested_to(default_mode)
}

struct SupervisorLoopArgs {
    config: Arc<GamepadConfig>,
    combo_codes: Arc<HashSet<u16>>,
    navi: Arc<NaviRuntime>,
    shared: GamepadShared,
    tx: Sender<QueuedItem>,
    wake_pipe: Option<WakePipe>,
    supervisor_wake: Option<WakeHandle>,
    initial_supervisor: Option<(bool, Option<Duration>)>,
}

fn supervisor_loop(args: SupervisorLoopArgs) -> SupervisorExit {
    let SupervisorLoopArgs {
        config,
        combo_codes,
        navi,
        shared,
        tx,
        wake_pipe,
        supervisor_wake,
        initial_supervisor,
    } = args;
    let mut active: HashMap<NodeId, ActiveReader> = HashMap::new();
    let mut supervisor = match initial_supervisor {
        Some((had_active, away_for)) => {
            SupervisorState::from_restart(had_active, away_for, Instant::now())
        }
        None => SupervisorState::new(),
    };
    let mut watcher = if paths_under_dev_input(&config.devices) {
        InputDirWatcher::new(&[Path::new("/dev/input")])
    } else {
        None
    };
    let mode = if config.devices.is_empty() {
        "automatic"
    } else {
        "explicit"
    };
    tracing::info!(
        combo = combo_codes.len(),
        mode = ?navi.default_mode,
        "gamepad hotplug watcher started"
    );

    while !shared.stop.load(Ordering::Relaxed) {
        let snap = discover_snapshot(&config.devices);
        let finished: Vec<NodeId> = active
            .iter()
            .filter(|(_, reader)| reader.handle.is_finished())
            .map(|(node, _)| node.clone())
            .collect();
        let active_nodes: HashSet<NodeId> = active.keys().cloned().collect();
        let now = Instant::now();
        let mut plan = supervisor.reconcile(snap, mode, &active_nodes, &finished, now);

        for node in finished {
            if let Some(reader) = active.remove(&node) {
                let source = reader.path.display().to_string();
                let panicked = reader.handle.join().is_err();
                retire_reader_source(&source, &shared, &tx);
                if panicked {
                    tracing::error!(path = %node.path.display(), "gamepad reader panicked");
                } else {
                    tracing::info!(path = %node.path.display(), "gamepad reader stopped");
                }
            }
        }

        for node in plan.stop_nodes {
            if let Some(reader) = active.remove(&node) {
                let source = reader.path.display().to_string();
                reader.stop.store(true, Ordering::Relaxed);
                if let Some(wake) = &reader.wake {
                    wake.wake();
                }
                let _ = reader.handle.join();
                retire_reader_source(&source, &shared, &tx);
                tracing::info!(path = %node.path.display(), "gamepad disconnected");
            }
        }

        for cand in plan.start_candidates {
            let node = &cand.node;
            let path = &cand.display_path;
            let attempt_now = Instant::now();
            match start_reader(
                path,
                &config,
                &combo_codes,
                &navi,
                &shared,
                &tx,
                supervisor_wake.clone(),
            ) {
                Ok(Some(reader)) => {
                    active.insert(node.clone(), reader);
                    supervisor.record_start_result(node, path, StartOutcome::Started, attempt_now);
                }
                Ok(None) => {
                    supervisor.record_start_result(node, path, StartOutcome::Skipped, attempt_now);
                }
                Err(error) => {
                    let record = supervisor.record_start_result(
                        node,
                        path,
                        StartOutcome::Failed,
                        attempt_now,
                    );
                    if record.log_failure {
                        tracing::warn!(
                            path = %node.path.display(),
                            %error,
                            "cannot start gamepad reader; will retry"
                        );
                    }
                    if let Some(err) = record.error {
                        push_bounded_error(&mut plan.discovery.errors, err);
                    }
                }
            }
        }

        let mut next_connected: Vec<GamepadDeviceStatus> = active
            .values()
            .map(|reader| GamepadDeviceStatus {
                path: reader.path.display().to_string(),
                name: reader.name.clone(),
                preset: reader.preset,
                vendor: reader.vendor,
                product: reader.product,
                hints: reader.hints,
            })
            .collect();
        next_connected.sort_by(|a, b| a.path.cmp(&b.path));
        let reader_paths: Vec<String> = active
            .values()
            .map(|reader| reader.path.display().to_string())
            .collect();
        let reset_mode = supervisor.should_reset_mode(
            active.is_empty(),
            plan.desired_empty,
            navi.reset_on_disconnect,
            Instant::now(),
        );

        let mut notify_live = false;
        let mut wake_daemon = false;
        if let Ok(mut state) = shared.state.lock() {
            state.discovery = plan.discovery;
            if state.connected != next_connected {
                state.connected = next_connected;
                notify_live = true;
            }
            let prev_readers = state.readers.len();
            state
                .readers
                .retain(|path, _| live_session_is_active(path, &reader_paths));
            if state.readers.len() != prev_readers {
                notify_live = true;
            }
            state
                .live
                .retain(|path, _| live_session_is_active(path, &reader_paths));
            if reset_mode && apply_disconnect_reset(&mut state, navi.default_mode) {
                shared.publish_context(&state.context);
                state.wake_all_readers();
                wake_daemon = true;
                notify_live = true;
            }
        }
        if notify_live {
            let _ = shared.live_notify.try_send(());
        }
        if wake_daemon {
            shared.wake.wake();
        }

        let active_after: HashSet<NodeId> = active.keys().cloned().collect();
        let wait = supervisor.next_wait(watcher.is_some(), &active_after, Instant::now());
        wait_for_hotplug_or_stop(wait, wake_pipe.as_ref(), watcher.as_mut(), &shared.stop);
    }

    for (node, reader) in active.drain() {
        let source = reader.path.display().to_string();
        reader.stop.store(true, Ordering::Relaxed);
        if let Some(wake) = &reader.wake {
            wake.wake();
        }
        let _ = reader.handle.join();
        retire_reader_source(&source, &shared, &tx);
        tracing::debug!(path = %node.path.display(), "gamepad reader stopped");
    }
    if let Ok(mut state) = shared.state.lock() {
        state.connected.clear();
        state.live.clear();
        state.readers.clear();
    }
    tracing::info!("gamepad hotplug watcher stopped");
    SupervisorExit {
        had_active: supervisor.had_active,
        away_for: supervisor.disconnect_away_duration(Instant::now()),
    }
}

fn wait_for_hotplug_or_stop(
    wait: Duration,
    wake_pipe: Option<&WakePipe>,
    watcher: Option<&mut InputDirWatcher>,
    stop: &AtomicBool,
) {
    if stop.load(Ordering::Relaxed) {
        return;
    }
    let ts = Timespec {
        tv_sec: wait.as_secs().try_into().unwrap_or(i64::MAX),
        tv_nsec: wait.subsec_nanos().into(),
    };
    match (wake_pipe, watcher) {
        (Some(pipe), Some(dir_watcher)) => {
            let pipe_fd = pipe.as_fd();
            let inotify_fd = dir_watcher.fd.as_fd();
            let mut fds = [
                PollFd::new(&pipe_fd, PollFlags::IN),
                PollFd::new(&inotify_fd, PollFlags::IN),
            ];
            if poll(&mut fds, Some(&ts)).is_ok() {
                if fds[0].revents().contains(PollFlags::IN) {
                    pipe.drain();
                }
                if fds[1].revents().contains(PollFlags::IN) {
                    dir_watcher.drain();
                    dir_watcher.ensure_by_id_watch();
                }
            }
        }
        (Some(pipe), None) => {
            let pipe_fd = pipe.as_fd();
            let mut fds = [PollFd::new(&pipe_fd, PollFlags::IN)];
            if poll(&mut fds, Some(&ts)).is_ok() && fds[0].revents().contains(PollFlags::IN) {
                pipe.drain();
            }
        }
        (None, Some(dir_watcher)) => {
            let inotify_fd = dir_watcher.fd.as_fd();
            let mut fds = [PollFd::new(&inotify_fd, PollFlags::IN)];
            if poll(&mut fds, Some(&ts)).is_ok() && fds[0].revents().contains(PollFlags::IN) {
                dir_watcher.drain();
                dir_watcher.ensure_by_id_watch();
            }
        }
        (None, None) => {
            thread::sleep(wait.min(HOTPLUG_POLL_INTERVAL));
        }
    }
}

fn start_reader(
    path: &Path,
    config: &GamepadConfig,
    combo_codes: &HashSet<u16>,
    navi: &NaviRuntime,
    shared: &GamepadShared,
    tx: &Sender<QueuedItem>,
    supervisor_wake: Option<WakeHandle>,
) -> Result<Option<ActiveReader>> {
    let device =
        Device::open(path).with_context(|| format!("cannot open gamepad {}", path.display()))?;
    device
        .set_nonblocking(true)
        .with_context(|| format!("cannot make gamepad nonblocking: {}", path.display()))?;
    let name = device.name().unwrap_or("unknown").to_string();
    let input_id = device.input_id();
    let (vendor, product) = (input_id.vendor(), input_id.product());
    let has_face_buttons = device.supported_keys().is_some_and(|keys| {
        keys.contains(evdev::KeyCode::BTN_SOUTH) && keys.contains(evdev::KeyCode::BTN_EAST)
    });
    let (preset, hints) = resolve_identity(
        config.preset,
        &path.display().to_string(),
        &name,
        vendor,
        has_face_buttons,
    );
    record_controller(path, &device, preset);
    let bindings = binding_map_for(config)
        .with_context(|| format!("gamepad bindings for {}", path.display()))?;
    if !config.rescue_combo && !has_gamepad_input(&bindings, combo_codes) && !navi.has_input() {
        tracing::warn!(path = %path.display(), "gamepad has no configured input; skipping");
        return Ok(None);
    }
    let binding_count = bindings.len();
    let shared = shared.clone();
    let live_key = path.display().to_string();
    let reader_stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&reader_stop);
    let thread_path = path.to_path_buf();
    let tx = tx.clone();
    let mut config_owned = config.clone();
    config_owned.button_glyphs = if config.button_glyphs == GamepadHints::Auto {
        hints
    } else {
        config.button_glyphs
    };
    let reader_pipe = WakePipe::new().ok();
    let reader_wake = reader_pipe.as_ref().map(WakePipe::handle);
    let thread_wake = reader_wake.clone();
    let handle = thread::Builder::new()
        .name("niri-xmb-gamepad".into())
        .spawn(move || {
            let _cleanup = ReaderCleanupGuard {
                source: live_key.clone(),
                shared: shared.clone(),
                tx: tx.clone(),
                supervisor_wake,
            };
            if let Ok(mut state) = shared.state.lock() {
                state.live.insert(live_key.clone(), GamepadLive::default());
                if let Some(wake) = thread_wake {
                    state.reader_wakes.insert(live_key.clone(), wake);
                }
            }
            let _ = shared.live_notify.try_send(());
            reader_loop(
                ReaderLoopArgs {
                    path: thread_path,
                    device,
                    preset,
                    config: config_owned,
                    stop: thread_stop,
                    tx,
                    wake_pipe: reader_pipe,
                },
                &shared,
            );
        })
        .context("failed to spawn gamepad reader")?;
    tracing::info!(
        path = %path.display(),
        name = %name,
        preset = ?preset,
        bindings = binding_count,
        "gamepad reader enabled"
    );
    Ok(Some(ActiveReader {
        stop: reader_stop,
        wake: reader_wake,
        handle,
        path: path.to_path_buf(),
        name,
        preset,
        vendor,
        product,
        hints,
    }))
}

#[cfg(test)]
mod tests {
    use super::super::context::QueuedEvent;
    use super::*;
    use crate::wake::WakePipe;
    use std::collections::BTreeSet;

    struct SimRng(u64);

    impl SimRng {
        fn new(seed: u64) -> Self {
            Self(seed.wrapping_add(0x9e37_79b9_7f4a_7c15))
        }

        fn next_u64(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        fn range_usize(&mut self, upper: usize) -> usize {
            if upper == 0 {
                0
            } else {
                (self.next_u64() as usize) % upper
            }
        }

        fn chance(&mut self, numerator: u64, denominator: u64) -> bool {
            (self.next_u64() % denominator) < numerator
        }
    }

    fn sim_candidate(idx: usize) -> DeviceCandidate {
        let path = PathBuf::from(format!("/dev/input/event{idx}"));
        let display_path =
            PathBuf::from(format!("/dev/input/by-id/usb-SimPad_{idx}-event-joystick"));
        DeviceCandidate {
            node: NodeId {
                path,
                dev: format!("13:{}", 64 + idx),
                sysfs: PathBuf::from(format!("/sys/class/input/event{idx}/device")),
            },
            display_path,
        }
    }

    #[test]
    fn disabled_gamepad_does_not_start_a_service() {
        let wake = WakePipe::new().unwrap().handle();
        assert!(
            GamepadService::start(
                &GamepadConfig {
                    enabled: false,
                    ..GamepadConfig::default()
                },
                wake,
                None
            )
            .is_none()
        );
    }

    #[test]
    fn default_gamepad_config_does_not_start_a_service() {
        let wake = WakePipe::new().unwrap().handle();
        let default = GamepadConfig::default();
        assert!(!default.enabled);
        assert!(GamepadService::start(&default, wake, None).is_none());
    }

    #[test]
    fn debounce_still_applies_after_all_devices_unplug() {
        let mut sup = SupervisorState::new();
        let now = Instant::now();
        let pad0 = sim_candidate(0);
        let pad1 = sim_candidate(1);
        let mut active = HashSet::new();

        // First scan accepts pad0 immediately.
        let plan = sup.reconcile(
            DiscoverySnapshot {
                candidates: vec![pad0.clone()],
                ..Default::default()
            },
            "automatic",
            &active,
            &[],
            now,
        );
        assert_eq!(plan.start_candidates.len(), 1);
        active.insert(pad0.node.clone());
        sup.record_start_result(&pad0.node, &pad0.display_path, StartOutcome::Started, now);

        // All pads unplug -> empty scan stops pad0.
        let t1 = now + HOTPLUG_POLL_INTERVAL;
        let plan = sup.reconcile(DiscoverySnapshot::default(), "automatic", &active, &[], t1);
        assert_eq!(plan.stop_nodes, vec![pad0.node.clone()]);
        active.clear();
        assert!(!sup.should_reset_mode(true, plan.desired_empty, true, t1));

        // A transient 1-scan appearance of pad1 after an empty scan MUST debounce
        // instead of bypassing debounce as if it were the initial startup scan.
        let t2 = t1 + HOTPLUG_POLL_INTERVAL;
        let plan = sup.reconcile(
            DiscoverySnapshot {
                candidates: vec![pad1.clone()],
                ..Default::default()
            },
            "automatic",
            &active,
            &[],
            t2,
        );
        assert!(
            plan.start_candidates.is_empty(),
            "post-empty transient candidate must wait one debounce cycle"
        );

        // Second consecutive scan accepts pad1.
        let t3 = t2 + HOTPLUG_POLL_INTERVAL;
        let plan = sup.reconcile(
            DiscoverySnapshot {
                candidates: vec![pad1.clone()],
                ..Default::default()
            },
            "automatic",
            &active,
            &[],
            t3,
        );
        assert_eq!(plan.start_candidates.len(), 1);
        assert_eq!(plan.start_candidates[0].node, pad1.node);
    }

    /// A pad that drops out and returns keeps the mode the user chose; one that
    /// stays away still resets it, and the supervisor wakes itself to do so.
    #[test]
    fn a_brief_disconnect_keeps_the_requested_mode() {
        let start = Instant::now();
        let pad = sim_candidate(0);
        let scan = |present: bool| DiscoverySnapshot {
            candidates: present.then(|| pad.clone()).into_iter().collect(),
            ..Default::default()
        };
        let connected = HashSet::from([pad.node.clone()]);
        let none = HashSet::new();
        let mut sup = SupervisorState::new();
        sup.reconcile(scan(true), "automatic", &none, &[], start);
        sup.record_start_result(&pad.node, &pad.display_path, StartOutcome::Started, start);
        assert!(!sup.should_reset_mode(false, false, true, start));

        // Gone for three seconds, then back.
        let lost = start + Duration::from_secs(60);
        let plan = sup.reconcile(scan(false), "automatic", &connected, &[], lost);
        assert!(!sup.should_reset_mode(true, plan.desired_empty, true, lost));
        let back = lost + Duration::from_secs(3);
        for now in [back, back + HOTPLUG_POLL_INTERVAL] {
            let plan = sup.reconcile(scan(true), "automatic", &none, &[], now);
            assert!(!sup.should_reset_mode(true, plan.desired_empty, true, now));
        }
        sup.record_start_result(&pad.node, &pad.display_path, StartOutcome::Started, back);
        assert!(!sup.should_reset_mode(false, false, true, back + HOTPLUG_POLL_INTERVAL));

        // Gone for good. Nothing else wakes an idle supervisor in time.
        let lost = start + Duration::from_secs(120);
        let plan = sup.reconcile(scan(false), "automatic", &connected, &[], lost);
        assert!(!sup.should_reset_mode(true, plan.desired_empty, true, lost));
        let wait = sup.next_wait(true, &none, lost);
        assert_eq!(wait, DISCONNECT_RESET_GRACE);
        let plan = sup.reconcile(scan(false), "automatic", &none, &[], lost + wait);
        assert!(sup.should_reset_mode(true, plan.desired_empty, true, lost + wait));
        assert_eq!(
            sup.next_wait(true, &none, lost + wait),
            HOTPLUG_INOTIFY_FALLBACK
        );
    }

    #[test]
    fn supervisor_hotplug_and_output_ledger_seeded_dst() {
        let seeds: u64 = std::env::var("NIRI_XMB_SIM_SEEDS")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|n| *n > 0)
            .unwrap_or(256);
        let pool: Vec<DeviceCandidate> = (0..5).map(sim_candidate).collect();
        let base_now = Instant::now();

        for seed in 0..seeds {
            let mut rng = SimRng::new(seed ^ 0x4741_4d45_5041_4453);
            let mut sup = SupervisorState::new();
            let mut active: HashMap<NodeId, String> = HashMap::new();
            let mut live_map: HashMap<String, GamepadLive> = HashMap::new();
            let mut prev_scan_nodes: HashSet<NodeId> = HashSet::new();
            let mut backoff_until: HashMap<NodeId, Instant> = HashMap::new();
            let mut skipped_nodes: HashSet<NodeId> = HashSet::new();
            let reset_on_disconnect = rng.chance(2, 3);
            let mut had_ever_started = false;
            let mut reset_fired_for_episode = false;
            let mut gone_since: Option<Instant> = None;

            // OutputLedger + shadow OS held state (keyboard?, code).
            let mut ledger = OutputLedger::default();
            let mut os_held: BTreeSet<(bool, u16)> = BTreeSet::new();
            let mut per_pad_held: HashMap<String, Vec<(u64, bool, u16)>> = HashMap::new();
            let mut generation: u64 = 1;
            let mut now = base_now;
            let mut trace: Vec<String> = Vec::new();

            let apply_emitted = |event: GamepadEvent,
                                 os_held: &mut BTreeSet<(bool, u16)>,
                                 seed: u64,
                                 cycle: usize,
                                 trace: &[String]| {
                match event {
                    GamepadEvent::Keyboard { code, pressed } => {
                        if pressed {
                            assert!(
                                os_held.insert((true, code)),
                                "double keyboard press {code}: seed={seed} cycle={cycle} trace={trace:?}"
                            );
                        } else {
                            assert!(
                                os_held.remove(&(true, code)),
                                "spurious keyboard release {code}: seed={seed} cycle={cycle} trace={trace:?}"
                            );
                        }
                    }
                    GamepadEvent::PointerButton { button, pressed } => {
                        if pressed {
                            assert!(
                                os_held.insert((false, button)),
                                "double pointer press {button}: seed={seed} cycle={cycle} trace={trace:?}"
                            );
                        } else {
                            assert!(
                                os_held.remove(&(false, button)),
                                "spurious pointer release {button}: seed={seed} cycle={cycle} trace={trace:?}"
                            );
                        }
                    }
                    _ => {}
                }
            };

            // Initialize ledger on generation 1.
            while let Some(ev) = ledger.next_release(generation) {
                apply_emitted(ev, &mut os_held, seed, 0, &trace);
            }

            for cycle in 0..120usize {
                let dt_ms = if rng.chance(1, 3) {
                    500
                } else {
                    200 + (rng.range_usize(14) as u64) * 200
                };
                now += Duration::from_millis(dt_ms);

                // 1. Construct random scan snapshot (with occasional >8 errors).
                let mut candidates = Vec::new();
                for cand in &pool {
                    if rng.chance(1, 2) {
                        candidates.push(cand.clone());
                    }
                }
                let scan_nodes: HashSet<NodeId> =
                    candidates.iter().map(|c| c.node.clone()).collect();
                let extra_errors = if rng.chance(1, 8) {
                    (0..10)
                        .map(|i| GamepadDiscoveryError {
                            kind: "not_found".into(),
                            path: format!("/dev/input/event{i}"),
                        })
                        .collect()
                } else {
                    Vec::new()
                };

                // 2. Random reader crashes among active readers.
                let mut finished = Vec::new();
                for node in active.keys() {
                    if rng.chance(1, 10) {
                        finished.push(node.clone());
                    }
                }
                trace.push(format!(
                    "c{cycle}:scan={} fin={} gen={generation}",
                    scan_nodes.len(),
                    finished.len()
                ));

                let active_nodes: HashSet<NodeId> = active.keys().cloned().collect();
                let mut plan = sup.reconcile(
                    DiscoverySnapshot {
                        candidates,
                        rejected: rng.range_usize(4),
                        errors: extra_errors,
                        scan_ms: 1,
                    },
                    "automatic",
                    &active_nodes,
                    &finished,
                    now,
                );

                // Invariant: discovery errors bounded at MAX_DISCOVERY_ERRORS.
                assert!(
                    plan.discovery.errors.len() <= MAX_DISCOVERY_ERRORS,
                    "unbounded errors after reconcile: seed={seed} cycle={cycle}"
                );

                // Invariant: after cycle 0, every start candidate must have been
                // present in the previous scan (debounce).
                for cand in &plan.start_candidates {
                    if cycle > 0 {
                        assert!(
                            prev_scan_nodes.contains(&cand.node),
                            "debounce bypassed for {:?}: seed={seed} cycle={cycle} trace={trace:?}",
                            cand.node
                        );
                    }
                    assert!(
                        !skipped_nodes.contains(&cand.node),
                        "restarted skipped node: seed={seed} cycle={cycle}"
                    );
                    if let Some(until) = backoff_until.get(&cand.node) {
                        assert!(
                            now >= *until,
                            "restarted before backoff expired: seed={seed} cycle={cycle}"
                        );
                    }
                }

                // Desired set for shadow model.
                let desired_shadow: HashSet<NodeId> = scan_nodes
                    .iter()
                    .filter(|n| cycle == 0 || prev_scan_nodes.contains(*n))
                    .cloned()
                    .collect();
                backoff_until.retain(|n, _| desired_shadow.contains(n));
                skipped_nodes.retain(|n| desired_shadow.contains(n));

                // Apply finished readers (flush their held releases, schedule backoff if desired).
                for node in &finished {
                    if let Some(display) = active.remove(node) {
                        live_map.remove(&display);
                        if let Some(held_list) = per_pad_held.remove(&display) {
                            for (g, is_kb, code) in held_list {
                                let ev = if is_kb {
                                    GamepadEvent::Keyboard {
                                        code,
                                        pressed: false,
                                    }
                                } else {
                                    GamepadEvent::PointerButton {
                                        button: code,
                                        pressed: false,
                                    }
                                };
                                while let Some(rel) = ledger.next_release(generation) {
                                    apply_emitted(rel, &mut os_held, seed, cycle, &trace);
                                }
                                if let Some(out) = ledger.accept(
                                    QueuedEvent {
                                        source: display.clone(),
                                        generation: g,
                                        event: ev,
                                    },
                                    generation,
                                ) {
                                    apply_emitted(out, &mut os_held, seed, cycle, &trace);
                                }
                            }
                        }
                    }
                    if desired_shadow.contains(node) {
                        backoff_until.insert(node.clone(), now + READER_RETRY_BACKOFF);
                    }
                }

                // Apply stopped stale readers.
                for node in &plan.stop_nodes {
                    if let Some(display) = active.remove(node) {
                        live_map.remove(&display);
                        if let Some(held_list) = per_pad_held.remove(&display) {
                            for (g, is_kb, code) in held_list {
                                let ev = if is_kb {
                                    GamepadEvent::Keyboard {
                                        code,
                                        pressed: false,
                                    }
                                } else {
                                    GamepadEvent::PointerButton {
                                        button: code,
                                        pressed: false,
                                    }
                                };
                                while let Some(rel) = ledger.next_release(generation) {
                                    apply_emitted(rel, &mut os_held, seed, cycle, &trace);
                                }
                                if let Some(out) = ledger.accept(
                                    QueuedEvent {
                                        source: display.clone(),
                                        generation: g,
                                        event: ev,
                                    },
                                    generation,
                                ) {
                                    apply_emitted(out, &mut os_held, seed, cycle, &trace);
                                }
                            }
                        }
                    }
                    backoff_until.remove(node);
                    skipped_nodes.remove(node);
                }

                // Apply start outcomes.
                for cand in plan.start_candidates {
                    let outcome = match rng.range_usize(5) {
                        0 => StartOutcome::Failed,
                        1 => StartOutcome::Skipped,
                        _ => StartOutcome::Started,
                    };
                    let rec = sup.record_start_result(&cand.node, &cand.display_path, outcome, now);
                    if let Some(err) = rec.error {
                        push_bounded_error(&mut plan.discovery.errors, err);
                    }
                    assert!(
                        plan.discovery.errors.len() <= MAX_DISCOVERY_ERRORS,
                        "unbounded errors after open_failed: seed={seed} cycle={cycle}"
                    );
                    match outcome {
                        StartOutcome::Started => {
                            let display = cand.display_path.display().to_string();
                            assert!(
                                active.insert(cand.node.clone(), display.clone()).is_none(),
                                "duplicate active reader: seed={seed} cycle={cycle}"
                            );
                            live_map.insert(display, GamepadLive::default());
                            backoff_until.remove(&cand.node);
                            skipped_nodes.remove(&cand.node);
                            had_ever_started = true;
                            reset_fired_for_episode = false;
                        }
                        StartOutcome::Skipped => {
                            backoff_until.remove(&cand.node);
                            skipped_nodes.insert(cand.node);
                        }
                        StartOutcome::Failed => {
                            backoff_until.insert(cand.node, now + READER_RETRY_BACKOFF);
                        }
                    }
                }

                // Invariant: no active reader may remain outside desired_shadow.
                for node in active.keys() {
                    assert!(
                        desired_shadow.contains(node),
                        "ghost active reader left behind: seed={seed} cycle={cycle}"
                    );
                }

                // Invariant: live_session_is_active retains every active display path.
                let reader_paths: Vec<String> = active.values().cloned().collect();
                live_map.retain(|path, _| live_session_is_active(path, &reader_paths));
                assert_eq!(
                    live_map.len(),
                    active.len(),
                    "live map diverged from active readers: seed={seed} cycle={cycle}"
                );

                // Invariant: reset_on_disconnect fires once after all active +
                // desired stay gone for the grace.
                let reset = sup.should_reset_mode(
                    active.is_empty(),
                    plan.desired_empty,
                    reset_on_disconnect,
                    now,
                );
                let gone = reset_on_disconnect
                    && had_ever_started
                    && !reset_fired_for_episode
                    && active.is_empty()
                    && desired_shadow.is_empty();
                let gone_for = gone.then(|| now.duration_since(*gone_since.get_or_insert(now)));
                if !gone {
                    gone_since = None;
                }
                let expected_reset = gone_for.is_some_and(|gone| gone >= DISCONNECT_RESET_GRACE);
                assert_eq!(
                    reset, expected_reset,
                    "reset_on_disconnect mismatch: seed={seed} cycle={cycle}"
                );
                if reset {
                    reset_fired_for_episode = true;
                    generation += 1;
                    while let Some(rel) = ledger.next_release(generation) {
                        apply_emitted(rel, &mut os_held, seed, cycle, &trace);
                    }
                    assert!(
                        os_held.is_empty(),
                        "held inputs leaked across disconnect reset: {os_held:?} seed={seed} cycle={cycle}"
                    );
                    per_pad_held.clear();
                }

                // 3. Drive random OutputLedger + GamepadLive events across active pads.
                if rng.chance(1, 4) {
                    generation += 1;
                    while let Some(rel) = ledger.next_release(generation) {
                        apply_emitted(rel, &mut os_held, seed, cycle, &trace);
                    }
                    assert!(
                        os_held.is_empty(),
                        "held inputs leaked across generation bump: {os_held:?} seed={seed} cycle={cycle}"
                    );
                    per_pad_held.clear();
                }

                let active_displays: Vec<String> = active.values().cloned().collect();
                for _ in 0..rng.range_usize(6) {
                    if active_displays.is_empty() {
                        break;
                    }
                    let src = &active_displays[rng.range_usize(active_displays.len())];
                    let is_kb = rng.chance(1, 2);
                    let code = if is_kb {
                        30 + rng.range_usize(4) as u16
                    } else {
                        272 + rng.range_usize(3) as u16
                    };
                    let pressed = rng.chance(1, 2);
                    // Occasionally inject a stale generation event; must never stick or double-release.
                    let ev_gen = if rng.chance(1, 6) {
                        generation.saturating_sub(1)
                    } else {
                        generation
                    };
                    if let Some(live) = live_map.get_mut(src) {
                        let raw = evdev::InputEvent::new(
                            evdev::EventType::KEY.0,
                            code,
                            i32::from(pressed),
                        );
                        live.record(&raw, &HashMap::new(), now);
                    }
                    while let Some(rel) = ledger.next_release(generation) {
                        apply_emitted(rel, &mut os_held, seed, cycle, &trace);
                    }
                    let ev = if is_kb {
                        GamepadEvent::Keyboard { code, pressed }
                    } else {
                        GamepadEvent::PointerButton {
                            button: code,
                            pressed,
                        }
                    };
                    if let Some(out) = ledger.accept(
                        QueuedEvent {
                            source: src.clone(),
                            generation: ev_gen,
                            event: ev,
                        },
                        generation,
                    ) {
                        apply_emitted(out, &mut os_held, seed, cycle, &trace);
                    }
                    if ev_gen == generation {
                        let list = per_pad_held.entry(src.clone()).or_default();
                        if pressed {
                            list.push((ev_gen, is_kb, code));
                        } else if let Some(pos) = list
                            .iter()
                            .position(|&(g, k, c)| g == ev_gen && k == is_kb && c == code)
                        {
                            list.swap_remove(pos);
                        }
                    }
                }

                prev_scan_nodes = scan_nodes;
                if trace.len() > 24 {
                    trace.drain(0..trace.len() - 24);
                }
            }

            // Final cleanup: unplug every remaining pad and verify zero stuck keys/buttons.
            let final_now = now + HOTPLUG_POLL_INTERVAL;
            let active_nodes: HashSet<NodeId> = active.keys().cloned().collect();
            let plan = sup.reconcile(
                DiscoverySnapshot::default(),
                "automatic",
                &active_nodes,
                &[],
                final_now,
            );
            for node in plan.stop_nodes {
                if let Some(display) = active.remove(&node)
                    && let Some(held_list) = per_pad_held.remove(&display)
                {
                    for (g, is_kb, code) in held_list {
                        let ev = if is_kb {
                            GamepadEvent::Keyboard {
                                code,
                                pressed: false,
                            }
                        } else {
                            GamepadEvent::PointerButton {
                                button: code,
                                pressed: false,
                            }
                        };
                        while let Some(rel) = ledger.next_release(generation) {
                            apply_emitted(rel, &mut os_held, seed, 999, &trace);
                        }
                        if let Some(out) = ledger.accept(
                            QueuedEvent {
                                source: display.clone(),
                                generation: g,
                                event: ev,
                            },
                            generation,
                        ) {
                            apply_emitted(out, &mut os_held, seed, 999, &trace);
                        }
                    }
                }
            }
            assert!(
                active.is_empty(),
                "active readers left after unplug-all: seed={seed}"
            );
            assert!(
                os_held.is_empty(),
                "OS keys/buttons stuck after unplug-all: {os_held:?} seed={seed}"
            );
        }
    }

    #[test]
    fn reader_panic_retires_readers_map_live_and_output_ledger_holds() {
        use super::super::status::GamepadReaderStatus;
        use evdev::KeyCode;

        let wake = WakePipe::new().unwrap();
        let (live_notify, notify_rx) = bounded::<()>(1);
        let (tx, rx) = unbounded::<QueuedItem>();
        let shared = GamepadShared {
            stop: Arc::new(AtomicBool::new(false)),
            generation: Arc::new(AtomicU64::new(0)),
            revision: Arc::new(AtomicU64::new(0)),
            state: Arc::new(Mutex::new(GamepadSharedState {
                context: PadContext::new(GamepadMode::Navi),
                readers: HashMap::from([
                    (
                        "pad-a".into(),
                        GamepadReaderStatus {
                            path: "pad-a".into(),
                            owns_pad: true,
                            grabbed: true,
                            grab_error: None,
                        },
                    ),
                    (
                        "pad-b".into(),
                        GamepadReaderStatus {
                            path: "pad-b".into(),
                            owns_pad: true,
                            grabbed: true,
                            grab_error: None,
                        },
                    ),
                ]),
                reader_wakes: HashMap::new(),
                connected: Vec::new(),
                live: HashMap::from([
                    ("pad-a".into(), GamepadLive::default()),
                    ("pad-b".into(), GamepadLive::default()),
                ]),
                discovery: GamepadDiscoveryStatus {
                    mode: "automatic".into(),
                    last_scan_ms: 0,
                    candidates: 2,
                    accepted: 2,
                    rejected: 0,
                    errors: vec![],
                },
            })),
            hints: GamepadHints::Auto,
            preset: GamepadPreset::Auto,
            open_combo: true,
            live_notify,
            wake: wake.handle(),
        };

        // Both pads hold KEY_A; pad-a also holds exclusive KEY_B and BTN_LEFT.
        let mut ledger = OutputLedger::default();
        assert!(ledger.next_release(0).is_none());
        assert_eq!(
            ledger.accept(
                QueuedEvent {
                    source: "pad-a".into(),
                    generation: 0,
                    event: GamepadEvent::Keyboard {
                        code: KeyCode::KEY_A.0,
                        pressed: true,
                    },
                },
                0
            ),
            Some(GamepadEvent::Keyboard {
                code: KeyCode::KEY_A.0,
                pressed: true,
            })
        );
        assert_eq!(
            ledger.accept(
                QueuedEvent {
                    source: "pad-b".into(),
                    generation: 0,
                    event: GamepadEvent::Keyboard {
                        code: KeyCode::KEY_A.0,
                        pressed: true,
                    },
                },
                0
            ),
            None
        );
        assert_eq!(
            ledger.accept(
                QueuedEvent {
                    source: "pad-a".into(),
                    generation: 0,
                    event: GamepadEvent::Keyboard {
                        code: KeyCode::KEY_B.0,
                        pressed: true,
                    },
                },
                0
            ),
            Some(GamepadEvent::Keyboard {
                code: KeyCode::KEY_B.0,
                pressed: true,
            })
        );
        assert_eq!(
            ledger.accept(
                QueuedEvent {
                    source: "pad-a".into(),
                    generation: 0,
                    event: GamepadEvent::PointerButton {
                        button: KeyCode::BTN_LEFT.0,
                        pressed: true,
                    },
                },
                0
            ),
            Some(GamepadEvent::PointerButton {
                button: KeyCode::BTN_LEFT.0,
                pressed: true,
            })
        );

        // Simulate a reader thread panicking mid-loop with the cleanup guard active.
        let guard_shared = shared.clone();
        let guard_tx = tx.clone();
        let handle = thread::spawn(move || {
            let _cleanup = ReaderCleanupGuard {
                source: "pad-a".into(),
                shared: guard_shared,
                tx: guard_tx,
                supervisor_wake: None,
            };
            panic!("simulated reader panic");
        });
        assert!(handle.join().is_err());

        // Reader registration and live entry for pad-a are removed immediately.
        let status = build_status(&shared);
        assert_eq!(
            status
                .readers
                .iter()
                .map(|r| r.path.as_str())
                .collect::<Vec<_>>(),
            vec!["pad-b"]
        );
        assert_eq!(
            status
                .live
                .iter()
                .map(|l| l.path.as_str())
                .collect::<Vec<_>>(),
            vec!["pad-b"]
        );
        assert!(notify_rx.try_recv().is_ok());

        // Drain queued items through OutputLedger: pad-a's exclusive holds release,
        // while KEY_A stays held because pad-b still owns it.
        let mut drained = Vec::new();
        while let Ok(item) = rx.try_recv() {
            match item {
                QueuedItem::Event(ev) => {
                    if let Some(out) = ledger.accept(ev, 0) {
                        drained.push(out);
                    }
                }
                QueuedItem::SourceClosed { source } => {
                    ledger.release_source(&source);
                }
            }
            while let Some(rel) = ledger.next_release(0) {
                drained.push(rel);
            }
        }
        assert_eq!(
            drained,
            vec![
                GamepadEvent::PointerButton {
                    button: KeyCode::BTN_LEFT.0,
                    pressed: false,
                },
                GamepadEvent::Keyboard {
                    code: KeyCode::KEY_B.0,
                    pressed: false,
                },
            ]
        );

        // Central supervisor retirement also removes pad-b's stranded reader entry
        // and releases its remaining KEY_A hold.
        retire_reader_source("pad-b", &shared, &tx);
        assert!(build_status(&shared).readers.is_empty());
        assert!(build_status(&shared).live.is_empty());
        let mut final_releases = Vec::new();
        while let Ok(item) = rx.try_recv() {
            if let QueuedItem::SourceClosed { source } = item {
                ledger.release_source(&source);
            }
            while let Some(rel) = ledger.next_release(0) {
                final_releases.push(rel);
            }
        }
        assert_eq!(
            final_releases,
            vec![GamepadEvent::Keyboard {
                code: KeyCode::KEY_A.0,
                pressed: false,
            }]
        );
    }
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;
    use crate::config::GamepadMode;
    use crate::wake::WakePipe;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn compatibility_matrix_no_pad_permission_failure_and_explicit_disable() {
        let root =
            std::env::temp_dir().join(format!("niri-xmb-reader-matrix-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let denied = root.join("denied");
        std::fs::write(&denied, []).unwrap();
        std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o0)).unwrap();
        assert_eq!(
            std::fs::File::open(&denied).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        for (path, enabled) in [
            (root.join("absent"), true),
            (denied.clone(), true),
            (denied, false),
        ] {
            let wake = WakePipe::new().unwrap();
            let config = GamepadConfig {
                enabled,
                devices: vec![path.display().to_string()],
                ..GamepadConfig::default()
            };
            let service = GamepadService::start(&config, wake.handle(), None);
            if !enabled {
                assert!(service.is_none());
                continue;
            }
            let service = service.unwrap();
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let status = service.status();
                assert_eq!(status.mode, GamepadMode::Game);
                assert_eq!(status.devices, 0);
                assert!(status.readers.is_empty());
                if status.discovery.as_ref().is_some_and(|d| {
                    d.errors
                        .iter()
                        .any(|e| e.kind == "open_failed" && e.path == path.display().to_string())
                }) {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "missing open failure: {status:?}"
                );
                thread::sleep(Duration::from_millis(10));
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn supervisor_next_wait_uses_inotify_fallback_when_settled_and_tightens_for_debounce_or_retry()
    {
        let now = Instant::now();
        let mut sup = SupervisorState::new();
        let empty = HashSet::new();

        // Settled idle with inotify sleeps up to 60s instead of 100ms/500ms polling.
        assert_eq!(sup.next_wait(true, &empty, now), HOTPLUG_INOTIFY_FALLBACK);
        assert_eq!(sup.next_wait(false, &empty, now), HOTPLUG_POLL_INTERVAL);

        // A newly seen node awaiting second-cycle debounce keeps 500ms cadence.
        let node = NodeId {
            path: PathBuf::from("/dev/input/event7"),
            dev: "13:71".into(),
            sysfs: PathBuf::from("/sys/devices/pad"),
        };
        sup.seen_previous.insert(node.clone());
        assert_eq!(sup.next_wait(true, &empty, now), HOTPLUG_POLL_INTERVAL);

        // Once active, inotify returns to 60s fallback.
        let active = HashSet::from([node.clone()]);
        assert_eq!(sup.next_wait(true, &active, now), HOTPLUG_INOTIFY_FALLBACK);

        // Retry backoff schedules at the exact retry remaining time.
        sup.retry_at.insert(node, now + Duration::from_millis(800));
        assert_eq!(sup.next_wait(true, &empty, now), Duration::from_millis(800));
    }

    #[test]
    fn inotify_dir_watcher_wakes_immediately_on_file_create() {
        let dir = std::env::temp_dir().join(format!("niri-xmb-inotify-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let Some(mut watcher) = InputDirWatcher::new(&[dir.as_path()]) else {
            // Other programs can hold every instance the user is allowed
            // (`fs.inotify.max_user_instances`). The daemon polls then.
            let error = std::io::Error::last_os_error();
            assert_eq!(error.raw_os_error(), Some(libc::EMFILE), "{error}");
            eprintln!("skipped: no inotify instance is free");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        let pipe = WakePipe::new().unwrap();
        let stop = AtomicBool::new(false);

        let file_path = dir.join("event99");
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            std::fs::write(&file_path, b"").unwrap();
        });

        let start = Instant::now();
        wait_for_hotplug_or_stop(
            Duration::from_secs(5),
            Some(&pipe),
            Some(&mut watcher),
            &stop,
        );
        let elapsed = start.elapsed();
        writer.join().unwrap();
        assert!(
            elapsed < Duration::from_secs(1),
            "inotify should wake immediately on file creation, took {elapsed:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// N2: after every controller has been gone for 10 s, `reset_on_disconnect`
    /// returns the requested mode to `gamepad.mode.default`, not always Game.
    #[test]
    fn disconnect_resets_to_configured_default_mode() {
        for (default_mode, toggled_mode) in [
            (GamepadMode::Navi, GamepadMode::Game),
            (GamepadMode::Game, GamepadMode::Navi),
        ] {
            let mut state = GamepadSharedState {
                context: PadContext::new(default_mode),
                readers: HashMap::new(),
                reader_wakes: HashMap::new(),
                connected: Vec::new(),
                live: HashMap::new(),
                discovery: GamepadDiscoveryStatus {
                    mode: "automatic".into(),
                    last_scan_ms: 0,
                    candidates: 0,
                    accepted: 0,
                    rejected: 0,
                    errors: Vec::new(),
                },
            };
            // Already at default: reset is a no-op.
            assert!(!apply_disconnect_reset(&mut state, default_mode));
            assert_eq!(state.context.requested, default_mode);

            // Toggle to the other mode, then fire disconnect reset.
            state.context.toggle();
            assert_eq!(state.context.requested, toggled_mode);
            let prev_gen = state.context.generation;
            assert!(
                apply_disconnect_reset(&mut state, default_mode),
                "disconnect reset must restore default {default_mode:?}"
            );
            assert_eq!(state.context.requested, default_mode);
            assert_eq!(state.context.generation, prev_gen + 1);
        }
    }

    /// N1: a daemon restart in the same Niri session keeps the requested pad
    /// mode (even when `default = navi` and the user toggled to `game`), while
    /// a fresh login or a config edit to `gamepad.mode.default` uses default.
    #[test]
    fn restart_handoff_keeps_requested_mode_and_fresh_start_uses_default() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let dir = std::env::temp_dir().join(format!(
            "niri-xmb-pad-restart-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let handoff_path = dir.join("niri-xmb.pad-mode.json");
        let session = ModeHandoff::at(handoff_path.clone(), "niri.100.sock".into());
        let absent = dir.join("absent-pad");

        let mut config = GamepadConfig {
            enabled: true,
            devices: vec![absent.display().to_string()],
            ..GamepadConfig::default()
        };
        config.mode.default = GamepadMode::Navi;

        // First daemon starts in configured default (Navi), user toggles to Game.
        let wake1 = WakePipe::new().unwrap();
        let mut first =
            GamepadService::start_with_handoff(&config, wake1.handle(), None, Some(&session))
                .expect("gamepad service started");
        assert_eq!(first.mode(), GamepadMode::Navi);
        first.shared.state.lock().unwrap().context.toggle();
        assert_eq!(first.mode(), GamepadMode::Game);

        // Clean restart in same session with unchanged default keeps Game.
        first.save_handoff(&session);
        drop(first);
        let wake2 = WakePipe::new().unwrap();
        let mut second =
            GamepadService::start_with_handoff(&config, wake2.handle(), None, Some(&session))
                .expect("restarted service");
        assert_eq!(
            second.mode(),
            GamepadMode::Game,
            "restart with unchanged default must keep live Game mode"
        );

        // Changing gamepad.mode.default across the restart applies the new default.
        second.save_handoff(&session);
        drop(second);
        let mut changed_default = config.clone();
        changed_default.mode.default = GamepadMode::Game;
        // Toggle first to Navi while default=Game, then change default to Navi.
        let wake3 = WakePipe::new().unwrap();
        let mut third = GamepadService::start_with_handoff(
            &changed_default,
            wake3.handle(),
            None,
            Some(&session),
        )
        .expect("service with new default");
        assert_eq!(third.mode(), GamepadMode::Game);
        third.shared.state.lock().unwrap().context.toggle();
        assert_eq!(third.mode(), GamepadMode::Navi);
        third.save_handoff(&session);
        drop(third);

        // New login (different NIRI_SOCKET) starts in configured default (Game).
        let other_login = ModeHandoff::at(handoff_path, "niri.200.sock".into());
        let wake4 = WakePipe::new().unwrap();
        let fourth = GamepadService::start_with_handoff(
            &changed_default,
            wake4.handle(),
            None,
            Some(&other_login),
        )
        .expect("fresh login service");
        assert_eq!(
            fourth.mode(),
            GamepadMode::Game,
            "fresh login must start in configured default"
        );
        drop(fourth);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// N1 + N2 interaction: restarting while a pad is away preserves the
    /// remaining disconnect grace (resets at 10 s total, or keeps mode if the
    /// pad returns before 10 s, or resets immediately if 10 s elapsed during
    /// the restart).
    #[test]
    fn restart_while_pad_is_away_continues_disconnect_grace() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let dir = std::env::temp_dir().join(format!(
            "niri-xmb-pad-away-restart-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let handoff = ModeHandoff::at(dir.join("niri-xmb.pad-mode.json"), "niri.1.sock".into());
        let pad = DeviceCandidate {
            node: NodeId {
                path: PathBuf::from("/dev/input/event0"),
                dev: "13:64".into(),
                sysfs: PathBuf::from("/sys/class/input/event0/device"),
            },
            display_path: PathBuf::from("/dev/input/by-id/usb-SimPad_0-event-joystick"),
        };
        let scan = |present: bool| DiscoverySnapshot {
            candidates: present.then(|| pad.clone()).into_iter().collect(),
            ..Default::default()
        };
        let connected = HashSet::from([pad.node.clone()]);
        let none = HashSet::new();

        // Pad is active in non-default mode (Game when default is Navi), then disconnects.
        let t0 = Instant::now();
        let mut old_sup = SupervisorState::new();
        old_sup.reconcile(scan(true), "automatic", &none, &[], t0);
        old_sup.record_start_result(&pad.node, &pad.display_path, StartOutcome::Started, t0);
        let lost = t0 + Duration::from_secs(10);
        let plan = old_sup.reconcile(scan(false), "automatic", &connected, &[], lost);
        assert!(!old_sup.should_reset_mode(true, plan.desired_empty, true, lost));

        // 4 s into the 10 s grace, daemon restarts (taking 1 s -> 5 s total away).
        let stop_at = lost + Duration::from_secs(4);
        let away_at_stop = old_sup.disconnect_away_duration(stop_at);
        assert_eq!(away_at_stop, Some(Duration::from_secs(4)));
        handoff.store_at(
            Outgoing {
                mode: GamepadMode::Game,
                default: GamepadMode::Navi,
                had_pad: old_sup.had_active,
                away_for: away_at_stop,
            },
            100_000,
        );

        // Case A: pad stays away after restart -> resets after remaining 5 s (10 s total).
        let restored = handoff
            .take_at(GamepadMode::Navi, true, 101_000)
            .expect("within grace");
        assert_eq!(restored.mode, GamepadMode::Game);
        assert_eq!(restored.away_for, Some(Duration::from_secs(5)));
        let restart_t = stop_at + Duration::from_secs(1);
        let mut new_sup =
            SupervisorState::from_restart(restored.had_pad, restored.away_for, restart_t);
        let plan = new_sup.reconcile(scan(false), "automatic", &none, &[], restart_t);
        assert!(!new_sup.should_reset_mode(true, plan.desired_empty, true, restart_t));
        let wait = new_sup.next_wait(true, &none, restart_t);
        assert_eq!(
            wait,
            Duration::from_secs(5),
            "must wake for the remaining 5 s of the 10 s grace"
        );
        // 4 s later (9 s total): still not expired.
        let before_expiry = restart_t + Duration::from_secs(4);
        let plan = new_sup.reconcile(scan(false), "automatic", &none, &[], before_expiry);
        assert!(!new_sup.should_reset_mode(true, plan.desired_empty, true, before_expiry));
        // 5 s later (10 s total): expires and resets to configured default (Navi).
        let at_expiry = restart_t + wait;
        let plan = new_sup.reconcile(scan(false), "automatic", &none, &[], at_expiry);
        assert!(new_sup.should_reset_mode(true, plan.desired_empty, true, at_expiry));
        let mut ctx = PadContext::new(restored.mode);
        assert!(ctx.reset_requested_to(GamepadMode::Navi));
        assert_eq!(ctx.requested, GamepadMode::Navi);

        // Case B: pad returns 3 s after restart (8 s total < 10 s) -> keeps mode.
        let mut sup_return =
            SupervisorState::from_restart(true, Some(Duration::from_secs(5)), restart_t);
        let back = restart_t + Duration::from_secs(3);
        let plan = sup_return.reconcile(scan(true), "automatic", &none, &[], back);
        assert!(!sup_return.should_reset_mode(false, plan.desired_empty, true, back));
        assert_eq!(sup_return.disconnect_away_duration(back), None);

        // Case C: restart lasts past 10 s total away -> handoff expires immediately.
        handoff.store_at(
            Outgoing {
                mode: GamepadMode::Game,
                default: GamepadMode::Navi,
                had_pad: true,
                away_for: Some(Duration::from_secs(4)),
            },
            100_000,
        );
        assert_eq!(
            handoff.take_at(GamepadMode::Navi, true, 106_000),
            None,
            "10 s total away across restart resets to configured default immediately"
        );

        // Case D: pad was connected at shutdown and unplugged during restart ->
        // new supervisor starts the 10 s countdown on its first empty scan.
        let mut sup_unplugged = SupervisorState::from_restart(true, None, restart_t);
        let plan = sup_unplugged.reconcile(scan(false), "automatic", &none, &[], restart_t);
        assert!(!sup_unplugged.should_reset_mode(true, plan.desired_empty, true, restart_t));
        assert_eq!(
            sup_unplugged.next_wait(true, &none, restart_t),
            DISCONNECT_RESET_GRACE
        );
        let later = restart_t + DISCONNECT_RESET_GRACE;
        let plan = sup_unplugged.reconcile(scan(false), "automatic", &none, &[], later);
        assert!(sup_unplugged.should_reset_mode(true, plan.desired_empty, true, later));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
