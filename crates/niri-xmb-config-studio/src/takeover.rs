//! D9 fallback takeover: drive the focus engine from a pad the studio
//! opens itself while the daemon is unreachable.
//!
//! The daemon owns pads while it runs. When the live connection stays down
//! past the reconnect window, the controller below opens the first pad the
//! shared discovery scan accepts, grabs it while the studio window is
//! focused, and translates its buttons into [`TakeoverRole`] verbs for the
//! focus engine. No keys are emitted, no uinput device is created, and
//! sticks, triggers, modsets, and combos stay daemon-only. Buttons use the
//! saved popup verb map, including the confirm-button setting. Other buttons
//! are inert. The pad is released as soon as the daemon
//! returns.

use evdev::{Device, EventType, InputEvent, KeyCode};
use niri_xmb::config::{Config, GamepadPreset, PopupVerb, popup_button_map};
use niri_xmb::gamepad_hat::{HatMachine, NAVI, dpad_code, dpad_index, hat_axis};
use niri_xmb::pad_probe::{discover_snapshot, normalize_event_for_preset, resolve_identity};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// Engine verbs a fallback pad can drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum TakeoverRole {
    Up,
    Down,
    Left,
    Right,
    Next,
    Prev,
    Confirm,
    Back,
}

impl TakeoverRole {
    /// Held directions repeat like a held arrow key; every other role fires
    /// once per press.
    fn repeats(self) -> bool {
        matches!(
            self,
            TakeoverRole::Up | TakeoverRole::Down | TakeoverRole::Left | TakeoverRole::Right
        )
    }
}

impl From<PopupVerb> for TakeoverRole {
    fn from(verb: PopupVerb) -> Self {
        match verb {
            PopupVerb::Up => Self::Up,
            PopupVerb::Down => Self::Down,
            PopupVerb::Left => Self::Left,
            PopupVerb::Right => Self::Right,
            PopupVerb::Confirm => Self::Confirm,
            PopupVerb::Next => Self::Next,
            PopupVerb::Previous => Self::Prev,
            PopupVerb::Close => Self::Back,
        }
    }
}

/// Resolve the saved popup inputs through the daemon's types and validator.
/// Missing or invalid popup settings use the same defaults as keyboard verbs.
fn saved_button_map(saved: &Value) -> HashMap<u16, PopupVerb> {
    let mut config = Config::default();
    if let Ok(popup) = serde_json::from_value(saved["gamepad"]["popup"].clone()) {
        config.gamepad.popup = popup;
        config.gamepad.popup_confirm_button =
            serde_json::from_value(saved["gamepad"]["popup_confirm_button"].clone())
                .unwrap_or_default();
        if config
            .validate_all()
            .iter()
            .any(|error| error.starts_with("gamepad.popup"))
        {
            config = Config::default();
        }
    }
    popup_button_map(&config.gamepad.popup, config.gamepad.popup_confirm_button)
        .expect("validated popup buttons")
}

/// Pad the fallback opened, mirroring the daemon's discovery choice.
#[derive(Debug, Clone)]
pub(crate) struct PadCandidate {
    pub display: String,
    pub name: String,
    pub preset: GamepadPreset,
}

/// First openable pad from the shared scan: configured paths win, otherwise
/// the automatic capability scan. Identity resolution is the daemon's own, so
/// the North/West swap applies to the same pads on both sides.
fn open_takeover_pad(
    configured: &[String],
    requested: GamepadPreset,
) -> Result<(Device, PadCandidate), String> {
    let snapshot = discover_snapshot(configured);
    if snapshot.candidates.is_empty() {
        return Err("no gamepad found for fallback input".to_string());
    }
    let mut last_error = String::new();
    for candidate in &snapshot.candidates {
        match Device::open(&candidate.node.path) {
            Ok(device) => {
                let input_id = device.input_id();
                let name = device.name().unwrap_or("gamepad").to_string();
                let has_face_buttons = device.supported_keys().is_some_and(|keys| {
                    keys.contains(KeyCode::BTN_SOUTH) && keys.contains(KeyCode::BTN_EAST)
                });
                let path_text = candidate.node.path.display().to_string();
                let (preset, _) = resolve_identity(
                    requested,
                    &path_text,
                    &name,
                    input_id.vendor(),
                    has_face_buttons,
                );
                return Ok((
                    device,
                    PadCandidate {
                        display: candidate.display_path.display().to_string(),
                        name,
                        preset,
                    },
                ));
            }
            Err(error) => {
                last_error = format!(
                    "could not open {}: {error}",
                    candidate.display_path.display()
                );
            }
        }
    }
    Err(last_error)
}

pub(crate) enum WorkerCmd {
    Grab(bool),
    Stop,
}

enum WorkerEvent {
    Button { code: u16, repeat: bool },
    Ended { error: Option<String> },
}

/// A held direction starts repeating after the initial delay, then fires at
/// the repeat rate. Pure so headless tests can pin the timing math.
fn repeat_due(pressed_at: Instant, last_fire: Instant, now: Instant) -> bool {
    const DELAY: Duration = Duration::from_millis(400);
    const RATE: Duration = Duration::from_millis(120);
    now.duration_since(pressed_at) >= DELAY && now.duration_since(last_fire) >= RATE
}

/// Translate one evdev event into `(button_code, pressed)` edges.
/// Routes both `BTN_DPAD_*` keys and `ABS_HAT0X`/`ABS_HAT0Y` through the
/// shared [`HatMachine`] so hat-only controllers navigate Studio and
/// dual-reporting hat+key pads do not double-fire.
fn translate_takeover_event(
    event: &InputEvent,
    preset: GamepadPreset,
    hat: &mut HatMachine,
) -> Vec<(u16, bool)> {
    let event = normalize_event_for_preset(event, preset);
    let mut out = Vec::new();
    match event.event_type() {
        EventType::KEY => {
            let code = event.code();
            if dpad_index(code).is_some() {
                let delta = hat.key(code, event.value(), true);
                if let Some(index) = delta.release {
                    out.push((dpad_code(index), false));
                }
                if let Some(index) = delta.press {
                    out.push((dpad_code(index), true));
                }
            } else {
                match event.value() {
                    1 => out.push((code, true)),
                    0 => out.push((code, false)),
                    _ => {}
                }
            }
        }
        EventType::ABSOLUTE => {
            if let Some(axis) = hat_axis(event.code()) {
                let delta = hat.axis(axis, event.value(), true);
                if let Some(index) = delta.release {
                    out.push((dpad_code(index), false));
                }
                if let Some(index) = delta.press {
                    out.push((dpad_code(index), true));
                }
            }
        }
        _ => {}
    }
    out
}

fn worker_loop(
    mut device: Device,
    preset: GamepadPreset,
    cmd: Receiver<WorkerCmd>,
    events: Sender<WorkerEvent>,
    grabbed: bool,
) {
    if grabbed {
        let _ = device.grab();
    }
    let mut held: HashMap<u16, (Instant, Instant)> = HashMap::new();
    let mut hat = HatMachine::new(NAVI);
    let mut want_grab = grabbed;
    let mut stopped = false;
    while !stopped {
        for cmd in cmd.try_iter() {
            match cmd {
                WorkerCmd::Grab(grab) => {
                    want_grab = grab;
                    if grab {
                        let _ = device.grab();
                    } else {
                        held.clear();
                        hat.reset();
                        let _ = device.ungrab();
                    }
                }
                WorkerCmd::Stop => stopped = true,
            }
        }
        if stopped {
            break;
        }
        let timeout = Timespec {
            tv_sec: 0,
            tv_nsec: 50_000_000,
        };
        let mut fds = [PollFd::new(&device, PollFlags::IN)];
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) => {}
            Ok(_) => {
                let ready = fds[0].revents();
                if ready.intersects(PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL) {
                    let _ = events.send(WorkerEvent::Ended {
                        error: Some("gamepad disconnected".to_string()),
                    });
                    return;
                }
                if ready.contains(PollFlags::IN) {
                    match device.fetch_events() {
                        Ok(batch) => {
                            let now = Instant::now();
                            for event in batch {
                                for (code, pressed) in
                                    translate_takeover_event(&event, preset, &mut hat)
                                {
                                    if pressed {
                                        held.insert(code, (now, now));
                                        let _ = events.send(WorkerEvent::Button {
                                            code,
                                            repeat: false,
                                        });
                                    } else {
                                        held.remove(&code);
                                    }
                                }
                            }
                        }
                        Err(error)
                            if matches!(
                                error.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                            ) => {}
                        Err(error) => {
                            let _ = events.send(WorkerEvent::Ended {
                                error: Some(format!("gamepad read failed: {error}")),
                            });
                            return;
                        }
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => {
                let _ = events.send(WorkerEvent::Ended {
                    error: Some(format!("gamepad poll failed: {error}")),
                });
                return;
            }
        }
        let now = Instant::now();
        for (code, (pressed_at, last_fire)) in held.iter_mut() {
            if repeat_due(*pressed_at, *last_fire, now) {
                *last_fire = now;
                let _ = events.send(WorkerEvent::Button {
                    code: *code,
                    repeat: true,
                });
            }
        }
    }
    if want_grab {
        let _ = device.ungrab();
    }
}

pub(crate) struct ActiveTakeover {
    candidate: PadCandidate,
    cmd: Sender<WorkerCmd>,
    events: Receiver<WorkerEvent>,
}

impl ActiveTakeover {
    #[cfg(test)]
    fn for_test(candidate: PadCandidate) -> (Self, Receiver<WorkerCmd>) {
        let (cmd_tx, cmd_rx) = channel();
        let (_event_tx, event_rx) = channel();
        (
            Self {
                candidate,
                cmd: cmd_tx,
                events: event_rx,
            },
            cmd_rx,
        )
    }
}

impl Drop for ActiveTakeover {
    fn drop(&mut self) {
        let _ = self.cmd.send(WorkerCmd::Stop);
    }
}

/// Owns the fallback pad lifecycle. `tick` runs once per frame; it returns
/// the roles the frame must apply to the focus engine.
pub(crate) struct TakeoverController {
    active: Option<ActiveTakeover>,
    last_error: Option<String>,
    next_retry: Option<Instant>,
    focused: bool,
    enabled: bool,
    attempts: u32,
    buttons: HashMap<u16, PopupVerb>,
}

impl Default for TakeoverController {
    fn default() -> Self {
        Self {
            active: None,
            last_error: None,
            next_retry: None,
            focused: true,
            enabled: true,
            attempts: 0,
            buttons: saved_button_map(&Value::Null),
        }
    }
}

impl TakeoverController {
    /// Update input only when the file loads or a save succeeds, as keyboard verbs do.
    pub(crate) fn set_saved_config(&mut self, saved: &Value) {
        self.buttons = saved_button_map(saved);
        let gamepad_enabled = saved["gamepad"]["enabled"].as_bool().unwrap_or(true);
        let studio_navigation = saved["gamepad"]["studio_navigation"]
            .as_bool()
            .unwrap_or(true);
        self.enabled = gamepad_enabled && studio_navigation;
        if !self.enabled {
            self.active = None;
            self.last_error = None;
            self.next_retry = None;
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub(crate) fn active_name(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.candidate.name.as_str())
    }

    pub(crate) fn active_display(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.candidate.display.as_str())
    }

    pub(crate) fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn attempts(&self) -> u32 {
        self.attempts
    }

    #[cfg(test)]
    pub(crate) fn inject_active(&mut self, candidate: PadCandidate) -> Receiver<WorkerCmd> {
        let (active, cmds) = ActiveTakeover::for_test(candidate);
        self.active = Some(active);
        cmds
    }

    /// `daemon_live` must already include the D9 reconnect grace: true means
    /// the daemon answered recently enough that the studio must not touch a
    /// pad. `preset` is the configured gamepad preset for identity mapping.
    pub(crate) fn tick(
        &mut self,
        focused: bool,
        daemon_live: bool,
        configured: &[String],
        preset: GamepadPreset,
    ) -> Vec<TakeoverRole> {
        if daemon_live || !self.enabled {
            self.active = None;
            self.last_error = None;
            self.next_retry = None;
            self.focused = focused;
            return Vec::new();
        }
        if let Some(active) = self.active.as_mut() {
            if focused != self.focused {
                self.focused = focused;
                let _ = active.cmd.send(WorkerCmd::Grab(focused));
            }
            let mut roles = Vec::new();
            for event in active.events.try_iter() {
                match event {
                    WorkerEvent::Button { code, repeat } => {
                        if focused && let Some(verb) = self.buttons.get(&code) {
                            let role = TakeoverRole::from(*verb);
                            if !repeat || role.repeats() {
                                roles.push(role);
                            }
                        }
                    }
                    WorkerEvent::Ended { error } => {
                        self.active = None;
                        self.last_error =
                            Some(error.unwrap_or_else(|| "gamepad disconnected".to_string()));
                        self.next_retry = Some(Instant::now() + Duration::from_secs(5));
                        break;
                    }
                }
            }
            return roles;
        }
        self.focused = focused;
        if !focused {
            return Vec::new();
        }
        if let Some(retry) = self.next_retry
            && Instant::now() < retry
        {
            return Vec::new();
        }
        self.attempts += 1;
        match open_takeover_pad(configured, preset) {
            Ok((device, candidate)) => {
                let (cmd_tx, cmd_rx) = channel();
                let (event_tx, event_rx) = channel();
                let preset = candidate.preset;
                let name = format!("takeover-{}", candidate.name);
                if std::thread::Builder::new()
                    .name(name)
                    .spawn(move || worker_loop(device, preset, cmd_rx, event_tx, true))
                    .is_err()
                {
                    self.last_error = Some("could not start fallback input thread".to_string());
                    self.next_retry = Some(Instant::now() + Duration::from_secs(5));
                    return Vec::new();
                }
                self.active = Some(ActiveTakeover {
                    candidate,
                    cmd: cmd_tx,
                    events: event_rx,
                });
                self.last_error = None;
                self.next_retry = None;
            }
            Err(error) => {
                self.last_error = Some(error);
                self.next_retry = Some(Instant::now() + Duration::from_secs(5));
            }
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tick_headless(controller: &mut TakeoverController) -> Vec<TakeoverRole> {
        controller.tick(
            true,
            false,
            &["/dev/input/event-takeover-nonexistent".to_string()],
            GamepadPreset::Auto,
        )
    }

    #[test]
    fn fallback_defaults_match_all_daemon_popup_buttons() {
        let map = saved_button_map(&Value::Null);
        let config = Config::default();
        assert_eq!(
            map,
            popup_button_map(&config.gamepad.popup, config.gamepad.popup_confirm_button).unwrap()
        );
        for verb in PopupVerb::ALL {
            assert!(map.values().any(|bound| *bound == verb), "{}", verb.name());
        }
        assert_eq!(map.get(&KeyCode::BTN_NORTH.0), Some(&PopupVerb::Confirm));
        for code in [
            KeyCode::BTN_START,
            KeyCode::BTN_WEST,
            KeyCode::BTN_THUMBL,
            KeyCode::KEY_ENTER,
        ] {
            assert!(!map.contains_key(&code.0), "{code:?}");
        }
    }

    #[test]
    fn saved_popup_remaps_numeric_buttons_and_auto_confirm() {
        let mut config = Config::default();
        config.gamepad.popup_confirm_button = niri_xmb::config::PopupConfirmButton::Circle;
        config.gamepad.popup.get_mut("up").unwrap().buttons = vec![KeyCode::BTN_WEST.0.to_string()];
        let saved = serde_json::to_value(config).unwrap();
        let map = saved_button_map(&saved);
        assert_eq!(map.get(&KeyCode::BTN_EAST.0), Some(&PopupVerb::Confirm));
        assert_eq!(map.get(&KeyCode::BTN_SOUTH.0), Some(&PopupVerb::Close));
        assert_eq!(map.get(&KeyCode::BTN_WEST.0), Some(&PopupVerb::Up));
        assert!(!map.contains_key(&KeyCode::BTN_DPAD_UP.0));
    }

    #[test]
    fn fallback_uses_saved_inputs_until_a_save_replaces_them() {
        let saved = serde_json::to_value(Config::default()).unwrap();
        let mut draft = saved.clone();
        draft["gamepad"]["popup_confirm_button"] = serde_json::json!("circle");
        let mut controller = TakeoverController::default();
        controller.set_saved_config(&saved);
        assert_eq!(
            controller.buttons.get(&KeyCode::BTN_SOUTH.0),
            Some(&PopupVerb::Confirm)
        );
        // Unsaved model edits never enter the fallback. A successful save does.
        controller.set_saved_config(&saved);
        assert_eq!(
            controller.buttons.get(&KeyCode::BTN_SOUTH.0),
            Some(&PopupVerb::Confirm)
        );
        controller.set_saved_config(&draft);
        assert_eq!(
            controller.buttons.get(&KeyCode::BTN_SOUTH.0),
            Some(&PopupVerb::Close)
        );
    }

    #[test]
    fn invalid_saved_inputs_use_defaults() {
        let mut saved = serde_json::to_value(Config::default()).unwrap();
        saved["gamepad"]["popup"]["up"]["buttons"] = serde_json::json!(["not-a-button"]);
        assert_eq!(saved_button_map(&saved), saved_button_map(&Value::Null));
    }

    #[test]
    fn fallback_dispatch_uses_saved_buttons_and_only_repeats_directions() {
        let mut controller = TakeoverController::default();
        let mut saved = serde_json::to_value(Config::default()).unwrap();
        saved["gamepad"]["popup"]["up"]["buttons"] = serde_json::json!(["BTN_WEST"]);
        saved["gamepad"]["popup_confirm_button"] = serde_json::json!("circle");
        controller.set_saved_config(&saved);
        let (cmd, _) = channel();
        let (events, event_rx) = channel();
        controller.active = Some(ActiveTakeover {
            candidate: PadCandidate {
                display: "pad".into(),
                name: "Test Pad".into(),
                preset: GamepadPreset::Xbox,
            },
            cmd,
            events: event_rx,
        });
        for (code, repeat) in [
            (KeyCode::BTN_WEST, false),
            (KeyCode::BTN_WEST, true),
            (KeyCode::BTN_EAST, false),
            (KeyCode::BTN_EAST, true),
            (KeyCode::BTN_SOUTH, false),
            (KeyCode::BTN_START, false),
            (KeyCode::BTN_DPAD_UP, false),
        ] {
            events
                .send(WorkerEvent::Button {
                    code: code.0,
                    repeat,
                })
                .unwrap();
        }
        assert_eq!(
            controller.tick(true, false, &[], GamepadPreset::Auto),
            vec![
                TakeoverRole::Up,
                TakeoverRole::Up,
                TakeoverRole::Confirm,
                TakeoverRole::Back
            ]
        );
        events
            .send(WorkerEvent::Button {
                code: KeyCode::BTN_EAST.0,
                repeat: false,
            })
            .unwrap();
        assert!(
            controller
                .tick(false, false, &[], GamepadPreset::Auto)
                .is_empty()
        );
    }

    #[test]
    fn repeat_waits_for_the_delay_then_fires_at_rate() {
        let start = Instant::now();
        assert!(!repeat_due(
            start,
            start,
            start + Duration::from_millis(399)
        ));
        assert!(repeat_due(start, start, start + Duration::from_millis(400)));
        let fired = start + Duration::from_millis(400);
        assert!(!repeat_due(
            start,
            fired,
            fired + Duration::from_millis(119)
        ));
        assert!(repeat_due(start, fired, fired + Duration::from_millis(120)));
        assert!(!TakeoverRole::Confirm.repeats());
        assert!(TakeoverRole::Up.repeats());
    }

    #[test]
    fn discovery_failure_surfaces_an_error_and_backs_off() {
        let mut controller = TakeoverController::default();
        assert!(tick_headless(&mut controller).is_empty());
        assert!(!controller.is_active());
        assert_eq!(controller.attempts(), 1);
        let error = controller.last_error().unwrap_or("").to_string();
        assert!(
            error.contains("could not open"),
            "unexpected error: {error}"
        );
        assert!(tick_headless(&mut controller).is_empty());
        assert_eq!(
            controller.attempts(),
            1,
            "retry waits out the backoff window"
        );
    }

    #[test]
    fn daemon_return_releases_the_pad_and_clears_the_error() {
        let mut controller = TakeoverController::default();
        assert!(tick_headless(&mut controller).is_empty());
        assert!(controller.last_error().is_some());
        let roles = controller.tick(true, true, &[], GamepadPreset::Auto);
        assert!(roles.is_empty());
        assert!(!controller.is_active());
        assert_eq!(controller.last_error(), None);
    }

    #[test]
    fn unfocused_frames_neither_open_nor_grab() {
        let mut controller = TakeoverController::default();
        let roles = controller.tick(
            false,
            false,
            &["/dev/input/event-takeover-nonexistent".to_string()],
            GamepadPreset::Auto,
        );
        assert!(roles.is_empty());
        assert_eq!(controller.attempts(), 0);
        assert_eq!(controller.last_error(), None);
    }

    #[test]
    fn focus_transitions_toggle_the_worker_grab() {
        let mut controller = TakeoverController::default();
        let candidate = PadCandidate {
            display: "pad".to_string(),
            name: "Test Pad".to_string(),
            preset: GamepadPreset::Xbox,
        };
        let cmds = controller.inject_active(candidate);
        assert_eq!(controller.active_name(), Some("Test Pad"));
        assert!(
            controller
                .tick(true, false, &[], GamepadPreset::Auto)
                .is_empty()
        );
        assert!(
            cmds.try_recv().is_err(),
            "no grab command when focus is unchanged"
        );
        assert!(
            controller
                .tick(false, false, &[], GamepadPreset::Auto)
                .is_empty()
        );
        assert!(matches!(cmds.try_recv(), Ok(WorkerCmd::Grab(false))));
        assert!(
            controller
                .tick(true, false, &[], GamepadPreset::Auto)
                .is_empty()
        );
        assert!(matches!(cmds.try_recv(), Ok(WorkerCmd::Grab(true))));
        assert!(controller.is_active());
    }

    #[test]
    fn disabled_studio_navigation_releases_and_skips_takeover() {
        let mut controller = TakeoverController::default();
        let candidate = PadCandidate {
            display: "pad".to_string(),
            name: "Test Pad".to_string(),
            preset: GamepadPreset::Xbox,
        };
        let cmds = controller.inject_active(candidate);
        let mut saved = serde_json::to_value(Config::default()).unwrap();
        saved["gamepad"]["studio_navigation"] = serde_json::json!(false);
        controller.set_saved_config(&saved);
        let roles = controller.tick(
            true,
            false,
            &["/dev/input/event-takeover-nonexistent".to_string()],
            GamepadPreset::Auto,
        );
        assert!(roles.is_empty());
        assert!(!controller.is_active());
        assert!(matches!(cmds.try_recv(), Ok(WorkerCmd::Stop)));
        assert_eq!(controller.attempts(), 0);
        assert_eq!(controller.last_error(), None);
    }

    #[test]
    fn disabled_gamepad_releases_immediately_even_when_studio_navigation_enabled() {
        let mut controller = TakeoverController::default();
        let candidate = PadCandidate {
            display: "pad".to_string(),
            name: "Test Pad".to_string(),
            preset: GamepadPreset::Xbox,
        };
        let cmds = controller.inject_active(candidate);
        let mut saved = serde_json::to_value(Config::default()).unwrap();
        saved["gamepad"]["enabled"] = serde_json::json!(false);
        saved["gamepad"]["studio_navigation"] = serde_json::json!(true);
        controller.set_saved_config(&saved);
        assert!(!controller.is_active());
        assert!(matches!(cmds.try_recv(), Ok(WorkerCmd::Stop)));

        let roles = controller.tick(
            true,
            false,
            &["/dev/input/event-takeover-nonexistent".to_string()],
            GamepadPreset::Auto,
        );
        assert!(roles.is_empty());
        assert!(!controller.is_active());
        assert_eq!(controller.attempts(), 0);
        assert_eq!(controller.last_error(), None);
    }

    #[test]
    fn hat_only_events_translate_to_dpad_navigation_edges() {
        use evdev::AbsoluteAxisCode;

        let mut hat = HatMachine::new(NAVI);
        let up = InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_HAT0Y.0, -1);
        let down = InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_HAT0Y.0, 1);
        let neutral_y = InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_HAT0Y.0, 0);
        let left = InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_HAT0X.0, -1);
        let right = InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_HAT0X.0, 1);
        let neutral_x = InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_HAT0X.0, 0);

        assert_eq!(
            translate_takeover_event(&up, GamepadPreset::Xbox, &mut hat),
            vec![(KeyCode::BTN_DPAD_UP.0, true)]
        );
        // Direct vertical reversal releases Up before pressing Down.
        assert_eq!(
            translate_takeover_event(&down, GamepadPreset::Xbox, &mut hat),
            vec![
                (KeyCode::BTN_DPAD_UP.0, false),
                (KeyCode::BTN_DPAD_DOWN.0, true),
            ]
        );
        assert_eq!(
            translate_takeover_event(&neutral_y, GamepadPreset::Xbox, &mut hat),
            vec![(KeyCode::BTN_DPAD_DOWN.0, false)]
        );
        assert_eq!(
            translate_takeover_event(&left, GamepadPreset::Xbox, &mut hat),
            vec![(KeyCode::BTN_DPAD_LEFT.0, true)]
        );
        assert_eq!(
            translate_takeover_event(&right, GamepadPreset::Xbox, &mut hat),
            vec![
                (KeyCode::BTN_DPAD_LEFT.0, false),
                (KeyCode::BTN_DPAD_RIGHT.0, true),
            ]
        );
        assert_eq!(
            translate_takeover_event(&neutral_x, GamepadPreset::Xbox, &mut hat),
            vec![(KeyCode::BTN_DPAD_RIGHT.0, false)]
        );
    }

    #[test]
    fn dual_reporting_hat_and_key_dpad_deduplicates_both_orders() {
        use evdev::AbsoluteAxisCode;

        // Hat fires first, then matching D-pad key: only one press and one release.
        let mut hat = HatMachine::new(NAVI);
        let hat_left = InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_HAT0X.0, -1);
        let key_left_down = InputEvent::new(EventType::KEY.0, KeyCode::BTN_DPAD_LEFT.0, 1);
        let hat_zero = InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_HAT0X.0, 0);
        let key_left_up = InputEvent::new(EventType::KEY.0, KeyCode::BTN_DPAD_LEFT.0, 0);

        assert_eq!(
            translate_takeover_event(&hat_left, GamepadPreset::Xbox, &mut hat),
            vec![(KeyCode::BTN_DPAD_LEFT.0, true)]
        );
        assert!(translate_takeover_event(&key_left_down, GamepadPreset::Xbox, &mut hat).is_empty());
        assert!(translate_takeover_event(&hat_zero, GamepadPreset::Xbox, &mut hat).is_empty());
        assert_eq!(
            translate_takeover_event(&key_left_up, GamepadPreset::Xbox, &mut hat),
            vec![(KeyCode::BTN_DPAD_LEFT.0, false)]
        );

        // Key fires first, then matching hat: still only one press and one release.
        let mut hat = HatMachine::new(NAVI);
        let key_up_down = InputEvent::new(EventType::KEY.0, KeyCode::BTN_DPAD_UP.0, 1);
        let hat_up = InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_HAT0Y.0, -1);
        let key_up_up = InputEvent::new(EventType::KEY.0, KeyCode::BTN_DPAD_UP.0, 0);
        let hat_y_zero = InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_HAT0Y.0, 0);

        assert_eq!(
            translate_takeover_event(&key_up_down, GamepadPreset::Xbox, &mut hat),
            vec![(KeyCode::BTN_DPAD_UP.0, true)]
        );
        assert!(translate_takeover_event(&hat_up, GamepadPreset::Xbox, &mut hat).is_empty());
        assert!(translate_takeover_event(&key_up_up, GamepadPreset::Xbox, &mut hat).is_empty());
        assert_eq!(
            translate_takeover_event(&hat_y_zero, GamepadPreset::Xbox, &mut hat),
            vec![(KeyCode::BTN_DPAD_UP.0, false)]
        );
    }
}
