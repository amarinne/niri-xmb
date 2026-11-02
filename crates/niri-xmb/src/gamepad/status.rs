//! Read-only gamepad status types, live state, and the push publisher.

use super::mode_from_u8;
use super::navi::{is_hat_axis, is_trigger_axis, normalize_signed, normalize_unsigned};
use crate::config::{GamepadMode, GamepadPreset};
use crate::wayland::WakeHandle;
use crossbeam_channel::{Receiver, Sender};
use evdev::{EventType, InputEvent};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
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
}

/// Read-only gamepad state exposed by the daemon status response.
#[derive(Debug, Clone, PartialEq)]
pub struct GamepadStatus {
    pub mode: GamepadMode,
    pub preset: GamepadPreset,
    pub open_combo: bool,
    pub devices: usize,
    pub connected: Vec<GamepadDeviceStatus>,
    /// Per-device button and axis state for live overlays, sorted by path.
    pub live: Vec<GamepadDeviceLive>,
    /// Additive automatic-discovery diagnostics.
    pub discovery: Option<GamepadDiscoveryStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamepadDiscoveryError {
    pub kind: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GamepadDiscoveryStatus {
    pub mode: String,
    pub last_scan_ms: u64,
    pub candidates: usize,
    pub accepted: usize,
    pub rejected: usize,
    pub errors: Vec<GamepadDiscoveryError>,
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
    pub learning: Option<niri_xmb::xhb_grid::LearningState>,
}

/// Live button and axis state owned by one reader thread.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct GamepadLive {
    buttons: BTreeSet<u16>,
    axes: BTreeMap<u16, f32>,
    pub(super) learning: Option<niri_xmb::xhb_grid::LearningState>,
}

impl GamepadLive {
    /// Fold one evdev event into the state read by `status`. Returns true
    /// when the visible state actually changed, so callers can skip
    /// publishing duplicate frames for repeated axis reports.
    pub(super) fn record(&mut self, event: &InputEvent, ranges: &HashMap<u16, (i32, i32)>) -> bool {
        let code = event.code();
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
                self.axes.insert(code, value) != Some(value)
            }
            _ => false,
        }
    }

    pub(super) fn clear(&mut self) {
        self.buttons.clear();
        self.axes.clear();
        self.learning = None;
    }
}

/// Handles shared by the hotplug supervisor, the reader threads, and the
/// status publisher.
///
/// Every field is already a cheap handle (an `Arc` or a channel sender), so a
/// clone only bumps refcounts. Passing one struct keeps the thread entry
/// points small instead of repeating the same eight arguments.
#[derive(Clone)]
pub(super) struct GamepadShared {
    pub(super) stop: Arc<AtomicBool>,
    pub(super) mode: Arc<AtomicU8>,
    pub(super) preset: GamepadPreset,
    pub(super) open_combo: bool,
    pub(super) devices: Arc<AtomicUsize>,
    pub(super) connected: Arc<Mutex<Vec<GamepadDeviceStatus>>>,
    pub(super) live: Arc<Mutex<HashMap<String, GamepadLive>>>,
    pub(super) discovery: Arc<Mutex<GamepadDiscoveryStatus>>,
    pub(super) live_notify: Sender<()>,
    pub(super) wake: WakeHandle,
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
        "open_combo": status.is_some_and(|status| status.open_combo),
        "devices": status.map_or(0, |status| status.devices),
        "connected": status.map(|status| {
            status.connected.iter().map(|device| serde_json::json!({
                "path": device.path,
                "name": device.name,
                "preset": device.preset,
                "vendor": device.vendor,
                "product": device.product,
            })).collect::<Vec<_>>()
        }).unwrap_or_default(),
        "live": status.map(|status| {
            status.live.iter().map(|device| serde_json::json!({
                "path": device.path,
                "active_set": device.learning.as_ref().map(|state| state.active.map_or("base", |set| set.key())),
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
    GamepadStatus {
        mode: mode_from_u8(shared.mode.load(Ordering::Relaxed)),
        preset: shared.preset,
        open_combo: shared.open_combo,
        devices: shared.devices.load(Ordering::Relaxed),
        connected: shared
            .connected
            .lock()
            .map(|d| d.clone())
            .unwrap_or_default(),
        live: shared
            .live
            .lock()
            .map(|live| {
                let mut entries: Vec<GamepadDeviceLive> = live
                    .iter()
                    .map(|(path, state)| GamepadDeviceLive {
                        path: path.clone(),
                        buttons: state.buttons.clone(),
                        axes: state.axes.clone(),
                        learning: state.learning.clone(),
                    })
                    .collect();
                entries.sort_by(|a, b| a.path.cmp(&b.path));
                entries
            })
            .unwrap_or_default(),
        discovery: shared.discovery.lock().ok().map(|d| d.clone()),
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
        hub.publish_gamepad(&gamepad_status_json(Some(&status)).to_string());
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
        let mut live = GamepadLive::default();
        let ranges = HashMap::from([
            (AbsoluteAxisCode::ABS_X.0, (-32768, 32767)),
            (AbsoluteAxisCode::ABS_Z.0, (0, 255)),
        ]);
        live.record(&key(KeyCode::BTN_SOUTH, 1), &ranges);
        assert!(live.buttons.contains(&KeyCode::BTN_SOUTH.0));
        live.record(&key(KeyCode::BTN_SOUTH, 0), &ranges);
        assert!(live.buttons.is_empty());
        live.record(&abs(AbsoluteAxisCode::ABS_Z, 128), &ranges);
        let trigger = live.axes[&AbsoluteAxisCode::ABS_Z.0];
        assert!((trigger - 0.502).abs() < 0.01, "{trigger}");
        live.record(&abs(AbsoluteAxisCode::ABS_X, 32767), &ranges);
        assert!((live.axes[&AbsoluteAxisCode::ABS_X.0] - 1.0).abs() < 0.01);
        live.record(&hat(AbsoluteAxisCode::ABS_HAT0X, -1), &ranges);
        assert_eq!(live.axes[&AbsoluteAxisCode::ABS_HAT0X.0], -1.0);
        // Change reporting drives the push publisher: repeats are not
        // changes, new values are.
        assert!(!live.record(&hat(AbsoluteAxisCode::ABS_HAT0X, -1), &ranges));
        assert!(live.record(&hat(AbsoluteAxisCode::ABS_HAT0X, 1), &ranges));
        assert!(live.record(&key(KeyCode::BTN_SOUTH, 1), &ranges));
        assert!(!live.record(&key(KeyCode::BTN_SOUTH, 1), &ranges));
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
    fn live_clear_removes_learning_state() {
        let mut live = GamepadLive {
            learning: Some(niri_xmb::xhb_grid::LearningState {
                active: Some(crate::config::XhbSet::Ll),
                sides: [[None; 8]; 2],
            }),
            ..Default::default()
        };
        live.clear();
        assert_eq!(live.learning, None);
    }

    #[test]
    fn live_state_tracks_xbox_sticks_and_triggers_neutral_and_live() {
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
            live.record(&abs(axis, 0), &ranges);
            assert!(
                live.axes[&axis.0].abs() < 0.01,
                "neutral {:?} should read ~0, got {}",
                axis,
                live.axes[&axis.0]
            );
        }
        live.record(&abs(AbsoluteAxisCode::ABS_Z, 0), &ranges);
        live.record(&abs(AbsoluteAxisCode::ABS_RZ, 0), &ranges);
        assert_eq!(live.axes[&AbsoluteAxisCode::ABS_Z.0], 0.0);
        assert_eq!(live.axes[&AbsoluteAxisCode::ABS_RZ.0], 0.0);
        // Non-neutral deflection normalizes to the expected live range.
        live.record(&abs(AbsoluteAxisCode::ABS_X, 16384), &ranges);
        assert!((live.axes[&AbsoluteAxisCode::ABS_X.0] - 0.5).abs() < 0.02);
        live.record(&abs(AbsoluteAxisCode::ABS_Z, 255), &ranges);
        assert_eq!(live.axes[&AbsoluteAxisCode::ABS_Z.0], 1.0);
        live.record(&abs(AbsoluteAxisCode::ABS_RZ, 128), &ranges);
        assert!((live.axes[&AbsoluteAxisCode::ABS_RZ.0] - 0.502).abs() < 0.01);
        // Returning to neutral is a visible change, not a duplicate.
        assert!(live.record(&abs(AbsoluteAxisCode::ABS_X, 0), &ranges));
        assert!(live.axes[&AbsoluteAxisCode::ABS_X.0].abs() < 0.01);
    }
}
