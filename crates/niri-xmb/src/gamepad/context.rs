//! Reader context, recovery gesture, and output ownership across queued generations.
use super::GamepadEvent;
use super::navi::{is_hat_axis, is_trigger_axis, normalize_signed, normalize_unsigned};
use crate::config::GamepadMode;
use evdev::{EventType, InputEvent, KeyCode};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VerbTarget {
    Popup,
    Studio(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PadContext {
    /// Emission ownership generation; increments only on meaningful context changes.
    pub generation: u64,
    /// Monotonic context revision; increments on every focus/popup/mode update so
    /// readers clear toggle-set latches without draining held outputs.
    pub revision: u64,
    pub requested: GamepadMode,
    pub default_controls: bool,
    pub studio_navigation: bool,
    pub focus: Option<(u64, String)>,
    pub popup: bool,
}

impl PadContext {
    pub fn new(requested: GamepadMode) -> Self {
        Self {
            generation: 0,
            revision: 0,
            requested,
            default_controls: false,
            studio_navigation: true,
            focus: None,
            popup: false,
        }
    }

    pub fn with_studio_navigation(mut self, enabled: bool) -> Self {
        self.studio_navigation = enabled;
        self
    }

    pub fn studio(&self) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|(_, app)| app == "niri-xmb-config-studio")
    }

    pub fn mode(&self) -> GamepadMode {
        if self.default_controls {
            GamepadMode::Navi
        } else {
            self.requested
        }
    }

    pub fn verb_target(&self) -> Option<VerbTarget> {
        if self.popup {
            Some(VerbTarget::Popup)
        } else if self.studio_navigation && self.mode() == GamepadMode::Game && self.studio() {
            self.focus.as_ref().map(|(id, _)| VerbTarget::Studio(*id))
        } else {
            None
        }
    }

    pub fn focus(&mut self, focus: Option<(u64, String)>, popup: bool) {
        if self.focus != focus || self.popup != popup {
            let prev_target = self.verb_target();
            self.focus = focus;
            self.popup = popup;
            self.revision += 1;
            if prev_target != self.verb_target() {
                self.generation += 1;
            }
        }
    }

    /// Whether the pad means the same thing under `next`. Only the focused
    /// window and its id differ when focus moves between ordinary windows,
    /// which is not a context switch: with focus-follows-mouse the pointer
    /// crosses window and monitor edges all the time while a stick drives it.
    pub fn means_same_as(&self, next: &PadContext) -> bool {
        self.requested == next.requested
            && self.default_controls == next.default_controls
            && self.verb_target() == next.verb_target()
    }

    pub fn defaults(&mut self, enabled: bool) {
        if self.default_controls != enabled {
            self.default_controls = enabled;
            self.revision += 1;
            self.generation += 1;
        }
    }

    pub fn toggle(&mut self) {
        self.requested = if self.requested == GamepadMode::Game {
            GamepadMode::Navi
        } else {
            GamepadMode::Game
        };
        self.revision += 1;
        self.generation += 1;
    }

    /// Return the requested mode to `mode`, the configured default.
    pub fn reset_requested_to(&mut self, mode: GamepadMode) -> bool {
        if self.requested != mode {
            self.requested = mode;
            self.revision += 1;
            self.generation += 1;
            true
        } else {
            false
        }
    }
}

/// Physical state survives a resolver reset. Held inputs need a new release/neutral.
#[derive(Default)]
pub(super) struct InputGate {
    down: HashSet<u16>,
    axes: HashMap<u16, f32>,
    blocked: HashSet<u16>,
    blocked_axes: HashSet<u16>,
}

impl InputGate {
    /// Held buttons that are members of `among`.
    pub fn held_among(&self, among: &HashSet<u16>) -> Vec<u16> {
        self.down
            .iter()
            .copied()
            .filter(|code| among.contains(code))
            .collect()
    }

    /// Let a button that was blocked by a transition keep acting as held.
    pub fn unblock(&mut self, code: u16) {
        self.blocked.remove(&code);
    }

    /// Pulled triggers that are members of `among`, with their pull.
    pub fn pulled_among(&self, among: &HashSet<u16>) -> Vec<(u16, f32)> {
        self.axes
            .iter()
            .filter(|(code, pull)| among.contains(code) && **pull > 0.0)
            .map(|(code, pull)| (*code, *pull))
            .collect()
    }

    /// Axis counterpart of [`Self::unblock`].
    pub fn unblock_axis(&mut self, code: u16) {
        self.blocked_axes.remove(&code);
    }

    pub fn transition(&mut self) {
        self.blocked = self.down.clone();
        self.blocked_axes = self
            .axes
            .iter()
            .filter(|(_, value)| value.abs() > 0.1)
            .map(|(code, _)| *code)
            .collect();
    }

    pub fn feed(&mut self, event: &InputEvent, ranges: &HashMap<u16, (i32, i32)>) -> bool {
        let code = event.code();
        match event.event_type() {
            EventType::KEY => {
                if event.value() == 0 {
                    self.down.remove(&code);
                } else {
                    self.down.insert(code);
                }
                if self.blocked.contains(&code) {
                    if event.value() == 0 {
                        self.blocked.remove(&code);
                    }
                    return false;
                }
            }
            EventType::ABSOLUTE => {
                let (min, max) = ranges
                    .get(&code)
                    .copied()
                    .unwrap_or(if is_trigger_axis(code) {
                        (0, 255)
                    } else {
                        (-32768, 32767)
                    });
                let value = if is_hat_axis(code) {
                    event.value().signum() as f32
                } else if is_trigger_axis(code) {
                    normalize_unsigned(event.value(), min, max)
                } else {
                    normalize_signed(event.value(), min, max)
                };
                self.axes.insert(code, value);
                if self.blocked_axes.contains(&code) {
                    if value.abs() <= 0.1 {
                        self.blocked_axes.remove(&code);
                    }
                    return false;
                }
            }
            _ => {}
        }
        true
    }
}

#[derive(Default)]
pub(super) struct RescueHold {
    down: HashSet<u16>,
    since: Option<Instant>,
    fired: bool,
}

impl RescueHold {
    pub fn feed(&mut self, event: &InputEvent, now: Instant) {
        if event.event_type() != EventType::KEY
            || ![KeyCode::BTN_THUMBL.0, KeyCode::BTN_THUMBR.0].contains(&event.code())
        {
            return;
        }
        if event.value() == 0 {
            self.down.remove(&event.code());
        } else {
            self.down.insert(event.code());
        }
        if self.down.len() == 2 {
            self.since.get_or_insert(now);
        } else {
            self.since = None;
        }
        // One activation until both stick clicks have been released.
        if self.down.is_empty() {
            self.fired = false;
        }
    }

    pub fn activate(&mut self, now: Instant) -> bool {
        if !self.fired
            && self.since.is_some_and(|since| {
                now.saturating_duration_since(since) >= Duration::from_secs(10)
            })
        {
            self.fired = true;
            true
        } else {
            false
        }
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        (!self.fired)
            .then_some(self.since)
            .flatten()
            .map(|since| since + Duration::from_secs(10))
    }
}

#[derive(Debug, Clone)]
pub(super) struct QueuedEvent {
    pub source: String,
    pub generation: u64,
    pub event: GamepadEvent,
}

#[derive(Debug, Clone)]
pub(super) enum QueuedItem {
    Event(QueuedEvent),
    /// Sent when a reader stops or unwinds so orphaned holds are released even
    /// if the reader epilogue did not run.
    SourceClosed {
        source: String,
    },
}

/// Count actual queued holds by reader and generation, so one pad cannot release
/// another pad's key. An old release never cancels a newer generation's hold.
#[derive(Default)]
pub(super) struct OutputLedger {
    generation: Option<u64>,
    releases: VecDeque<GamepadEvent>,
    holds: HashMap<(String, u64, bool, u16), usize>,
}

impl OutputLedger {
    pub fn next_release(&mut self, generation: u64) -> Option<GamepadEvent> {
        if self.generation != Some(generation) {
            // Drain globally before accepting the first press in a new context.
            // Readers can observe the generation at different poll boundaries.
            let held: BTreeSet<_> = self
                .holds
                .keys()
                .map(|(_, _, keyboard, code)| (*keyboard, *code))
                .collect();
            self.releases
                .extend(held.into_iter().map(|(keyboard, code)| {
                    if keyboard {
                        GamepadEvent::Keyboard {
                            code,
                            pressed: false,
                        }
                    } else {
                        GamepadEvent::PointerButton {
                            button: code,
                            pressed: false,
                        }
                    }
                }));
            self.holds.clear();
            self.generation = Some(generation);
        }
        self.releases.pop_front()
    }

    pub fn accept(&mut self, queued: QueuedEvent, generation: u64) -> Option<GamepadEvent> {
        let (keyboard, code, pressed) = match queued.event {
            GamepadEvent::Keyboard { code, pressed } => (true, code, pressed),
            GamepadEvent::PointerButton { button, pressed } => (false, button, pressed),
            event => return (queued.generation == generation).then_some(event),
        };
        let key = (queued.source, queued.generation, keyboard, code);
        if pressed {
            if queued.generation != generation {
                return None;
            }
            let already = self
                .holds
                .keys()
                .any(|(_, _, k, c)| *k == keyboard && *c == code);
            *self.holds.entry(key).or_default() += 1;
            (!already).then_some(queued.event)
        } else {
            let count = self.holds.get_mut(&key)?;
            *count -= 1;
            if *count == 0 {
                self.holds.remove(&key);
            }
            (!self
                .holds
                .keys()
                .any(|(_, _, k, c)| *k == keyboard && *c == code))
            .then_some(queued.event)
        }
    }

    /// Release every hold owned by `source` that no other source still holds.
    pub fn release_source(&mut self, source: &str) {
        let mut removed = BTreeSet::new();
        self.holds.retain(|(src, _, keyboard, code), _| {
            if src == source {
                removed.insert((*keyboard, *code));
                false
            } else {
                true
            }
        });
        for (keyboard, code) in removed {
            let still_held = self
                .holds
                .keys()
                .any(|(_, _, k, c)| *k == keyboard && *c == code);
            if !still_held {
                self.releases.push_back(if keyboard {
                    GamepadEvent::Keyboard {
                        code,
                        pressed: false,
                    }
                } else {
                    GamepadEvent::PointerButton {
                        button: code,
                        pressed: false,
                    }
                });
            }
        }
    }
}

/// Retry a failed grab every 250 ms, for five seconds after a context change.
#[derive(Default)]
pub(super) struct GrabRetry {
    started: Option<Instant>,
    next: Option<Instant>,
}

impl GrabRetry {
    pub fn reset(&mut self, now: Instant) {
        self.started = Some(now);
        self.next = Some(now);
    }
    pub fn due(&self, now: Instant) -> bool {
        self.started
            .is_some_and(|start| now.saturating_duration_since(start) <= Duration::from_secs(5))
            && self.next.is_some_and(|next| now >= next)
    }
    pub fn attempted(&mut self, now: Instant, success: bool) {
        self.next = (!success).then_some(now + Duration::from_millis(250));
    }

    pub fn next_deadline(&self, wants_grab: bool, grabbed: bool, now: Instant) -> Option<Instant> {
        if !wants_grab || grabbed {
            return None;
        }
        let start = self.started?;
        if now.saturating_duration_since(start) > Duration::from_secs(5) {
            return None;
        }
        self.next
    }
}
