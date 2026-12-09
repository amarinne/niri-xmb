//! Read-only gamepad status types, live state, and the push publisher.

use super::context::PadContext;
use super::navi::{is_hat_axis, is_trigger_axis, normalize_signed, normalize_unsigned};
use crate::config::{GamepadHints, GamepadMode, GamepadPreset};
use crate::wake::WakeHandle;
use crossbeam_channel::{Receiver, Sender};
use evdev::{EventType, InputEvent};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// One controller currently owned by a reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamepadDeviceStatus {
    pub path: String,
    pub name: String,
    pub preset: GamepadPreset,
    /// USB vendor/product from `input_id`, for tester-style device headers.
    pub vendor: u16,
    pub product: u16,
    pub hints: GamepadHints,
}

/// Read-only gamepad state exposed by the daemon status response.
#[derive(Debug, Clone, PartialEq)]
pub struct GamepadStatus {
    pub mode: GamepadMode,
    pub default_controls: bool,
    pub hints: GamepadHints,
    pub hints_resolved: GamepadHints,
    pub active_device: Option<String>,
    pub readers: Vec<GamepadReaderStatus>,
    pub preset: GamepadPreset,
    pub open_combo: bool,
    pub devices: usize,
    pub connected: Vec<GamepadDeviceStatus>,
    /// Per-device button and axis state for diagnostics, sorted by path.
    pub live: Vec<GamepadDeviceLive>,
    /// Additive automatic-discovery diagnostics.
    pub discovery: Option<GamepadDiscoveryStatus>,
}

pub use super::shared::GamepadDiscoveryError;

#[derive(Debug, Clone, PartialEq)]
pub struct GamepadDiscoveryStatus {
    pub mode: String,
    pub last_scan_ms: u64,
    pub candidates: usize,
    pub accepted: usize,
    pub rejected: usize,
    pub errors: Vec<GamepadDiscoveryError>,
}

/// A reader can be open but temporarily unable to own a grabbed pad.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct GamepadReaderStatus {
    pub path: String,
    pub owns_pad: bool,
    pub grabbed: bool,
    pub grab_error: Option<String>,
}

/// A controller's currently held buttons and normalized axes.
#[derive(Debug, Clone, PartialEq)]
pub struct GamepadDeviceLive {
    pub path: String,
    /// Held evdev key codes.
    pub buttons: BTreeSet<u16>,
    /// Absolute axis code to a normalized value: -1..1 for sticks and hats,
    /// 0..1 for triggers.
    pub axes: BTreeMap<u16, f32>,
}

/// Live button and axis state owned by one reader thread.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct GamepadLive {
    buttons: BTreeSet<u16>,
    axes: BTreeMap<u16, f32>,
    pub(super) last_input: Option<Instant>,
    deliberate_since: Option<Instant>,
    deliberate_notified: bool,
}

impl GamepadLive {
    /// Fold one evdev event into the state read by `status`. Returns true
    /// when the visible state actually changed, so callers can skip
    /// publishing duplicate frames for repeated axis reports.
    pub(super) fn record(
        &mut self,
        event: &InputEvent,
        ranges: &HashMap<u16, (i32, i32)>,
        now: Instant,
    ) -> bool {
        let code = event.code();
        if event.event_type() == EventType::KEY && event.value() == 1 {
            self.last_input = Some(now);
        }
        match event.event_type() {
            EventType::KEY => {
                if event.value() == 0 {
                    self.buttons.remove(&code)
                } else {
                    self.buttons.insert(code)
                }
            }
            EventType::ABSOLUTE => {
                let (min, max) = ranges
                    .get(&code)
                    .copied()
                    .unwrap_or(if is_trigger_axis(code) {
                        (0, 255)
                    } else if is_hat_axis(code) {
                        (-1, 1)
                    } else {
                        (i32::MIN, i32::MAX)
                    });
                let value = if is_hat_axis(code) {
                    event.value().signum() as f32
                } else if is_trigger_axis(code) {
                    normalize_unsigned(event.value(), min, max)
                } else {
                    normalize_signed(event.value(), min, max)
                };
                if is_hat_axis(code)
                    && value != 0.0
                    && self.axes.get(&code).copied().unwrap_or(0.0) != value
                {
                    self.last_input = Some(now);
                }
                self.axes.insert(code, value) != Some(value)
            }
            _ => false,
        }
    }

    /// Mark deliberate stick input once after 100 ms of deflection past 0.25.
    ///
    /// Re-arms only after sticks return within 0.25 so a held or drifted stick
    /// does not continuously advance `last_input` and spam telemetry/wakes.
    pub(super) fn deliberate_tick(&mut self, now: Instant) -> bool {
        let active = self.axes.iter().any(|(code, value)| {
            !is_trigger_axis(*code) && !is_hat_axis(*code) && value.abs() > 0.25
        });
        if active {
            let since = self.deliberate_since.get_or_insert(now);
            if !self.deliberate_notified
                && now.saturating_duration_since(*since) >= Duration::from_millis(100)
            {
                self.last_input = Some(now);
                self.deliberate_notified = true;
                return true;
            }
        } else {
            self.deliberate_since = None;
            self.deliberate_notified = false;
        }
        false
    }

    pub(super) fn deliberate_pending(&self) -> bool {
        self.deliberate_since.is_some() && !self.deliberate_notified
    }

    #[cfg(test)]
    pub(super) fn clear(&mut self) {
        self.buttons.clear();
        self.axes.clear();
        self.deliberate_since = None;
        self.deliberate_notified = false;
    }
}

/// Mutable state shared between the hotplug supervisor, readers, and status
/// publisher behind a single lock so `build_status` takes one tear-free
/// snapshot instead of seven separate lock acquisitions.
pub(super) struct GamepadSharedState {
    pub(super) context: PadContext,
    pub(super) readers: HashMap<String, GamepadReaderStatus>,
    pub(super) reader_wakes: HashMap<String, WakeHandle>,
    pub(super) connected: Vec<GamepadDeviceStatus>,
    pub(super) live: HashMap<String, GamepadLive>,
    pub(super) discovery: GamepadDiscoveryStatus,
}

impl GamepadSharedState {
    pub(super) fn wake_all_readers(&self) {
        for wake in self.reader_wakes.values() {
            wake.wake();
        }
    }
}

/// Handles shared by the hotplug supervisor, the reader threads, and the
/// status publisher.
///
/// Every field is already a cheap handle (an `Arc` or a channel sender), so a
/// clone only bumps refcounts. Passing one struct keeps the thread entry
/// points small instead of repeating the same arguments.
#[derive(Clone)]
pub(super) struct GamepadShared {
    pub(super) stop: Arc<AtomicBool>,
    /// Lock-free mirror of `state.context.generation` (emission ownership) for
    /// hot-path checks in `try_recv` and reader loops.
    pub(super) generation: Arc<AtomicU64>,
    /// Lock-free mirror of `state.context.revision` (all focus/mode updates)
    /// for hot-path reader latch invalidation.
    pub(super) revision: Arc<AtomicU64>,
    pub(super) state: Arc<Mutex<GamepadSharedState>>,
    pub(super) hints: GamepadHints,
    pub(super) preset: GamepadPreset,
    pub(super) open_combo: bool,
    pub(super) live_notify: Sender<()>,
    pub(super) wake: WakeHandle,
}

impl GamepadShared {
    pub(super) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub(super) fn publish_context(&self, context: &PadContext) {
        self.generation.store(context.generation, Ordering::Release);
        self.revision.store(context.revision, Ordering::Release);
    }
}

pub(super) fn active_device_in(state: &GamepadSharedState) -> Option<String> {
    state
        .connected
        .iter()
        .filter(|device| state.live.contains_key(&device.path))
        .min_by_key(|device| {
            (
                std::cmp::Reverse(state.live[&device.path].last_input),
                &device.path,
            )
        })
        .map(|device| device.path.clone())
}

/// Whether a live entry should be kept while its reader is still active.
///
/// Live keys are the reader's display path (`by-id` when available, otherwise
/// the event node). They must be compared against active reader display paths,
/// not node event paths: comparing against node paths drops `by-id` entries on
/// every hotplug tick, orphans the reader's live slot so later input has
/// nowhere to record, and freezes the studio telemetry until a reconnect.
pub(super) fn live_session_is_active(live_path: &str, reader_paths: &[String]) -> bool {
    reader_paths.iter().any(|path| path == live_path)
}

/// Serialise gamepad state exactly as `status` exposes it under `gamepad`,
/// so the pushed stream frames and the one-shot response never diverge.
pub fn gamepad_status_json(status: Option<&GamepadStatus>) -> serde_json::Value {
    serde_json::json!({
        "enabled": status.is_some(),
        "mode": status.map(|status| match status.mode {
            GamepadMode::Game => "game",
            GamepadMode::Navi => "navi",
        }),
        "preset": status.map(|status| status.preset),
        "default_controls": status.is_some_and(|status| status.default_controls),
        "hints": status.map_or(GamepadHints::Auto, |status| status.hints),
        "hints_resolved": status.map_or(GamepadHints::Xbox, |status| status.hints_resolved),
        "active_device": status.and_then(|status| status.active_device.as_ref()),
        "readers": status.map(|status| &status.readers).cloned().unwrap_or_default(),
        "open_combo": status.is_some_and(|status| status.open_combo),
        "devices": status.map_or(0, |status| status.devices),
        "connected": status.map(|status| {
            status.connected.iter().map(|device| serde_json::json!({
                "path": device.path,
                "name": device.name,
                "preset": device.preset,
                "vendor": device.vendor,
                "product": device.product,
                "hints": device.hints,
            })).collect::<Vec<_>>()
        }).unwrap_or_default(),
        "live": status.map(|status| {
            status.live.iter().map(|device| serde_json::json!({
                "path": device.path,
                "buttons": device.buttons.iter().map(|code| {
                    format!("{:?}", evdev::KeyCode(*code))
                }).collect::<Vec<_>>(),
                "axes": device.axes.iter().map(|(code, value)| {
                    (format!("{:?}", evdev::AbsoluteAxisCode(*code)), serde_json::json!(value))
                }).collect::<serde_json::Map<String, serde_json::Value>>(),
            })).collect::<Vec<_>>()
        }).unwrap_or_default(),
        "discovery": status.and_then(|status| status.discovery.as_ref()).map(|d| serde_json::json!({
            "mode": d.mode,
            "last_scan_ms": d.last_scan_ms,
            "candidates": d.candidates,
            "accepted": d.accepted,
            "rejected": d.rejected,
            "errors": d.errors.iter().map(|e| serde_json::json!({"kind": e.kind, "path": e.path})).collect::<Vec<_>>(),
        })),
    })
}

pub(super) fn build_status(shared: &GamepadShared) -> GamepadStatus {
    let state = shared.state.lock().unwrap();
    let mode = state.context.mode();
    let default_controls = state.context.default_controls;
    let active_device = active_device_in(&state);
    let hints_resolved = if shared.hints == GamepadHints::Auto {
        state
            .connected
            .iter()
            .find(|device| Some(&device.path) == active_device.as_ref())
            .map_or(GamepadHints::Xbox, |device| device.hints)
    } else {
        shared.hints
    };
    let mut readers: Vec<_> = state.readers.values().cloned().collect();
    readers.sort_by(|a, b| a.path.cmp(&b.path));
    let connected = state.connected.clone();
    let devices = connected.len();
    let mut live: Vec<GamepadDeviceLive> = state
        .live
        .iter()
        .map(|(path, entry)| GamepadDeviceLive {
            path: path.clone(),
            buttons: entry.buttons.clone(),
            axes: entry.axes.clone(),
        })
        .collect();
    live.sort_by(|a, b| a.path.cmp(&b.path));
    let discovery = Some(state.discovery.clone());
    drop(state);
    GamepadStatus {
        mode,
        default_controls,
        hints: shared.hints,
        hints_resolved,
        active_device,
        readers,
        preset: shared.preset,
        open_combo: !default_controls && shared.open_combo,
        devices,
        connected,
        live,
        discovery,
    }
}

/// Push live gamepad frames to stream subscribers as state changes arrive.
///
/// Blocks on the notify channel (never polls), coalesces bursts through a
/// bounded(1) channel, and publishes at most once per 16 ms (~60 Hz), which
/// matches the fastest rate a display can show anyway.
pub(super) fn gamepad_publisher_loop(
    hub: Arc<crate::subscribe::SubscriptionHub>,
    notify_rx: Receiver<()>,
    shared: GamepadShared,
) {
    let mut last_publish: Option<Instant> = None;
    let mut last_payload: Option<String> = None;
    loop {
        if shared.stop.load(Ordering::Relaxed) {
            return;
        }
        // Publish current state once at startup so a subscriber that joins
        // an idle desktop still gets a gamepad frame immediately.
        if last_publish.is_some() && notify_rx.recv().is_err() {
            return;
        }
        if let Some(last) = last_publish {
            let earliest = last + Duration::from_millis(16);
            let now = Instant::now();
            if earliest > now {
                thread::sleep(earliest - now);
            }
        }
        while notify_rx.try_recv().is_ok() {}
        if shared.stop.load(Ordering::Relaxed) {
            return;
        }
        let status = build_status(&shared);
        let payload = gamepad_status_json(Some(&status)).to_string();
        if last_payload.as_deref() != Some(payload.as_str()) {
            hub.publish_gamepad(&payload);
            last_payload = Some(payload);
        }
        last_publish = Some(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad::test_support::{abs, hat, key};
    use evdev::{AbsoluteAxisCode, KeyCode};

    #[test]
    fn live_state_tracks_buttons_and_normalizes_axes() {
        let now = Instant::now();
        let mut live = GamepadLive::default();
        let ranges = HashMap::from([
            (AbsoluteAxisCode::ABS_X.0, (-32768, 32767)),
            (AbsoluteAxisCode::ABS_Z.0, (0, 255)),
        ]);
        live.record(&key(KeyCode::BTN_SOUTH, 1), &ranges, now);
        assert!(live.buttons.contains(&KeyCode::BTN_SOUTH.0));
        live.record(&key(KeyCode::BTN_SOUTH, 0), &ranges, now);
        assert!(live.buttons.is_empty());
        live.record(&abs(AbsoluteAxisCode::ABS_Z, 128), &ranges, now);
        let trigger = live.axes[&AbsoluteAxisCode::ABS_Z.0];
        assert!((trigger - 0.502).abs() < 0.01, "{trigger}");
        live.record(&abs(AbsoluteAxisCode::ABS_X, 32767), &ranges, now);
        assert!((live.axes[&AbsoluteAxisCode::ABS_X.0] - 1.0).abs() < 0.01);
        live.record(&hat(AbsoluteAxisCode::ABS_HAT0X, -1), &ranges, now);
        assert_eq!(live.axes[&AbsoluteAxisCode::ABS_HAT0X.0], -1.0);
        // Change reporting drives the push publisher: repeats are not
        // changes, new values are.
        assert!(!live.record(&hat(AbsoluteAxisCode::ABS_HAT0X, -1), &ranges, now));
        assert!(live.record(&hat(AbsoluteAxisCode::ABS_HAT0X, 1), &ranges, now));
        assert!(live.record(&key(KeyCode::BTN_SOUTH, 1), &ranges, now));
        assert!(!live.record(&key(KeyCode::BTN_SOUTH, 1), &ranges, now));
        live.clear();
        assert!(live.buttons.is_empty() && live.axes.is_empty());
    }

    #[test]
    fn live_retain_keeps_by_id_reader_paths_and_drops_stale() {
        let by_id = String::from("/dev/input/by-id/usb-Flydigi_Flydigi_VADER4-event-joystick");
        let event_node = String::from("/dev/input/event5");
        // Active reader owns the by-id display path while its node is event5.
        let reader_paths = vec![by_id.clone()];
        assert!(live_session_is_active(&by_id, &reader_paths));
        // A stale entry from a disconnected controller is dropped.
        assert!(!live_session_is_active(
            "/dev/input/by-id/usb-Old_Old-event-joystick",
            &reader_paths
        ));
        // The node event path alone is not a live key when by-id is in use;
        // the old node-path comparison dropped the live entry every tick.
        assert!(!live_session_is_active(&event_node, &reader_paths));
        // Explicit-path setups where display == node still retain.
        let explicit = vec![event_node.clone()];
        assert!(live_session_is_active(&event_node, &explicit));
    }

    #[test]
    fn live_state_tracks_xbox_sticks_and_triggers_neutral_and_live() {
        let now = Instant::now();
        let mut live = GamepadLive::default();
        let ranges = HashMap::from([
            (AbsoluteAxisCode::ABS_X.0, (-32768, 32767)),
            (AbsoluteAxisCode::ABS_Y.0, (-32768, 32767)),
            (AbsoluteAxisCode::ABS_RX.0, (-32768, 32767)),
            (AbsoluteAxisCode::ABS_RY.0, (-32768, 32767)),
            (AbsoluteAxisCode::ABS_Z.0, (0, 255)),
            (AbsoluteAxisCode::ABS_RZ.0, (0, 255)),
        ]);
        // Neutral sticks center near 0 and neutral triggers read 0.
        for axis in [
            AbsoluteAxisCode::ABS_X,
            AbsoluteAxisCode::ABS_Y,
            AbsoluteAxisCode::ABS_RX,
            AbsoluteAxisCode::ABS_RY,
        ] {
            live.record(&abs(axis, 0), &ranges, now);
            assert!(
                live.axes[&axis.0].abs() < 0.01,
                "neutral {:?} should read ~0, got {}",
                axis,
                live.axes[&axis.0]
            );
        }
        live.record(&abs(AbsoluteAxisCode::ABS_Z, 0), &ranges, now);
        live.record(&abs(AbsoluteAxisCode::ABS_RZ, 0), &ranges, now);
        assert_eq!(live.axes[&AbsoluteAxisCode::ABS_Z.0], 0.0);
        assert_eq!(live.axes[&AbsoluteAxisCode::ABS_RZ.0], 0.0);
        // Non-neutral deflection normalizes to the expected live range.
        live.record(&abs(AbsoluteAxisCode::ABS_X, 16384), &ranges, now);
        assert!((live.axes[&AbsoluteAxisCode::ABS_X.0] - 0.5).abs() < 0.02);
        live.record(&abs(AbsoluteAxisCode::ABS_Z, 255), &ranges, now);
        assert_eq!(live.axes[&AbsoluteAxisCode::ABS_Z.0], 1.0);
        live.record(&abs(AbsoluteAxisCode::ABS_RZ, 128), &ranges, now);
        assert!((live.axes[&AbsoluteAxisCode::ABS_RZ.0] - 0.502).abs() < 0.01);
        // Returning to neutral is a visible change, not a duplicate.
        assert!(live.record(&abs(AbsoluteAxisCode::ABS_X, 0), &ranges, now));
        assert!(live.axes[&AbsoluteAxisCode::ABS_X.0].abs() < 0.01);
    }
}

#[cfg(test)]
mod studio_status_tests {
    use super::*;
    use crate::wake::WakePipe;
    use evdev::KeyCode;

    #[test]
    fn active_pad_hints_and_reader_ownership_share_status_and_stream_contract() {
        let wake = WakePipe::new().unwrap();
        let (notify, _) = crossbeam_channel::bounded(1);
        let device = |path: &str, hints| GamepadDeviceStatus {
            path: path.into(),
            name: "pad".into(),
            preset: GamepadPreset::None,
            vendor: 0,
            product: 0,
            hints,
        };
        let shared = GamepadShared {
            stop: Arc::new(AtomicBool::new(false)),
            generation: Arc::new(AtomicU64::new(0)),
            revision: Arc::new(AtomicU64::new(0)),
            state: Arc::new(Mutex::new(GamepadSharedState {
                context: PadContext::new(GamepadMode::Game),
                reader_wakes: HashMap::new(),
                connected: vec![
                    device("b", GamepadHints::Nintendo),
                    device("a", GamepadHints::Playstation),
                ],
                live: HashMap::from([
                    ("a".into(), GamepadLive::default()),
                    ("b".into(), GamepadLive::default()),
                ]),
                discovery: GamepadDiscoveryStatus {
                    mode: "automatic".into(),
                    last_scan_ms: 0,
                    candidates: 2,
                    accepted: 2,
                    rejected: 0,
                    errors: vec![],
                },
                readers: HashMap::from([(
                    "a".into(),
                    GamepadReaderStatus {
                        path: "a".into(),
                        owns_pad: false,
                        grabbed: false,
                        grab_error: Some("Device or resource busy (os error 16)".into()),
                    },
                )]),
            })),
            hints: GamepadHints::Auto,
            preset: GamepadPreset::None,
            open_combo: true,
            live_notify: notify,
            wake: wake.handle(),
        };
        let status = build_status(&shared);
        assert_eq!(status.active_device.as_deref(), Some("a"));
        assert_eq!(status.hints_resolved, GamepadHints::Playstation);
        shared
            .state
            .lock()
            .unwrap()
            .live
            .get_mut("b")
            .unwrap()
            .record(
                &InputEvent::new(EventType::KEY.0, KeyCode::BTN_SOUTH.0, 1),
                &HashMap::new(),
                Instant::now(),
            );
        let status = build_status(&shared);
        assert_eq!(status.active_device.as_deref(), Some("b"));
        assert_eq!(status.hints_resolved, GamepadHints::Nintendo);
        let json = gamepad_status_json(Some(&status));
        assert_eq!(json["hints"], "auto");
        assert_eq!(json["hints_resolved"], "nintendo");
        assert!(json.get("studio_effective").is_none());
        assert!(gamepad_status_json(None).get("studio_effective").is_none());
        assert_eq!(json["readers"][0]["owns_pad"], false);
        assert!(
            json["readers"][0]["grab_error"]
                .as_str()
                .unwrap()
                .contains("busy")
        );
        {
            let mut state = shared.state.lock().unwrap();
            state.live.remove("b");
            state.connected.retain(|device| device.path != "b");
        }
        assert_eq!(
            build_status(&shared).hints_resolved,
            GamepadHints::Playstation
        );
        shared.state.lock().unwrap().live.clear();
        assert_eq!(build_status(&shared).hints_resolved, GamepadHints::Xbox);
        let mut shared = shared;
        shared.hints = GamepadHints::Nintendo;
        assert_eq!(build_status(&shared).hints_resolved, GamepadHints::Nintendo);
        shared.state.lock().unwrap().context.defaults(true);
        assert_eq!(
            gamepad_status_json(Some(&build_status(&shared)))["default_controls"],
            true
        );
        let disabled = gamepad_status_json(None);
        assert_eq!(disabled["enabled"], false);
        assert!(disabled["readers"].as_array().unwrap().is_empty());
        assert_eq!(disabled["hints_resolved"], "xbox");
    }

    #[test]
    fn stick_drift_does_not_select_pad_until_deliberate_input_is_sustained() {
        let now = Instant::now();
        let mut live = GamepadLive::default();
        live.axes.insert(evdev::AbsoluteAxisCode::ABS_X.0, 0.2);
        assert!(!live.deliberate_tick(now));
        assert!(!live.deliberate_tick(now + Duration::from_secs(1)));
        assert!(live.last_input.is_none());
        live.axes.insert(evdev::AbsoluteAxisCode::ABS_X.0, 0.8);
        assert!(!live.deliberate_tick(now + Duration::from_secs(2)));
        assert!(!live.deliberate_tick(now + Duration::from_millis(2099)));
        assert!(live.last_input.is_none());
        assert!(live.deliberate_tick(now + Duration::from_millis(2100)));
        let first_stamp = live.last_input;
        assert!(first_stamp.is_some());

        // Continued holding must not re-fire or keep advancing last_input.
        assert!(!live.deliberate_tick(now + Duration::from_millis(2108)));
        assert!(!live.deliberate_tick(now + Duration::from_secs(5)));
        assert_eq!(live.last_input, first_stamp);

        // Returning within 0.25 re-arms deliberate detection for the next hold.
        live.axes.insert(evdev::AbsoluteAxisCode::ABS_X.0, 0.1);
        assert!(!live.deliberate_tick(now + Duration::from_secs(6)));
        live.axes.insert(evdev::AbsoluteAxisCode::ABS_X.0, -0.7);
        assert!(!live.deliberate_tick(now + Duration::from_secs(7)));
        assert!(live.deliberate_tick(now + Duration::from_millis(7100)));
        assert!(live.last_input > first_stamp);
    }

    #[test]
    fn held_stick_on_one_pad_does_not_steal_active_device_from_second_pad() {
        let now = Instant::now();
        let device = |path: &str| GamepadDeviceStatus {
            path: path.into(),
            name: "pad".into(),
            preset: GamepadPreset::Xbox,
            vendor: 0,
            product: 0,
            hints: GamepadHints::Xbox,
        };
        let mut state = GamepadSharedState {
            context: PadContext::new(GamepadMode::Game),
            readers: HashMap::new(),
            reader_wakes: HashMap::new(),
            connected: vec![device("pad-a"), device("pad-b")],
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
        };
        // Pad A holds stick past 0.25 -> crosses 100 ms once and becomes active.
        state
            .live
            .get_mut("pad-a")
            .unwrap()
            .axes
            .insert(evdev::AbsoluteAxisCode::ABS_X.0, 0.6);
        assert!(!state.live.get_mut("pad-a").unwrap().deliberate_tick(now));
        assert!(
            state
                .live
                .get_mut("pad-a")
                .unwrap()
                .deliberate_tick(now + Duration::from_millis(100))
        );
        assert_eq!(active_device_in(&state).as_deref(), Some("pad-a"));

        // Pad B presses a button -> takes over active_device.
        state.live.get_mut("pad-b").unwrap().record(
            &InputEvent::new(EventType::KEY.0, KeyCode::BTN_SOUTH.0, 1),
            &HashMap::new(),
            now + Duration::from_millis(200),
        );
        assert_eq!(active_device_in(&state).as_deref(), Some("pad-b"));

        // Further ticks while Pad A stays held/drifted do not steal active_device back.
        assert!(
            !state
                .live
                .get_mut("pad-a")
                .unwrap()
                .deliberate_tick(now + Duration::from_millis(300))
        );
        assert_eq!(active_device_in(&state).as_deref(), Some("pad-b"));
    }

    #[test]
    #[ignore]
    fn bench_slice3_build_status_60hz() {
        use std::hint::black_box;
        let wake = WakePipe::new().unwrap();
        let (notify, _) = crossbeam_channel::bounded(1);
        let device = |path: &str, hints| GamepadDeviceStatus {
            path: path.into(),
            name: "Flydigi VADER4".into(),
            preset: GamepadPreset::Xbox,
            vendor: 0x37d7,
            product: 0x2401,
            hints,
        };
        let mut live_a = GamepadLive::default();
        live_a.buttons.insert(KeyCode::BTN_SOUTH.0);
        live_a.axes.insert(evdev::AbsoluteAxisCode::ABS_X.0, 0.5);
        live_a.axes.insert(evdev::AbsoluteAxisCode::ABS_Y.0, -0.25);
        live_a.axes.insert(evdev::AbsoluteAxisCode::ABS_Z.0, 0.75);
        let mut live_b = GamepadLive::default();
        live_b.axes.insert(evdev::AbsoluteAxisCode::ABS_RX.0, 0.1);
        let shared = GamepadShared {
            stop: Arc::new(AtomicBool::new(false)),
            generation: Arc::new(AtomicU64::new(0)),
            revision: Arc::new(AtomicU64::new(0)),
            state: Arc::new(Mutex::new(GamepadSharedState {
                context: PadContext::new(GamepadMode::Navi),
                reader_wakes: HashMap::new(),
                connected: vec![
                    device(
                        "/dev/input/by-id/usb-Pad_A-event-joystick",
                        GamepadHints::Xbox,
                    ),
                    device(
                        "/dev/input/by-id/usb-Pad_B-event-joystick",
                        GamepadHints::Playstation,
                    ),
                ],
                live: HashMap::from([
                    ("/dev/input/by-id/usb-Pad_A-event-joystick".into(), live_a),
                    ("/dev/input/by-id/usb-Pad_B-event-joystick".into(), live_b),
                ]),
                discovery: GamepadDiscoveryStatus {
                    mode: "automatic".into(),
                    last_scan_ms: 2,
                    candidates: 2,
                    accepted: 2,
                    rejected: 4,
                    errors: vec![],
                },
                readers: HashMap::from([
                    (
                        "/dev/input/by-id/usb-Pad_A-event-joystick".into(),
                        GamepadReaderStatus {
                            path: "/dev/input/by-id/usb-Pad_A-event-joystick".into(),
                            owns_pad: true,
                            grabbed: true,
                            grab_error: None,
                        },
                    ),
                    (
                        "/dev/input/by-id/usb-Pad_B-event-joystick".into(),
                        GamepadReaderStatus {
                            path: "/dev/input/by-id/usb-Pad_B-event-joystick".into(),
                            owns_pad: true,
                            grabbed: true,
                            grab_error: None,
                        },
                    ),
                ]),
            })),
            hints: GamepadHints::Auto,
            preset: GamepadPreset::Auto,
            open_combo: true,
            live_notify: notify,
            wake: wake.handle(),
        };
        // 60 Hz for 100 simulated seconds = 6,000 calls (reported per 600 calls = 10s @ 60Hz and per call).
        let iters = 6_000usize;
        let t0 = Instant::now();
        for _ in 0..iters {
            black_box(build_status(&shared));
        }
        let elapsed = t0.elapsed();
        println!(
            "BENCH_SLICE3 build_status_60hz_10s(600_calls)={:.3}ms per_call={:.3}us",
            elapsed.as_secs_f64() * 1_000.0 * (600.0 / iters as f64),
            elapsed.as_secs_f64() * 1_000_000.0 / iters as f64,
        );
    }
}
