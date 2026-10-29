//! Hotplug supervisor, reader threads, and the public gamepad service.

use super::GamepadEvent;
use super::discovery::{
    DeviceCandidate, NodeId, device_axis_ranges, discover_snapshot, hotplug_diff,
};
use super::navi::{NaviRuntime, NaviTracker};
use super::presets::{
    binding_map_for, detect_preset, has_gamepad_input, normalize_event_for_preset,
    record_controller,
};
use super::status::{
    GamepadDeviceStatus, GamepadDiscoveryError, GamepadDiscoveryStatus, GamepadLive, GamepadStatus,
    build_status, gamepad_publisher_loop, live_session_is_active,
};
use super::xmb::{ComboTracker, HatTracker};
use super::{mode_from_u8, mode_to_u8, toggle_mode};
use crate::config::{GamepadAction, GamepadConfig, GamepadMode, GamepadPreset};
use crate::wayland::WakeHandle;
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use evdev::{Device, EventType};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const ACTION_QUEUE: usize = 512;
const POLL_TIMEOUT: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 200_000_000,
};
const NAVI_POLL_TIMEOUT: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 8_000_000,
};
const HOTPLUG_POLL_INTERVAL: Duration = Duration::from_millis(500);
const HOTPLUG_SLEEP_SLICE: Duration = Duration::from_millis(100);
const READER_RETRY_BACKOFF: Duration = Duration::from_secs(2);

/// A running gamepad hotplug watcher.
///
/// Dropping the service stops the watcher and joins every reader. The receiver
/// is drained by the daemon loop after it is woken.
pub struct GamepadService {
    rx: Receiver<GamepadEvent>,
    stop: Arc<AtomicBool>,
    mode: Arc<AtomicU8>,
    preset: GamepadPreset,
    open_combo: bool,
    devices: Arc<AtomicUsize>,
    connected: Arc<Mutex<Vec<GamepadDeviceStatus>>>,
    live: Arc<Mutex<HashMap<String, GamepadLive>>>,
    live_notify: Sender<()>,
    discovery: Arc<Mutex<GamepadDiscoveryStatus>>,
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
        let (tx, rx) = bounded(ACTION_QUEUE);
        let stop = Arc::new(AtomicBool::new(false));
        let mode = Arc::new(AtomicU8::new(mode_to_u8(navi.default_mode)));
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
        let config = Arc::new(config.clone());
        let combo_codes = Arc::new(combo_codes);
        // Bounded(1): readers only signal "live state changed"; extra
        // signals while one is pending add nothing.
        let (live_notify, notify_rx) = bounded::<()>(1);
        let publisher = hub.and_then(|hub| {
            let notify_rx = notify_rx;
            let stop = Arc::clone(&stop);
            let mode = Arc::clone(&mode);
            let devices = Arc::clone(&devices);
            let connected = Arc::clone(&connected);
            let live = Arc::clone(&live);
            let discovery = Arc::clone(&discovery);
            thread::Builder::new()
                .name("niri-xmb-gamepad-publisher".into())
                .spawn(move || {
                    gamepad_publisher_loop(
                        hub,
                        notify_rx,
                        stop,
                        mode,
                        preset,
                        open_combo,
                        devices,
                        connected,
                        live,
                        discovery,
                    )
                })
                .map_err(|error| {
                    tracing::error!(%error, "failed to start gamepad publisher; live stream disabled");
                })
                .ok()
        });
        let supervisor = {
            let tx = tx.clone();
            let wake = wake.clone();
            let stop = Arc::clone(&stop);
            let config = Arc::clone(&config);
            let combo_codes = Arc::clone(&combo_codes);
            let navi = Arc::clone(&navi);
            let mode = Arc::clone(&mode);
            let devices = Arc::clone(&devices);
            let connected = Arc::clone(&connected);
            let live = Arc::clone(&live);
            let live_notify = live_notify.clone();
            let discovery = Arc::clone(&discovery);
            thread::Builder::new()
                .name("niri-xmb-gamepad-hotplug".into())
                .spawn(move || {
                    supervisor_loop(
                        config,
                        combo_codes,
                        navi,
                        mode,
                        devices,
                        connected,
                        live,
                        discovery,
                        tx,
                        wake,
                        stop,
                        live_notify,
                    )
                })
        };
        match supervisor {
            Ok(handle) => Some(Self {
                rx,
                stop,
                mode,
                preset,
                open_combo,
                devices,
                connected,
                live,
                live_notify,
                discovery,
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
        mode_from_u8(self.mode.load(Ordering::Relaxed))
    }

    /// Current mode, configured preset, combo availability, and reader count.
    pub fn status(&self) -> GamepadStatus {
        build_status(
            &self.mode,
            self.preset,
            self.open_combo,
            &self.devices,
            &self.connected,
            &self.live,
            &self.discovery,
        )
    }

    /// Next queued event, if any. Called by the daemon loop after a wake.
    pub fn try_recv(&self) -> Option<GamepadEvent> {
        self.rx.try_recv().ok()
    }
}

impl Drop for GamepadService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wake the publisher so it sees `stop` instead of parking on recv.
        let _ = self.live_notify.try_send(());
        if let Some(supervisor) = self.supervisor.take() {
            let _ = supervisor.join();
        }
        let _ = self.live_notify.try_send(());
        if let Some(publisher) = self.publisher.take() {
            let _ = publisher.join();
        }
    }
}

fn apply_mode_grab(device: &mut Device, mode: GamepadMode, grab_in_navi: bool, path: &Path) {
    match (mode, grab_in_navi) {
        (GamepadMode::Navi, true) => {
            if let Err(error) = device.grab() {
                tracing::warn!(
                    path = %path.display(),
                    %error,
                    "cannot grab gamepad for navi mode"
                );
            }
        }
        (GamepadMode::Game, _) => {
            if let Err(error) = device.ungrab() {
                tracing::debug!(
                    path = %path.display(),
                    %error,
                    "cannot ungrab gamepad after navi mode"
                );
            }
        }
        (GamepadMode::Navi, false) => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn supervisor_loop(
    config: Arc<GamepadConfig>,
    combo_codes: Arc<HashSet<u16>>,
    navi: Arc<NaviRuntime>,
    mode: Arc<AtomicU8>,
    devices: Arc<AtomicUsize>,
    connected: Arc<Mutex<Vec<GamepadDeviceStatus>>>,
    live: Arc<Mutex<HashMap<String, GamepadLive>>>,
    discovery: Arc<Mutex<GamepadDiscoveryStatus>>,
    tx: Sender<GamepadEvent>,
    wake: WakeHandle,
    stop: Arc<AtomicBool>,
    live_notify: Sender<()>,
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

    while !stop.load(Ordering::Relaxed) {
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
        if let Ok(mut d) = discovery.lock() {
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
                if let Ok(mut d) = discovery.lock() {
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
            match start_reader(
                &path,
                &config,
                &combo_codes,
                &navi,
                &mode,
                &live,
                &tx,
                &wake,
                &live_notify,
            ) {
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
                    if let Ok(mut d) = discovery.lock() {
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

        devices.store(active.len(), Ordering::Relaxed);
        if let Ok(mut connected) = connected.lock() {
            let mut next: Vec<GamepadDeviceStatus> = active
                .values()
                .map(|reader| GamepadDeviceStatus {
                    path: reader.path.display().to_string(),
                    name: reader.name.clone(),
                    preset: reader.preset,
                    vendor: reader.vendor,
                    product: reader.product,
                })
                .collect();
            next.sort_by(|a, b| a.path.cmp(&b.path));
            if *connected != next {
                *connected = next;
                let _ = live_notify.try_send(());
            }
        }
        if let Ok(mut live) = live.lock() {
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
            && mode_from_u8(mode.load(Ordering::Relaxed)) != GamepadMode::Game
        {
            mode.store(mode_to_u8(GamepadMode::Game), Ordering::Relaxed);
            let _ = tx.try_send(GamepadEvent::ModeChanged(GamepadMode::Game));
            had_active = false;
        }

        let deadline = Instant::now() + HOTPLUG_POLL_INTERVAL;
        while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
            thread::sleep(HOTPLUG_SLEEP_SLICE);
        }
    }

    for (node, reader) in active.drain() {
        reader.stop.store(true, Ordering::Relaxed);
        let _ = reader.handle.join();
        tracing::debug!(path = %node.path.display(), "gamepad reader stopped");
    }
    devices.store(0, Ordering::Relaxed);
    if let Ok(mut connected) = connected.lock() {
        connected.clear();
    }
    if let Ok(mut live) = live.lock() {
        live.clear();
    }
    tracing::info!("gamepad hotplug watcher stopped");
}

#[allow(clippy::too_many_arguments)]
fn start_reader(
    path: &Path,
    config: &GamepadConfig,
    combo_codes: &HashSet<u16>,
    navi: &NaviRuntime,
    mode: &Arc<AtomicU8>,
    live: &Arc<Mutex<HashMap<String, GamepadLive>>>,
    tx: &Sender<GamepadEvent>,
    wake: &WakeHandle,
    live_notify: &Sender<()>,
) -> Result<Option<ActiveReader>> {
    let device =
        Device::open(path).with_context(|| format!("cannot open gamepad {}", path.display()))?;
    device
        .set_nonblocking(true)
        .with_context(|| format!("cannot make gamepad nonblocking: {}", path.display()))?;
    let preset = match config.preset {
        GamepadPreset::Auto => detect_preset(path, &device),
        preset => preset,
    };
    record_controller(path, &device, preset);
    let bindings = binding_map_for(config, preset)
        .with_context(|| format!("gamepad bindings for {}", path.display()))?;
    let navi_has_input =
        navi.pointer.enabled || !navi.bindings.is_empty() || !navi.layers.is_empty();
    if !has_gamepad_input(&bindings, combo_codes) && !navi_has_input {
        tracing::warn!(
            path = %path.display(),
            preset = ?preset,
            "gamepad has no button bindings, open combo, or navi input; skipping"
        );
        return Ok(None);
    }

    let name = device.name().unwrap_or("unknown").to_string();
    let input_id = device.input_id();
    let (vendor, product) = (input_id.vendor(), input_id.product());
    let binding_count = bindings.len();
    let bindings = Arc::new(bindings);
    let combo_codes = combo_codes.clone();
    let navi = Arc::new(navi.clone());
    let mode = Arc::clone(mode);
    let live = Arc::clone(live);
    let live_key = path.display().to_string();
    let reader_stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&reader_stop);
    let thread_path = path.to_path_buf();
    let tx = tx.clone();
    let wake = wake.clone();
    let live_notify = live_notify.clone();
    let handle = thread::Builder::new()
        .name("niri-xmb-gamepad".into())
        .spawn(move || {
            if let Ok(mut live) = live.lock() {
                live.insert(live_key.clone(), GamepadLive::default());
            }
            let _ = live_notify.try_send(());
            reader_loop(
                thread_path,
                device,
                preset,
                bindings,
                combo_codes,
                navi,
                mode,
                Arc::clone(&live),
                tx,
                wake,
                thread_stop,
                live_notify.clone(),
            );
            if let Ok(mut live) = live.lock() {
                live.remove(&live_key);
            }
            let _ = live_notify.try_send(());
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
    }))
}

fn queue_gamepad_event(
    tx: &Sender<GamepadEvent>,
    event: GamepadEvent,
    full_logged: &mut bool,
) -> Result<bool, ()> {
    match tx.try_send(event) {
        Ok(()) => Ok(true),
        Err(TrySendError::Full(_)) => {
            if !*full_logged {
                *full_logged = true;
                tracing::warn!("gamepad event queue full; dropping input");
            }
            Ok(false)
        }
        Err(TrySendError::Disconnected(_)) => Err(()),
    }
}

#[allow(clippy::too_many_arguments)]
fn reader_loop(
    path: PathBuf,
    mut device: Device,
    preset: GamepadPreset,
    bindings: Arc<HashMap<u16, GamepadAction>>,
    combo_codes: HashSet<u16>,
    navi: Arc<NaviRuntime>,
    mode: Arc<AtomicU8>,
    live: Arc<Mutex<HashMap<String, GamepadLive>>>,
    tx: Sender<GamepadEvent>,
    wake: WakeHandle,
    stop: Arc<AtomicBool>,
    live_notify: Sender<()>,
) {
    let ranges = device_axis_ranges(&device);
    let live_key = path.display().to_string();
    let mut xmb_tracker = HatTracker::new(combo_codes);
    let mut navi_tracker = NaviTracker::new(Arc::clone(&navi), ranges.clone());
    let mut mode_combo = ComboTracker::new(navi.mode_toggle.clone());
    let mut last_mode = mode_from_u8(mode.load(Ordering::Relaxed));
    apply_mode_grab(&mut device, last_mode, navi.grab_in_navi, &path);
    let mut full_logged = false;

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }

        let observed_mode = mode_from_u8(mode.load(Ordering::Relaxed));
        if observed_mode != last_mode {
            apply_mode_grab(&mut device, observed_mode, navi.grab_in_navi, &path);
            let _ = navi_tracker.reset();
            last_mode = observed_mode;
            if let Ok(mut live) = live.lock()
                && let Some(state) = live.get_mut(&live_key)
            {
                state.clear();
            }
            let _ = live_notify.try_send(());
        }

        let timeout = if last_mode == GamepadMode::Navi {
            &NAVI_POLL_TIMEOUT
        } else {
            &POLL_TIMEOUT
        };
        let mut fds = [PollFd::new(&device, PollFlags::IN)];
        match poll(&mut fds, Some(timeout)) {
            Ok(0) => {
                if last_mode == GamepadMode::Navi {
                    let mut sent = false;
                    for event in navi_tracker.tick() {
                        let Ok(queued) = queue_gamepad_event(&tx, event, &mut full_logged) else {
                            return;
                        };
                        sent |= queued;
                    }
                    if sent {
                        wake.wake();
                    }
                }
                continue;
            }
            Ok(_) => {
                let ready = fds[0].revents();
                if ready.intersects(PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL) {
                    break;
                }
                if !ready.contains(PollFlags::IN) {
                    continue;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "gamepad poll failed");
                break;
            }
        }

        let events = match device.fetch_events() {
            Ok(events) => events.collect::<Vec<_>>(),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => Vec::new(),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => Vec::new(),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "gamepad read failed");
                break;
            }
        };

        let mut sent = false;
        let mut live_changed = false;
        for raw_event in events {
            let event = normalize_event_for_preset(&raw_event, preset);
            if let Ok(mut live) = live.lock()
                && let Some(state) = live.get_mut(&live_key)
            {
                live_changed |= state.record(&event, &ranges);
            }
            if event.event_type() == EventType::KEY && mode_combo.feed(event.code(), event.value())
            {
                let next = toggle_mode(&mode);
                apply_mode_grab(&mut device, next, navi.grab_in_navi, &path);
                let _ = navi_tracker.reset();
                last_mode = next;
                if let Ok(mut live) = live.lock()
                    && let Some(state) = live.get_mut(&live_key)
                {
                    state.clear();
                }
                live_changed = true;
                let Ok(queued) =
                    queue_gamepad_event(&tx, GamepadEvent::ModeChanged(next), &mut full_logged)
                else {
                    return;
                };
                sent |= queued;
                continue;
            }

            if let Some(action) = xmb_tracker.update(&event, &bindings)
                && last_mode == GamepadMode::Navi
            {
                let Ok(queued) =
                    queue_gamepad_event(&tx, GamepadEvent::Xmb(action), &mut full_logged)
                else {
                    return;
                };
                sent |= queued;
            }

            if last_mode == GamepadMode::Navi {
                for navi_event in navi_tracker.update(&event) {
                    let Ok(queued) = queue_gamepad_event(&tx, navi_event, &mut full_logged) else {
                        return;
                    };
                    sent |= queued;
                }
            }
        }

        if last_mode == GamepadMode::Navi {
            for event in navi_tracker.tick() {
                let Ok(queued) = queue_gamepad_event(&tx, event, &mut full_logged) else {
                    return;
                };
                sent |= queued;
            }
        }
        if live_changed {
            let _ = live_notify.try_send(());
        }
        if sent {
            wake.wake();
        }
    }
    tracing::debug!(path = %path.display(), "gamepad reader stopped");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wayland::WakePipe;

    #[test]
    fn disabled_gamepad_does_not_start_a_service() {
        let wake = WakePipe::new().unwrap().handle();
        assert!(GamepadService::start(&GamepadConfig::default(), wake, None).is_none());
    }
}
