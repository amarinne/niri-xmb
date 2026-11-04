//! D9 fallback takeover: drive the D6 focus engine from a pad the studio
//! opens itself while the daemon is unreachable.
//!
//! The daemon owns pads while it runs. When the live connection stays down
//! past the reconnect window, the controller below opens the first pad the
//! shared discovery scan accepts, grabs it while the studio window is
//! focused, and translates its buttons into [`TakeoverRole`] verbs for the
//! focus engine. No keys are emitted, no uinput device is created, and
//! sticks, triggers, XHB sets, Holds, and combos stay daemon-only: the
//! fallback map is fixed (D-pad, faces, Start/Select, bumpers) and posted
//! only while the daemon is gone. The pad is released as soon as the daemon
//! returns.

use evdev::{Device, EventType, KeyCode};
use niri_xmb::config::GamepadPreset;
use niri_xmb::pad_probe::{discover_snapshot, normalize_event_for_preset, resolve_identity};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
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
    Menu,
    /// Open or close the on-screen keyboard (the daemon path sends F9).
    Keyboard,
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

/// Fixed Xbox-standard map from normalized evdev code to engine verb.
/// Returns `None` for everything the fallback deliberately ignores: sticks,
/// triggers, the X face, paddles, and keyboard codes.
pub(crate) fn role_for_code(code: u16) -> Option<TakeoverRole> {
    use TakeoverRole as Role;
    if code == KeyCode::BTN_DPAD_UP.0 {
        Some(Role::Up)
    } else if code == KeyCode::BTN_DPAD_DOWN.0 {
        Some(Role::Down)
    } else if code == KeyCode::BTN_DPAD_LEFT.0 {
        Some(Role::Left)
    } else if code == KeyCode::BTN_DPAD_RIGHT.0 {
        Some(Role::Right)
    } else if code == KeyCode::BTN_SOUTH.0 {
        Some(Role::Confirm)
    } else if code == KeyCode::BTN_EAST.0 || code == KeyCode::BTN_SELECT.0 {
        Some(Role::Back)
    } else if code == KeyCode::BTN_START.0 {
        Some(Role::Menu)
    } else if code == KeyCode::BTN_NORTH.0 {
        Some(Role::Keyboard)
    } else if code == KeyCode::BTN_TL.0 {
        Some(Role::Prev)
    } else if code == KeyCode::BTN_TR.0 {
        Some(Role::Next)
    } else {
        None
    }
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
    Role(TakeoverRole),
    Ended { error: Option<String> },
}

/// A held direction starts repeating after the initial delay, then fires at
/// the repeat rate. Pure so headless tests can pin the timing math.
fn repeat_due(pressed_at: Instant, last_fire: Instant, now: Instant) -> bool {
    const DELAY: Duration = Duration::from_millis(400);
    const RATE: Duration = Duration::from_millis(120);
    now.duration_since(pressed_at) >= DELAY && now.duration_since(last_fire) >= RATE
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
    let mut held: HashMap<TakeoverRole, (Instant, Instant)> = HashMap::new();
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
                                let event = normalize_event_for_preset(&event, preset);
                                if event.event_type() != EventType::KEY {
                                    continue;
                                }
                                let Some(role) = role_for_code(event.code()) else {
                                    continue;
                                };
                                match event.value() {
                                    1 => {
                                        held.insert(role, (now, now));
                                        let _ = events.send(WorkerEvent::Role(role));
                                    }
                                    0 => {
                                        held.remove(&role);
                                    }
                                    _ => {}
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
        for (role, (pressed_at, last_fire)) in held.iter_mut() {
            if role.repeats() && repeat_due(*pressed_at, *last_fire, now) {
                *last_fire = now;
                let _ = events.send(WorkerEvent::Role(*role));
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
    attempts: u32,
}

impl Default for TakeoverController {
    fn default() -> Self {
        Self {
            active: None,
            last_error: None,
            next_retry: None,
            focused: true,
            attempts: 0,
        }
    }
}

impl TakeoverController {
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
        if daemon_live {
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
                    WorkerEvent::Role(role) => roles.push(role),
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
    fn role_map_covers_drive_buttons_and_ignores_the_rest() {
        use TakeoverRole as Role;
        assert_eq!(role_for_code(KeyCode::BTN_DPAD_UP.0), Some(Role::Up));
        assert_eq!(role_for_code(KeyCode::BTN_DPAD_DOWN.0), Some(Role::Down));
        assert_eq!(role_for_code(KeyCode::BTN_DPAD_LEFT.0), Some(Role::Left));
        assert_eq!(role_for_code(KeyCode::BTN_DPAD_RIGHT.0), Some(Role::Right));
        assert_eq!(role_for_code(KeyCode::BTN_SOUTH.0), Some(Role::Confirm));
        assert_eq!(role_for_code(KeyCode::BTN_EAST.0), Some(Role::Back));
        assert_eq!(role_for_code(KeyCode::BTN_SELECT.0), Some(Role::Back));
        assert_eq!(role_for_code(KeyCode::BTN_START.0), Some(Role::Menu));
        assert_eq!(role_for_code(KeyCode::BTN_NORTH.0), Some(Role::Keyboard));
        assert_eq!(role_for_code(KeyCode::BTN_TL.0), Some(Role::Prev));
        assert_eq!(role_for_code(KeyCode::BTN_TR.0), Some(Role::Next));
        // Ignored: face X, sticks, triggers, keyboard codes.
        for code in [
            KeyCode::BTN_WEST.0,
            KeyCode::BTN_THUMBL.0,
            KeyCode::BTN_THUMBR.0,
            KeyCode::BTN_TL2.0,
            KeyCode::BTN_TR2.0,
            evdev::KeyCode::KEY_A.0,
            evdev::KeyCode::KEY_ENTER.0,
        ] {
            assert_eq!(role_for_code(code), None, "code {code}");
        }
    }

    #[test]
    fn every_role_is_reachable_from_some_button() {
        use TakeoverRole as Role;
        for role in [
            Role::Up,
            Role::Down,
            Role::Left,
            Role::Right,
            Role::Next,
            Role::Prev,
            Role::Confirm,
            Role::Back,
            Role::Menu,
        ] {
            assert!(
                (0..0x300u16).any(|code| role_for_code(code) == Some(role)),
                "{role:?} has no button"
            );
        }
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
}
