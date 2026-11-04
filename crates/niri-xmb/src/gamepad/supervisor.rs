//! Hotplug supervisor, reader threads, and the public gamepad service.

use super::GamepadEvent;
use super::context::{OutputLedger, PadContext, QueuedEvent};
use super::discovery::hotplug_diff;
use super::navi::NaviRuntime;
use super::presets::{binding_map_for, has_gamepad_input, record_controller};
use super::reader::reader_loop;
use super::shared::{DeviceCandidate, NodeId, discover_snapshot, resolve_identity};
use super::status::{
    GamepadDeviceStatus, GamepadDiscoveryError, GamepadDiscoveryStatus, GamepadLive, GamepadShared,
    GamepadStatus, build_status, gamepad_publisher_loop, live_session_is_active,
};
use crate::config::{GamepadConfig, GamepadHints, GamepadMode, GamepadPreset};
use crate::wayland::WakeHandle;
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use evdev::Device;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const HOTPLUG_POLL_INTERVAL: Duration = Duration::from_millis(500);
const HOTPLUG_SLEEP_SLICE: Duration = Duration::from_millis(100);
const READER_RETRY_BACKOFF: Duration = Duration::from_secs(2);

/// A running gamepad hotplug watcher.
///
/// Dropping the service stops the watcher and joins every reader. The receiver
/// is drained by the daemon loop after it is woken.
pub struct GamepadService {
    rx: Receiver<QueuedEvent>,
    outputs: Mutex<OutputLedger>,
    shared: GamepadShared,
    supervisor: Option<JoinHandle<()>>,
    publisher: Option<JoinHandle<()>>,
}

struct ActiveReader {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
    path: PathBuf,
    name: String,
    preset: GamepadPreset,
    vendor: u16,
    product: u16,
    hints: GamepadHints,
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
        let context = Arc::new(Mutex::new(PadContext::new(navi.default_mode)));
        let devices = Arc::new(AtomicUsize::new(0));
        let connected = Arc::new(Mutex::new(Vec::new()));
        let live = Arc::new(Mutex::new(HashMap::new()));
        let discovery = Arc::new(Mutex::new(GamepadDiscoveryStatus {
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
        }));
        let preset = config.preset;
        let open_combo = !combo_codes.is_empty();
        // Bounded(1): readers only signal "live state changed"; extra
        // signals while one is pending add nothing.
        let (live_notify, notify_rx) = bounded::<()>(1);
        let shared = GamepadShared {
            stop,
            context,
            hints: config.hints,
            studio_effective: Arc::new(config.navi.studio_effective_bindings()),
            readers: Arc::new(Mutex::new(HashMap::new())),
            preset,
            open_combo,
            devices,
            connected,
            live,
            discovery,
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
        let supervisor = {
            let tx = tx.clone();
            let shared = shared.clone();
            thread::Builder::new()
                .name("niri-xmb-gamepad-hotplug".into())
                .spawn(move || supervisor_loop(config, combo_codes, navi, shared, tx))
        };
        match supervisor {
            Ok(handle) => Some(Self {
                rx,
                outputs: Mutex::new(OutputLedger::default()),
                shared,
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
        self.shared.context.lock().unwrap().mode()
    }

    /// Current mode, configured preset, combo availability, and reader count.
    pub fn status(&self) -> GamepadStatus {
        build_status(&self.shared)
    }

    pub fn set_context(&self, focus: Option<(u64, String)>, popup: bool) {
        let mut context = self.shared.context.lock().unwrap();
        let generation = context.generation;
        context.focus(focus, popup);
        let changed = generation != context.generation;
        drop(context);
        if changed {
            let _ = self.shared.live_notify.try_send(());
        }
    }

    pub fn default_controls(&self, enabled: Option<bool>) -> bool {
        let mut context = self.shared.context.lock().unwrap();
        if let Some(enabled) = enabled {
            context.defaults(enabled);
        }
        let active = context.default_controls;
        drop(context);
        let _ = self.shared.live_notify.try_send(());
        self.shared.wake.wake();
        active
    }

    pub fn rescue_progress(&self) -> Option<u8> {
        self.shared
            .live
            .lock()
            .ok()?
            .values()
            .filter_map(|state| state.rescue_progress)
            .max()
    }

    /// All presentation consumers select the same deliberately active pad.
    pub fn learning_state(&self) -> Option<niri_xmb::xhb_grid::LearningState> {
        let status = self.status();
        status
            .live
            .iter()
            .find(|state| Some(&state.path) == status.active_device.as_ref())?
            .learning
            .clone()
    }

    pub fn try_recv(&self) -> Option<GamepadEvent> {
        loop {
            let generation = self.shared.context.lock().unwrap().generation;
            let mut outputs = self.outputs.lock().unwrap();
            if let Some(event) = outputs.next_release(generation) {
                return Some(event);
            }
            let queued = self.rx.try_recv().ok()?;
            if let Some(event) = outputs.accept(queued, generation) {
                return Some(event);
            }
        }
    }
}

impl Drop for GamepadService {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        // Wake the publisher so it sees `stop` instead of parking on recv.
        let _ = self.shared.live_notify.try_send(());
        if let Some(supervisor) = self.supervisor.take() {
            let _ = supervisor.join();
        }
        let _ = self.shared.live_notify.try_send(());
        if let Some(publisher) = self.publisher.take() {
            let _ = publisher.join();
        }
    }
}

fn supervisor_loop(
    config: Arc<GamepadConfig>,
    combo_codes: Arc<HashSet<u16>>,
    navi: Arc<NaviRuntime>,
    shared: GamepadShared,
    tx: Sender<QueuedEvent>,
) {
    let mut active: HashMap<NodeId, ActiveReader> = HashMap::new();
    let mut retry_at: HashMap<NodeId, Instant> = HashMap::new();
    let mut failures: HashSet<NodeId> = HashSet::new();
    let mut skipped: HashSet<NodeId> = HashSet::new();
    let mut seen_previous: HashSet<NodeId> = HashSet::new();
    let mut had_active = false;
    tracing::info!(
        combo = combo_codes.len(),
        mode = ?navi.default_mode,
        "gamepad hotplug watcher started"
    );

    while !shared.stop.load(Ordering::Relaxed) {
        let snap = discover_snapshot(&config.devices);
        // debounce: only accept candidates present in previous cycle
        let accepted_count = snap.candidates.len();
        let current_nodes: HashSet<NodeId> =
            snap.candidates.iter().map(|c| c.node.clone()).collect();
        let desired_candidates: Vec<DeviceCandidate> = snap
            .candidates
            .into_iter()
            .filter(|c| seen_previous.contains(&c.node) || seen_previous.is_empty())
            .collect();
        // First scan accepts immediately.
        if seen_previous.is_empty() {
            // accept all
        } else {
            // already filtered
        }
        seen_previous = current_nodes;

        let desired_set: HashSet<NodeId> =
            desired_candidates.iter().map(|c| c.node.clone()).collect();

        // update diagnostics
        if let Ok(mut d) = shared.discovery.lock() {
            d.mode = if config.devices.is_empty() {
                "automatic".to_string()
            } else {
                "explicit".to_string()
            };
            d.last_scan_ms = snap.scan_ms;
            d.candidates = accepted_count + snap.rejected;
            d.accepted = accepted_count;
            d.rejected = snap.rejected;
            d.errors = snap.errors.clone();
        }

        retry_at.retain(|node, _| desired_set.contains(node));
        failures.retain(|node| desired_set.contains(node));
        skipped.retain(|node| desired_set.contains(node));

        let finished: Vec<NodeId> = active
            .iter()
            .filter(|(_, reader)| reader.handle.is_finished())
            .map(|(node, _)| node.clone())
            .collect();
        for node in finished {
            if let Some(reader) = active.remove(&node) {
                let _ = reader.handle.join();
                tracing::info!(path = %node.path.display(), "gamepad reader stopped");
            }
            if desired_set.contains(&node) {
                retry_at.insert(node.clone(), Instant::now() + READER_RETRY_BACKOFF);
                if let Ok(mut d) = shared.discovery.lock() {
                    d.errors.push(GamepadDiscoveryError {
                        kind: "reader_exited".to_string(),
                        path: node.path.display().to_string(),
                    });
                }
            }
        }

        let desired_nodes: Vec<NodeId> =
            desired_candidates.iter().map(|c| c.node.clone()).collect();
        let active_nodes: HashSet<NodeId> = active.keys().cloned().collect();
        let (start_nodes, stale_nodes) = hotplug_diff(&desired_nodes, &active_nodes);
        // stale removal
        for node in stale_nodes {
            if let Some(reader) = active.remove(&node) {
                reader.stop.store(true, Ordering::Relaxed);
                let _ = reader.handle.join();
                tracing::info!(path = %node.path.display(), "gamepad disconnected");
            }
            retry_at.remove(&node);
            failures.remove(&node);
            skipped.remove(&node);
        }

        // start new
        for cand in &desired_candidates {
            let node = &cand.node;
            if !start_nodes.contains(node) {
                continue;
            }
            if skipped.contains(node) {
                continue;
            }
            let now = Instant::now();
            if retry_at.get(node).is_some_and(|until| now < *until) {
                continue;
            }
            let path = cand.display_path.clone();
            match start_reader(&path, &config, &combo_codes, &navi, &shared, &tx) {
                Ok(Some(reader)) => {
                    active.insert(node.clone(), reader);
                    had_active = true;
                    retry_at.remove(node);
                    failures.remove(node);
                    skipped.remove(node);
                }
                Ok(None) => {
                    retry_at.remove(node);
                    failures.remove(node);
                    skipped.insert(node.clone());
                }
                Err(error) => {
                    if failures.insert(node.clone()) {
                        tracing::warn!(
                            path = %node.path.display(),
                            %error,
                            "cannot start gamepad reader; will retry"
                        );
                    }
                    if let Ok(mut d) = shared.discovery.lock() {
                        d.errors.push(GamepadDiscoveryError {
                            kind: "open_failed".to_string(),
                            path: path.display().to_string(),
                        });
                        // bound
                        if d.errors.len() > 8 {
                            let keep = d.errors.len() - 8;
                            d.errors.drain(0..keep);
                        }
                    }
                    retry_at.insert(node.clone(), now + READER_RETRY_BACKOFF);
                }
            }
        }

        shared.devices.store(active.len(), Ordering::Relaxed);
        if let Ok(mut connected) = shared.connected.lock() {
            let mut next: Vec<GamepadDeviceStatus> = active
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
            next.sort_by(|a, b| a.path.cmp(&b.path));
            if *connected != next {
                *connected = next;
                let _ = shared.live_notify.try_send(());
            }
        }
        if let Ok(mut live) = shared.live.lock() {
            let reader_paths: Vec<String> = active
                .values()
                .map(|reader| reader.path.display().to_string())
                .collect();
            live.retain(|path, _| live_session_is_active(path, &reader_paths));
        }

        if had_active
            && active.is_empty()
            && desired_candidates.is_empty()
            && navi.reset_on_disconnect
        {
            let mut context = shared.context.lock().unwrap();
            if context.requested != GamepadMode::Game {
                context.requested = GamepadMode::Game;
                context.generation += 1;
                shared.wake.wake();
            }
            had_active = false;
        }

        let deadline = Instant::now() + HOTPLUG_POLL_INTERVAL;
        while !shared.stop.load(Ordering::Relaxed) && Instant::now() < deadline {
            thread::sleep(HOTPLUG_SLEEP_SLICE);
        }
    }

    for (node, reader) in active.drain() {
        reader.stop.store(true, Ordering::Relaxed);
        let _ = reader.handle.join();
        tracing::debug!(path = %node.path.display(), "gamepad reader stopped");
    }
    shared.devices.store(0, Ordering::Relaxed);
    if let Ok(mut connected) = shared.connected.lock() {
        connected.clear();
    }
    if let Ok(mut live) = shared.live.lock() {
        live.clear();
    }
    tracing::info!("gamepad hotplug watcher stopped");
}

fn start_reader(
    path: &Path,
    config: &GamepadConfig,
    combo_codes: &HashSet<u16>,
    navi: &NaviRuntime,
    shared: &GamepadShared,
    tx: &Sender<QueuedEvent>,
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
    config_owned.hints = if config.hints == GamepadHints::Auto {
        hints
    } else {
        config.hints
    };
    let handle = thread::Builder::new()
        .name("niri-xmb-gamepad".into())
        .spawn(move || {
            if let Ok(mut live) = shared.live.lock() {
                live.insert(live_key.clone(), GamepadLive::default());
            }
            let _ = shared.live_notify.try_send(());
            reader_loop(
                thread_path,
                device,
                preset,
                config_owned,
                &shared,
                thread_stop,
                tx,
            );
            if let Ok(mut live) = shared.live.lock() {
                live.remove(&live_key);
                shared.wake.wake();
            }
            let _ = shared.live_notify.try_send(());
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
    use super::*;
    use crate::wayland::WakePipe;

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
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;
    use crate::config::GamepadMode;
    use crate::wayland::WakePipe;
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
}
