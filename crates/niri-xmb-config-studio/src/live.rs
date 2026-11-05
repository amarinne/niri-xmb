//! Live gamepad state and telemetry surfaces for the studio.
//!
//! The stream thread seeds one `status` round-trip and then blocks on the
//! daemon's subscribe socket, so the UI wakes only when a frame arrives.

use crate::model::run_niri;
use crate::verbs::Verb;
use crate::{ACCENT, BORDER, FIELD_BG, TEXT, TEXT_DIM};
use eframe::egui;
use egui::{Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub(super) struct LiveState {
    pub(super) status: Value,
    pub(super) snapshot: Value,
    pub(super) error: String,
    pub(super) updated_at: Option<Instant>,
    /// When the newest pushed gamepad frame arrived (local clock).
    pub(super) gamepad_at: Option<Instant>,
    /// Smoothed pushed-gamepad frame rate, measured on arrival.
    pub(super) gamepad_hz: f32,
    pub(super) gamepad_frames: u64,
    /// Whether the subscribe socket is currently open. Idle desktops push
    /// no frames, so this — not frame age — is what proves the stream is
    /// alive. Set by the stream thread on connect/disconnect.
    pub(super) stream_alive: bool,
    /// How many times the stream thread has re-entered its connect loop.
    pub(super) reconnects: u64,
    /// Daemon `verb` frames not yet applied, oldest first.
    pub(super) verbs: VecDeque<Verb>,
    /// Highest `seq` queued on this connection; a repeat or older one drops.
    pub(super) last_verb_seq: Option<u64>,
}

/// Verb frames kept while the UI is busy; the oldest drops first.
pub(super) const VERB_QUEUE_LEN: usize = 32;

/// Why pad input cannot reach the studio, for the D9 banner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StudioInputState {
    Ok,
    DaemonDown,
    GamepadOff,
    NoReader,
}

impl LiveState {
    /// Queue one `{"type":"verb","verb":…,"seq":N,"window":…}` frame. The
    /// studio does not know its own Niri window id, so `window` is not
    /// matched: single-instance plus the focus check in the UI pick the
    /// studio that applies it.
    pub(super) fn push_verb_frame(&mut self, frame: &Value) {
        let Some(verb) = frame["verb"].as_str().and_then(Verb::parse) else {
            return;
        };
        let Some(seq) = frame["seq"].as_u64() else {
            return;
        };
        if self.last_verb_seq.is_some_and(|last| seq <= last) {
            return;
        }
        self.last_verb_seq = Some(seq);
        if self.verbs.len() == VERB_QUEUE_LEN {
            self.verbs.pop_front();
        }
        self.verbs.push_back(verb);
    }

    /// Drain the queued verbs in frame order.
    pub(super) fn take_verbs(&mut self) -> Vec<Verb> {
        self.verbs.drain(..).collect()
    }

    /// Whether a daemon answers the control socket. Unknown — before the
    /// first connect attempt — counts as running, so the first frames offer
    /// "Restart daemon" instead of flashing "Start daemon" at cold start.
    pub(super) fn daemon_running(&self) -> bool {
        self.stream_alive || (self.reconnects == 0 && self.error.is_empty())
    }

    /// Whether pad input can arrive, and the first reason it cannot. A dead
    /// stream makes status stale, so it only names the dead daemon after
    /// ~1.5 s of failed reconnects (3 × 500 ms).
    pub(super) fn studio_input_state(&self) -> StudioInputState {
        if !self.stream_alive {
            return if self.reconnects >= 3 {
                StudioInputState::DaemonDown
            } else {
                StudioInputState::Ok
            };
        }
        let gamepad = &self.status["gamepad"];
        if gamepad["enabled"] == false {
            return StudioInputState::GamepadOff;
        }
        let connected = gamepad["connected"].as_array().map_or(0, Vec::len);
        let readers = gamepad["readers"].as_array().map_or(0, Vec::len);
        if connected > 0 && readers == 0 {
            StudioInputState::NoReader
        } else {
            StudioInputState::Ok
        }
    }
}

/// One request/response round-trip on the control socket (no subprocess).
fn socket_request(socket: &Path, request: &str) -> Option<Value> {
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .ok()?;
    stream.write_all(request.as_bytes()).ok()?;
    stream.shutdown(std::net::Shutdown::Write).ok()?;
    let mut text = String::new();
    stream.read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

fn control_socket_path(status: Option<&Value>) -> PathBuf {
    if let Some(path) = status.and_then(|status| status["socket"].as_str()) {
        return PathBuf::from(path);
    }
    let runtime = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/run/user/1000"));
    runtime.join("niri-xmb.sock")
}

/// Live data arrives on the daemon's push stream, never on a timer.
///
/// One `status` request per (re)connect seeds the non-gamepad fields and
/// locates the socket; after that the thread blocks reading NDJSON frames
/// and wakes egui only when a frame actually arrives. Gamepad frames are
/// coalesced by the daemon to ~60 Hz, so stick motion is smooth while an
/// idle desktop costs no wakeups at all. The 250 ms read timeout exists
/// only so shutdown can be observed while the stream is idle.
pub(super) fn spawn_live(
    ctx: egui::Context,
    niri_xmb: PathBuf,
    live: Arc<Mutex<LiveState>>,
    stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("niri-xmb-studio-live".into())
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                // Seed once per connection: status (socket/mirror paths,
                // niri health) plus the mirrored snapshot file.
                let status = run_niri(&niri_xmb, &["status"])
                    .ok()
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok());
                let socket = control_socket_path(status.as_ref());
                let snapshot = status
                    .as_ref()
                    .and_then(|status| status["snapshot_mirror"].as_str())
                    .map(PathBuf::from)
                    .and_then(|path| fs::read_to_string(path).ok())
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .or_else(|| socket_request(&socket, "snapshot"));
                if let Ok(mut state) = live.lock() {
                    if let Some(status) = status {
                        state.status = status;
                        state.error.clear();
                        state.updated_at = Some(Instant::now());
                    }
                    if let Some(snapshot) = snapshot {
                        state.snapshot = snapshot;
                    }
                    if state.status.is_null() && state.snapshot.is_null() {
                        state.error = "daemon status unavailable".to_string();
                    }
                }
                ctx.request_repaint();

                if stream_live(&ctx, &socket, &live, &stop) {
                    return; // stop requested
                }
                // Stream ended (daemon restart or old daemon): record the
                // disconnect so the UI reports reconnecting instead of
                // stale telemetry, then reseed and reconnect.
                if let Ok(mut state) = live.lock() {
                    state.stream_alive = false;
                    state.reconnects += 1;
                }
                ctx.request_repaint();
                for _ in 0..5 {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        })
        .expect("spawn live studio stream")
}

/// Block on the subscribe stream until it ends or `stop` is set.
/// Returns true when the caller should exit instead of reconnecting.
fn stream_live(
    ctx: &egui::Context,
    socket: &Path,
    live: &Arc<Mutex<LiveState>>,
    stop: &Arc<AtomicBool>,
) -> bool {
    let Ok(stream) = UnixStream::connect(socket) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
    let Ok(mut writer) = stream.try_clone() else {
        return false;
    };
    if writer.write_all(b"subscribe 1\n").is_err() {
        return false;
    }
    // The socket is open and the subscribe request is sent: an idle desktop
    // pushes no frames, but the stream is alive from here until EOF/error.
    if let Ok(mut state) = live.lock() {
        state.stream_alive = true;
        state.error.clear();
        // A new connection, maybe to a restarted daemon, counts `seq` anew.
        state.last_verb_seq = None;
    }
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let mut last_gamepad: Option<Instant> = None;
    loop {
        if stop.load(Ordering::Relaxed) {
            return true;
        }
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => return false,
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(_) => return false,
        }
        let Ok(frame) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let now = Instant::now();
        if let Ok(mut state) = live.lock() {
            match frame["type"].as_str() {
                Some("hello") => {
                    state.stream_alive = true;
                    state.error.clear();
                    state.updated_at = Some(now);
                }
                Some("snapshot") => {
                    state.snapshot = frame["snapshot"].clone();
                    state.error.clear();
                    state.updated_at = Some(now);
                }
                Some("gamepad") => {
                    if !state.status.is_object() {
                        state.status = json!({});
                    }
                    state.status["gamepad"] = frame["gamepad"].clone();
                    if let Some(previous) = last_gamepad {
                        let dt = now.duration_since(previous).as_secs_f32();
                        if dt > 0.0 {
                            let hz = (1.0 / dt).min(240.0);
                            state.gamepad_hz = if state.gamepad_hz <= 0.0 {
                                hz
                            } else {
                                state.gamepad_hz * 0.75 + hz * 0.25
                            };
                        }
                    }
                    last_gamepad = Some(now);
                    state.gamepad_at = Some(now);
                    state.gamepad_frames += 1;
                    state.error.clear();
                    state.updated_at = Some(now);
                }
                Some("verb") => state.push_verb_frame(&frame),
                Some("error") => {
                    state.error = frame["message"]
                        .as_str()
                        .unwrap_or("daemon stream error")
                        .to_string();
                }
                _ => {}
            }
        }
        ctx.request_repaint();
    }
}

/// Controller button and axis state aggregated from `niri-xmb status`.
#[derive(Default, Clone)]
pub(super) struct GamepadLiveView {
    pub(super) buttons: BTreeSet<String>,
    pub(super) axes: BTreeMap<String, f32>,
    pub(super) connected: usize,
    pub(super) device_name: String,
    pub(super) device_path: String,
    pub(super) preset: String,
    pub(super) vendor: u16,
    pub(super) product: u16,
}

impl GamepadLiveView {
    pub(super) fn from_status(status: &Value) -> Self {
        let connected = status["gamepad"]["connected"]
            .as_array()
            .map_or(0, Vec::len);
        let first = status["gamepad"]["connected"]
            .as_array()
            .and_then(|devices| devices.first())
            .cloned()
            .unwrap_or(Value::Null);
        let mut view = Self {
            connected,
            device_name: first["name"].as_str().unwrap_or("").to_string(),
            device_path: first["path"].as_str().unwrap_or("").to_string(),
            preset: first["preset"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| {
                    status["gamepad"]["preset"]
                        .as_str()
                        .unwrap_or("-")
                        .to_string()
                }),
            vendor: first["vendor"].as_u64().unwrap_or(0) as u16,
            product: first["product"].as_u64().unwrap_or(0) as u16,
            ..Self::default()
        };
        for device in status["gamepad"]["live"].as_array().into_iter().flatten() {
            for button in device["buttons"].as_array().into_iter().flatten() {
                if let Some(button) = button.as_str() {
                    view.buttons.insert(button.to_string());
                }
            }
            for (axis, value) in device["axes"].as_object().into_iter().flatten() {
                let value = value.as_f64().unwrap_or(0.0) as f32;
                let entry = view.axes.entry(axis.clone()).or_insert(0.0);
                if value.abs() > entry.abs() {
                    *entry = value;
                }
            }
        }
        view
    }

    pub(super) fn button(&self, code: &str) -> bool {
        self.buttons.contains(code)
    }

    fn dn_axis(&self, axis: &str) -> f32 {
        self.axes.get(axis).copied().unwrap_or(0.0)
    }

    pub(super) fn stick(&self, left: bool) -> (f32, f32) {
        if left {
            (self.dn_axis("ABS_X"), self.dn_axis("ABS_Y"))
        } else {
            (self.dn_axis("ABS_RX"), self.dn_axis("ABS_RY"))
        }
    }

    fn hat(&self, axis: &str, positive: bool) -> bool {
        let value = self.dn_axis(axis);
        if positive { value > 0.5 } else { value < -0.5 }
    }

    pub(super) fn trigger(&self, axis: &str, button: &str) -> f32 {
        self.dn_axis(axis)
            .max(if self.button(button) { 1.0 } else { 0.0 })
    }

    pub(super) fn dpad(&self, direction: &str) -> bool {
        let code = match direction {
            "up" => "BTN_DPAD_UP",
            "down" => "BTN_DPAD_DOWN",
            "left" => "BTN_DPAD_LEFT",
            "right" => "BTN_DPAD_RIGHT",
            _ => return false,
        };
        self.button(code)
            || match direction {
                "up" => self.hat("ABS_HAT0Y", false),
                "down" => self.hat("ABS_HAT0Y", true),
                "left" => self.hat("ABS_HAT0X", false),
                "right" => self.hat("ABS_HAT0X", true),
                _ => false,
            }
    }
}

/// Axes shown in the telemetry panel in stable order.
///
/// Xbox/evdev controllers expose sticks on `ABS_X/Y` + `ABS_RX/RY`, analog
/// triggers on `ABS_Z/RZ`, and the D-pad hat on `ABS_HAT0X/Y`. Missing entries
/// read as neutral `0.0` so an idle-but-connected controller still shows its
/// full control set instead of hiding; any extra axes from other hardware
/// append after, sorted.
const EXPECTED_AXES: &[&str] = &[
    "ABS_X",
    "ABS_Y",
    "ABS_RX",
    "ABS_RY",
    "ABS_Z",
    "ABS_RZ",
    "ABS_HAT0X",
    "ABS_HAT0Y",
];

fn telemetry_display_axes(view: &GamepadLiveView) -> Vec<(String, f32)> {
    let mut rows = Vec::with_capacity(EXPECTED_AXES.len() + view.axes.len());
    for axis in EXPECTED_AXES {
        rows.push((
            axis.to_string(),
            view.axes.get(*axis).copied().unwrap_or(0.0),
        ));
    }
    let mut extra: Vec<(String, f32)> = view
        .axes
        .iter()
        .filter(|(axis, _)| !EXPECTED_AXES.contains(&axis.as_str()))
        .map(|(axis, value)| (axis.clone(), *value))
        .collect();
    extra.sort_by(|a, b| a.0.cmp(&b.0));
    rows.extend(extra);
    rows
}

pub(super) fn axes_list(ui: &mut Ui, view: &GamepadLiveView) {
    for (axis, value) in telemetry_display_axes(view) {
        let trigger = matches!(axis.as_str(), "ABS_Z" | "ABS_RZ");
        ui.horizontal(|ui| {
            ui.label(RichText::new(axis).monospace().size(9.0).color(TEXT_DIM));
            let width = (ui.available_width() - 64.0).clamp(70.0, 190.0);
            let (bar, _) = ui.allocate_exact_size(Vec2::new(width, 6.0), Sense::hover());
            ui.painter().rect_filled(bar, 3.0, FIELD_BG);
            if trigger {
                ui.painter().rect_filled(
                    Rect::from_min_size(
                        bar.min,
                        Vec2::new(bar.width() * value.clamp(0.0, 1.0), bar.height()),
                    ),
                    3.0,
                    if value > 0.05 { ACCENT } else { BORDER },
                );
            } else {
                let center_x = bar.center().x;
                let dot_x = center_x + value.clamp(-1.0, 1.0) * bar.width() / 2.0;
                ui.painter().line_segment(
                    [
                        Pos2::new(center_x, bar.min.y),
                        Pos2::new(center_x, bar.max.y),
                    ],
                    Stroke::new(1.0_f32, BORDER),
                );
                ui.painter().rect_filled(
                    Rect::from_min_max(
                        Pos2::new(center_x.min(dot_x), bar.min.y),
                        Pos2::new(center_x.max(dot_x), bar.max.y),
                    ),
                    3.0,
                    if value.abs() > 0.05 { ACCENT } else { BORDER },
                );
            }
            ui.label(
                RichText::new(format!("{value:+.3}"))
                    .monospace()
                    .size(9.0)
                    .color(TEXT_DIM),
            );
        });
    }
    for (label, axis, button) in [("LT", "ABS_Z", "BTN_TL2"), ("RT", "ABS_RZ", "BTN_TR2")] {
        let value = view.trigger(axis, button);
        // The percent is part of the read-only value, not a field label.
        let text = format!("{:>3.0}%", value * 100.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).monospace().size(9.0).color(TEXT_DIM));
            ui.label(
                RichText::new(text)
                    .monospace()
                    .size(9.0)
                    .color(if value > 0.05 { TEXT } else { TEXT_DIM }),
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::Template;

    #[test]
    fn live_gamepad_view_aggregates_devices_and_dpad_hats() {
        let status = json!({
            "gamepad": {
                "live": [
                    {
                        "path": "/dev/input/event1",
                        "buttons": ["BTN_SOUTH"],
                        "axes": {"ABS_Z": 0.4, "ABS_HAT0X": -1.0}
                    },
                    {
                        "path": "/dev/input/event2",
                        "buttons": ["BTN_THUMBL"],
                        "axes": {"ABS_Z": 0.8, "ABS_HAT0Y": 1.0}
                    }
                ]
            }
        });
        let view = GamepadLiveView::from_status(&status);
        assert!(view.button("BTN_SOUTH"));
        assert!(view.button("BTN_THUMBL"));
        assert_eq!(view.trigger("ABS_Z", "BTN_TL2"), 0.8);
        assert!(view.dpad("left"));
        assert!(view.dpad("down"));
        assert!(!view.dpad("up"));
        assert!(!view.dpad("right"));
    }

    #[test]
    fn live_gamepad_view_is_empty_without_the_live_field() {
        let view = GamepadLiveView::from_status(&json!({"gamepad": {"devices": 0}}));
        assert!(view.buttons.is_empty());
        assert!(view.axes.is_empty());
    }

    #[test]
    fn live_gamepad_view_exposes_both_stick_coordinates_and_device_state() {
        let status = json!({
            "gamepad": {
                "connected": [{"name": "Test Pad", "path": "/dev/input/event9", "preset": "ds4", "vendor": 0x054c, "product": 0x05c4}],
                "live": [{"axes": {
                    "ABS_X": 0.25, "ABS_Y": -0.5,
                    "ABS_RX": -0.75, "ABS_RY": 0.4
                }}]
            }
        });
        let view = GamepadLiveView::from_status(&status);
        assert_eq!(view.connected, 1);
        assert_eq!(view.device_name, "Test Pad");
        assert_eq!(view.device_path, "/dev/input/event9");
        assert_eq!(view.preset, "ds4");
        assert_eq!((view.vendor, view.product), (0x054c, 0x05c4));
        assert_eq!(view.stick(true), (0.25, -0.5));
        assert_eq!(view.stick(false), (-0.75, 0.4));
    }

    #[test]
    fn telemetry_display_axes_shows_neutral_xbox_controls_when_idle() {
        // Idle-but-connected Xbox/evdev controller: no live axes yet, but the
        // panel must still show neutral sticks, triggers, and hat.
        let status = json!({
            "gamepad": {
                "connected": [{
                    "name": "Xbox Wireless Controller",
                    "path": "/dev/input/by-id/usb-Microsoft_Xbox-event-joystick",
                    "preset": "xbox",
                    "vendor": 0x045e,
                    "product": 0x02fd
                }],
                "live": [{
                    "path": "/dev/input/by-id/usb-Microsoft_Xbox-event-joystick",
                    "buttons": [],
                    "axes": {}
                }]
            }
        });
        let view = GamepadLiveView::from_status(&status);
        assert_eq!(view.connected, 1);
        assert_eq!(view.stick(true), (0.0, 0.0));
        assert_eq!(view.stick(false), (0.0, 0.0));
        assert_eq!(view.trigger("ABS_Z", "BTN_TL2"), 0.0);
        assert_eq!(view.trigger("ABS_RZ", "BTN_TR2"), 0.0);
        let rows = telemetry_display_axes(&view);
        for axis in [
            "ABS_X",
            "ABS_Y",
            "ABS_RX",
            "ABS_RY",
            "ABS_Z",
            "ABS_RZ",
            "ABS_HAT0X",
            "ABS_HAT0Y",
        ] {
            let value = rows
                .iter()
                .find(|(name, _)| name == axis)
                .map(|(_, value)| *value)
                .expect("expected axis row stays visible at neutral");
            assert_eq!(value, 0.0, "{axis} neutral must read 0.0");
        }
    }

    #[test]
    fn telemetry_display_axes_shows_live_xbox_sticks_triggers_and_buttons() {
        // Non-neutral Xbox/evdev frame: both sticks, both triggers, one button.
        let status = json!({
            "gamepad": {
                "connected": [{
                    "name": "Xbox Wireless Controller",
                    "path": "/dev/input/by-id/usb-Microsoft_Xbox-event-joystick",
                    "preset": "xbox",
                    "vendor": 0x045e,
                    "product": 0x02fd
                }],
                "live": [{
                    "path": "/dev/input/by-id/usb-Microsoft_Xbox-event-joystick",
                    "buttons": ["BTN_SOUTH"],
                    "axes": {
                        "ABS_X": 0.5, "ABS_Y": -0.25,
                        "ABS_RX": -0.75, "ABS_RY": 0.4,
                        "ABS_Z": 0.8, "ABS_RZ": 0.0,
                        "ABS_HAT0X": 1.0, "ABS_HAT0Y": 0.0
                    }
                }]
            }
        });
        let view = GamepadLiveView::from_status(&status);
        assert!(view.button("BTN_SOUTH"));
        assert_eq!(view.stick(true), (0.5, -0.25));
        assert_eq!(view.stick(false), (-0.75, 0.4));
        assert_eq!(view.trigger("ABS_Z", "BTN_TL2"), 0.8);
        assert_eq!(view.trigger("ABS_RZ", "BTN_TR2"), 0.0);
        assert!(view.dpad("right"));
        let rows: std::collections::HashMap<_, _> =
            telemetry_display_axes(&view).into_iter().collect();
        assert_eq!(rows["ABS_X"], 0.5);
        assert_eq!(rows["ABS_Y"], -0.25);
        assert_eq!(rows["ABS_RX"], -0.75);
        assert_eq!(rows["ABS_RY"], 0.4);
        assert_eq!(rows["ABS_Z"], 0.8);
        assert_eq!(rows["ABS_RZ"], 0.0);
    }

    #[test]
    fn dpad_live_view_highlights_individual_directions() {
        let mut live = GamepadLiveView::default();
        let up_hs = Template::Xbox
            .hotspots()
            .iter()
            .find(|h| h.control == "D-pad up")
            .unwrap();
        let down_hs = Template::Xbox
            .hotspots()
            .iter()
            .find(|h| h.control == "D-pad down")
            .unwrap();

        assert!(!up_hs.is_pressed(&live));
        assert!(!down_hs.is_pressed(&live));

        // Button press
        live.buttons.insert("BTN_DPAD_UP".to_string());
        assert!(up_hs.is_pressed(&live));
        assert!(!down_hs.is_pressed(&live));

        // Hat axis press
        live.buttons.clear();
        live.axes.insert("ABS_HAT0Y".to_string(), 1.0); // down
        assert!(!up_hs.is_pressed(&live));
        assert!(down_hs.is_pressed(&live));
    }

    #[test]
    fn daemon_running_trusts_the_open_stream() {
        let mut state = LiveState::default();
        // Cold start, before the first connect attempt: unknown counts as
        // running so the action bar offers "Restart daemon", not "Start".
        assert!(state.daemon_running());
        state.stream_alive = true;
        assert!(state.daemon_running());
        // A dead stream after attempts means no daemon answers the socket.
        state.stream_alive = false;
        state.reconnects = 1;
        assert!(!state.daemon_running());
        // A stream error without a live socket means the same.
        let errored = LiveState {
            error: "daemon status unavailable".to_string(),
            ..Default::default()
        };
        assert!(!errored.daemon_running());
    }

    #[test]
    fn input_state_names_why_pad_input_cannot_arrive() {
        // Cold start, before the first frame: no banner flash.
        assert_eq!(
            LiveState::default().studio_input_state(),
            StudioInputState::Ok
        );
        // Live daemon, healthy reader: nothing to report.
        let healthy = LiveState {
            stream_alive: true,
            status: serde_json::json!({"gamepad": {
                "enabled": true,
                "connected": [{"path": "a"}],
                "readers": [{"path": "a"}],
            }}),
            ..Default::default()
        };
        assert_eq!(healthy.studio_input_state(), StudioInputState::Ok);
        // Gamepad switched off in the daemon: on, even with a stale pad list.
        let off = LiveState {
            stream_alive: true,
            status: serde_json::json!({"gamepad": {
                "enabled": false,
                "connected": [{"path": "a"}],
                "readers": [],
            }}),
            ..Default::default()
        };
        assert_eq!(off.studio_input_state(), StudioInputState::GamepadOff);
        // Pad connected, daemon reports no reader for it.
        let orphan = LiveState {
            stream_alive: true,
            status: serde_json::json!({"gamepad": {
                "enabled": true,
                "connected": [{"path": "a"}],
                "readers": [],
            }}),
            ..Default::default()
        };
        assert_eq!(orphan.studio_input_state(), StudioInputState::NoReader);
        // No pad at all: nothing missing, no banner.
        let idle = LiveState {
            stream_alive: true,
            status: serde_json::json!({"gamepad": {
                "enabled": true,
                "connected": [],
                "readers": [],
            }}),
            ..Default::default()
        };
        assert_eq!(idle.studio_input_state(), StudioInputState::Ok);
        // Dead stream: status is stale and ignored until ~1.5 s of
        // failed reconnects names the dead daemon.
        let stale = serde_json::json!({"gamepad": {
            "enabled": true,
            "connected": [{"path": "a"}],
            "readers": [],
        }});
        let dying = LiveState {
            reconnects: 2,
            status: stale.clone(),
            ..Default::default()
        };
        assert_eq!(dying.studio_input_state(), StudioInputState::Ok);
        let dead = LiveState {
            reconnects: 3,
            status: stale,
            ..Default::default()
        };
        assert_eq!(dead.studio_input_state(), StudioInputState::DaemonDown);
    }

    #[test]
    fn verb_frames_queue_in_order_and_drop_repeats() {
        let mut state = LiveState::default();
        for (verb, seq) in [
            ("down", 1),
            ("confirm", 2),
            ("confirm", 2),
            ("up", 1),
            ("close", 4),
        ] {
            state.push_verb_frame(&json!({"type": "verb", "verb": verb, "seq": seq, "window": 7}));
        }
        // Malformed frames never queue.
        state.push_verb_frame(&json!({"type": "verb", "verb": "jump", "seq": 9}));
        state.push_verb_frame(&json!({"type": "verb", "verb": "up"}));
        assert_eq!(
            state.take_verbs(),
            vec![Verb::Down, Verb::Confirm, Verb::Close]
        );
        assert!(state.take_verbs().is_empty());
    }

    #[test]
    fn verb_queue_is_bounded_and_drops_the_oldest() {
        let mut state = LiveState::default();
        for seq in 0..(VERB_QUEUE_LEN as u64 + 3) {
            let verb = if seq < 3 { "up" } else { "down" };
            state.push_verb_frame(&json!({"type": "verb", "verb": verb, "seq": seq}));
        }
        let verbs = state.take_verbs();
        assert_eq!(verbs.len(), VERB_QUEUE_LEN);
        assert!(verbs.iter().all(|verb| *verb == Verb::Down));
    }
}
