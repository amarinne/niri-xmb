//! Navi mode: pointer/scroll sticks, triggers, modsets, and keyboard actions.

use super::GamepadEvent;
use super::xhb::XhbState;
use crate::config::{
    GamepadConfig, GamepadMode, GamepadModsetInput, GamepadNaviConfig, GamepadPointerAccelConfig,
    GamepadPointerStick, GamepadTriggerPoint, KeyChord, NaviAction, PedalInput, PointerButton,
    PointerSource, SpeedSocd, XhbActivation, decel_factor, gamepad_button_code,
    gamepad_modset_input, parse_navi_action, pedal_input, shape_trigger, shape_value,
};
use anyhow::Result;
use evdev::{AbsoluteAxisCode, EventType, InputEvent};
use niri_xmb::gamepad_hat::{
    HatAxis, HatMachine, NAVI, dpad_code, dpad_index, hat_axis, hat_direction,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

const NAVI_TICK: Duration = Duration::from_millis(8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpeedSide {
    Left,
    Right,
}

fn selected_inputs(side: SpeedSide, lt: f32, rt: f32) -> (f32, f32) {
    match side {
        SpeedSide::Left => (lt, 0.0),
        SpeedSide::Right => (0.0, rt),
    }
}

/// Independent SOCD side ordering for one trigger consumer (pointer or scroll).
#[derive(Debug, Default, Clone, Copy)]
struct SpeedSocdState {
    last: Option<SpeedSide>,
    first: Option<SpeedSide>,
}

impl SpeedSocdState {
    fn reset(&mut self) {
        self.last = None;
        self.first = None;
    }

    fn note_press(&mut self, side: SpeedSide) {
        self.last = Some(side);
        self.first.get_or_insert(side);
    }

    fn note_axis(&mut self, side: SpeedSide, previous: f32, normalized: f32, deadzone: f32) {
        if normalized > deadzone && previous <= deadzone {
            self.note_press(side);
        }
    }

    fn resolve(&mut self, lt: f32, rt: f32, deadzone: f32, mode: SpeedSocd) -> (f32, f32) {
        let lt_active = lt > deadzone;
        let rt_active = rt > deadzone;
        if !lt_active && !rt_active {
            self.reset();
            return (0.0, 0.0);
        }
        if lt_active != rt_active {
            let side = if lt_active {
                SpeedSide::Left
            } else {
                SpeedSide::Right
            };
            self.last = Some(side);
            self.first = Some(side);
            return if lt_active { (lt, 0.0) } else { (0.0, rt) };
        }

        let active = |side: SpeedSide| match side {
            SpeedSide::Left => lt_active,
            SpeedSide::Right => rt_active,
        };
        let fallback = if lt >= rt {
            SpeedSide::Left
        } else {
            SpeedSide::Right
        };
        let last = self.last.filter(|side| active(*side)).unwrap_or(fallback);
        let first = self.first.filter(|side| active(*side)).unwrap_or(last);
        self.last = Some(last);
        self.first = Some(first);

        match mode {
            SpeedSocd::Last => selected_inputs(last, lt, rt),
            SpeedSocd::First => selected_inputs(first, lt, rt),
            SpeedSocd::Cancel => (0.0, 0.0),
            SpeedSocd::Multiply => (lt, rt),
            SpeedSocd::PrioDecel => (lt, 0.0),
            SpeedSocd::PrioAccel => (0.0, rt),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct AccelRuntime {
    enabled: bool,
    decel_floor: f32,
    boost_cap: f32,
    smoothing_secs: f32,
}

impl AccelRuntime {
    fn from_config(config: &GamepadPointerAccelConfig) -> Self {
        Self {
            enabled: config.enabled,
            decel_floor: config.decel_floor,
            boost_cap: config.boost_cap,
            smoothing_secs: config.smoothing_ms / 1000.0,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct PointerRuntime {
    pub(super) enabled: bool,
    scroll_enabled: bool,
    source: PointerSource,
    scroll_source: PointerSource,
    stick_left: bool,
    deadzone: f32,
    curve: f32,
    speed: f32,
    max_step: f32,
    invert_x: bool,
    invert_y: bool,
    scroll_left: bool,
    scroll_deadzone: f32,
    scroll_curve: f32,
    scroll_speed: f32,
    scroll_invert_x: bool,
    scroll_invert_y: bool,
    trigger_deadzone: f32,
    full_pull: f32,
    trigger_curve: f32,
    trigger_points: Vec<GamepadTriggerPoint>,
    scroll_trigger_deadzone: f32,
    scroll_full_pull: f32,
    scroll_trigger_curve: f32,
    scroll_trigger_points: Vec<GamepadTriggerPoint>,
    decel_input: PedalInput,
    accel_input: PedalInput,
    speed_socd: SpeedSocd,
    accel: AccelRuntime,
    scroll_accel: AccelRuntime,
}

impl NaviRuntime {
    /// Buttons that act as modset activators or combo members.
    pub(super) fn mod_buttons(&self) -> &HashSet<u16> {
        &self.mod_buttons
    }

    /// Trigger axes that act as modset activators or chord members.
    pub(super) fn mod_triggers(&self) -> HashSet<u16> {
        self.activators
            .iter()
            .flatten()
            .filter_map(|input| match *input {
                GamepadModsetInput::Axis(code) => Some(code),
                GamepadModsetInput::Button(_) => None,
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
pub(super) struct NaviRuntime {
    xhb_enabled: bool,
    xhb_activation: XhbActivation,
    xhb_return_after_action: bool,
    tap_window: Duration,
    sets: Vec<HashMap<u16, NaviAction>>,
    activators: Vec<Vec<GamepadModsetInput>>,
    mod_buttons: HashSet<u16>,
    pub(super) mode_toggle: HashSet<u16>,
    pub(super) open_combo: HashSet<u16>,
    pub(super) default_mode: GamepadMode,
    pub(super) grab_in_navi: bool,
    pub(super) reset_on_disconnect: bool,
    pub(super) trigger_threshold: f32,
    pub(super) pointer: PointerRuntime,
    pub(super) bindings: HashMap<u16, NaviAction>,
}

impl NaviRuntime {
    pub(super) fn has_input(&self) -> bool {
        self.pointer.enabled
            || self.pointer.scroll_enabled
            || !self.bindings.is_empty()
            || (self.xhb_enabled && self.sets.iter().any(|set| !set.is_empty()))
    }

    pub(super) fn from_config(config: &GamepadConfig) -> Result<Self> {
        let navi: &GamepadNaviConfig = &config.navi;
        let pointer = &navi.pointer;
        let activators: Vec<Vec<GamepadModsetInput>> = navi
            .modset
            .iter()
            .map(|set| {
                if set.activator.is_empty()
                    || set.activator.len() > crate::config::MODSET_MAX_BUTTONS
                {
                    anyhow::bail!(
                        "modset activator must contain 1 to {} buttons or trigger axes",
                        crate::config::MODSET_MAX_BUTTONS
                    );
                }
                set.activator
                    .iter()
                    .map(|input| gamepad_modset_input(input))
                    .collect::<Result<Vec<_>>>()
            })
            .collect::<Result<_>>()?;
        let mod_buttons = activators
            .iter()
            .flatten()
            .filter_map(|input| match *input {
                GamepadModsetInput::Button(code) => Some(code),
                GamepadModsetInput::Axis(_) => None,
            })
            .collect();
        Ok(Self {
            xhb_enabled: navi.xhb.enabled,
            xhb_activation: navi.xhb.activation,
            xhb_return_after_action: navi.xhb.return_after_action,
            tap_window: Duration::from_millis(navi.xhb.tap_ms),
            sets: navi
                .modset
                .iter()
                .map(|set| navi_action_map(&set.bindings))
                .collect::<Result<_>>()?,
            activators,
            mod_buttons,
            mode_toggle: config.mode_toggle_codes()?,
            open_combo: config.open_combo_codes()?,
            default_mode: config.mode.default,
            grab_in_navi: config.mode.grab_in_navi,
            reset_on_disconnect: config.mode.reset_on_disconnect,
            trigger_threshold: pointer.trigger_threshold,
            pointer: PointerRuntime {
                enabled: pointer.enabled,
                scroll_enabled: pointer.scroll_enabled,
                source: pointer.source,
                scroll_source: pointer.scroll_source,
                stick_left: pointer.stick == GamepadPointerStick::Left,
                deadzone: pointer.deadzone,
                curve: pointer.curve,
                speed: pointer.speed,
                max_step: pointer.max_step,
                invert_x: pointer.invert_x,
                invert_y: pointer.invert_y,
                scroll_left: pointer.scroll_stick == GamepadPointerStick::Left,
                scroll_deadzone: pointer.scroll_deadzone,
                scroll_curve: pointer.scroll_curve,
                scroll_speed: pointer.scroll_speed,
                scroll_invert_x: pointer.scroll_invert_x,
                scroll_invert_y: pointer.scroll_invert_y,
                trigger_deadzone: pointer.trigger_deadzone,
                full_pull: pointer.full_pull,
                trigger_curve: pointer.trigger_curve,
                trigger_points: pointer.trigger_points.clone(),
                scroll_trigger_deadzone: pointer.scroll_trigger_deadzone,
                scroll_full_pull: pointer.scroll_full_pull,
                scroll_trigger_curve: pointer.scroll_trigger_curve,
                scroll_trigger_points: pointer.scroll_trigger_points.clone(),
                decel_input: pedal_input(&pointer.decel_axis)?,
                accel_input: pedal_input(&pointer.accel_axis)?,
                speed_socd: pointer.speed_socd,
                accel: AccelRuntime::from_config(&pointer.accel),
                scroll_accel: AccelRuntime::from_config(&pointer.scroll_accel),
            },
            bindings: navi_action_map(&navi.bindings)?,
        })
    }
}

fn navi_action_map(
    bindings: &std::collections::BTreeMap<String, String>,
) -> Result<HashMap<u16, NaviAction>> {
    bindings
        .iter()
        .map(|(button, action)| Ok((gamepad_button_code(button)?, parse_navi_action(action)?)))
        .collect()
}

/// Press a chord's keys in order, or release them in reverse.
fn key_events(chord: KeyChord, pressed: bool) -> Vec<GamepadEvent> {
    let event = |&code| GamepadEvent::Keyboard { code, pressed };
    if pressed {
        chord.codes().iter().map(event).collect()
    } else {
        chord.codes().iter().rev().map(event).collect()
    }
}

pub(super) fn is_trigger_axis(code: u16) -> bool {
    code == AbsoluteAxisCode::ABS_Z.0 || code == AbsoluteAxisCode::ABS_RZ.0
}

pub(super) fn is_hat_axis(code: u16) -> bool {
    hat_axis(code).is_some()
}

#[derive(Debug, Clone)]
struct TriggerAccel {
    config: AccelRuntime,
    points: Vec<GamepadTriggerPoint>,
    multiplier: f32,
}

impl TriggerAccel {
    fn new(config: AccelRuntime, points: Vec<GamepadTriggerPoint>) -> Self {
        Self {
            config,
            points,
            multiplier: 1.0,
        }
    }

    fn reset(&mut self) {
        self.multiplier = 1.0;
    }

    fn step(
        &mut self,
        lt: f32,
        rt: f32,
        deadzone: f32,
        full_pull: f32,
        curve: f32,
        dt: f32,
    ) -> f32 {
        let target = if !self.config.enabled {
            1.0
        } else {
            let lt = shape_trigger(lt, deadzone, full_pull, curve, &self.points);
            let rt = shape_trigger(rt, deadzone, full_pull, curve, &self.points);
            decel_factor(self.config.decel_floor, lt) * self.config.boost_cap.powf(rt)
        };
        if self.config.smoothing_secs <= 0.0 {
            self.multiplier = target;
        } else {
            let alpha = 1.0 - (-dt / self.config.smoothing_secs).exp();
            self.multiplier += (target - self.multiplier) * alpha;
            // The exponential approach never lands; snap the tail so a full
            // stop really stops the pointer.
            if (target - self.multiplier).abs() < 1e-3 {
                self.multiplier = target;
            }
        }
        self.multiplier
    }
}

pub(super) struct NaviTracker {
    xhb: XhbState,
    event_time: Duration,
    held_actions: HashMap<u16, NaviAction>,
    navi: Arc<NaviRuntime>,
    ranges: HashMap<u16, (i32, i32)>,
    pressed: HashSet<u16>,
    /// Buttons whose own action waits for release: activator inputs and combo
    /// members.
    deferred_buttons: HashSet<u16>,
    /// Own action of each deferred button, taken from the Desktop table.
    pending: HashMap<u16, NaviAction>,
    /// Set that supplied an action waiting for an unused release.
    pending_sets: HashMap<u16, usize>,
    /// Deferred buttons whose modset or combo ran while they were held.
    used: HashSet<u16>,
    /// Buttons of the open combo currently held.
    combo_down: HashSet<u16>,
    combo_fired: bool,
    /// Buttons currently held that act as the brake or gas pedal.
    pedal_buttons: HashSet<u16>,
    pointer_hold: HashMap<u16, PointerButton>,
    keyboard_hold: HashMap<u16, KeyChord>,
    axes: HashMap<u16, f32>,
    dpad: HatMachine,
    pointer_socd: SpeedSocdState,
    scroll_socd: SpeedSocdState,
    last_tick: Option<Instant>,
    scroll_remainder: f32,
    scroll_remainder_x: f32,
    pointer_accel: TriggerAccel,
    scroll_accel: TriggerAccel,
}

impl NaviTracker {
    pub(super) fn new(navi: Arc<NaviRuntime>, ranges: HashMap<u16, (i32, i32)>) -> Self {
        let pointer_accel =
            TriggerAccel::new(navi.pointer.accel, navi.pointer.trigger_points.clone());
        let scroll_accel = TriggerAccel::new(
            navi.pointer.scroll_accel,
            navi.pointer.scroll_trigger_points.clone(),
        );
        let mut deferred_buttons = HashSet::new();
        if navi.xhb_enabled {
            deferred_buttons.extend(&navi.mod_buttons);
        }
        deferred_buttons.extend(navi.open_combo.iter().copied());
        deferred_buttons.extend(navi.mode_toggle.iter().copied());
        Self {
            xhb: XhbState::new(navi.xhb_activation, navi.activators.clone()),
            event_time: Duration::ZERO,
            held_actions: HashMap::new(),
            navi,
            ranges,
            pressed: HashSet::new(),
            deferred_buttons,
            pending: HashMap::new(),
            pending_sets: HashMap::new(),
            used: HashSet::new(),
            combo_down: HashSet::new(),
            combo_fired: false,
            pedal_buttons: HashSet::new(),
            pointer_hold: HashMap::new(),
            keyboard_hold: HashMap::new(),
            axes: HashMap::new(),
            dpad: HatMachine::new(NAVI),
            pointer_socd: SpeedSocdState::default(),
            scroll_socd: SpeedSocdState::default(),
            last_tick: None,
            scroll_remainder: 0.0,
            scroll_remainder_x: 0.0,
            pointer_accel,
            scroll_accel,
        }
    }

    /// Drop toggle-set latches without touching held buttons or axes.
    pub(super) fn clear_latches(&mut self) {
        self.xhb.clear_latch();
    }

    pub(super) fn reset(&mut self) -> Vec<GamepadEvent> {
        let mut released: Vec<_> = self
            .keyboard_hold
            .drain()
            .flat_map(|(_, chord)| key_events(chord, false))
            .collect();
        released.extend(
            self.pointer_hold
                .drain()
                .map(|(_, button)| GamepadEvent::PointerButton {
                    button: button.code(),
                    pressed: false,
                }),
        );
        self.xhb = XhbState::new(self.navi.xhb_activation, self.navi.activators.clone());
        self.held_actions.clear();
        self.pressed.clear();
        self.pending.clear();
        self.pending_sets.clear();
        self.used.clear();
        self.combo_down.clear();
        self.combo_fired = false;
        self.pedal_buttons.clear();
        self.pointer_hold.clear();
        self.dpad.reset();
        self.axes.clear();
        self.last_tick = None;
        self.scroll_remainder = 0.0;
        self.scroll_remainder_x = 0.0;
        self.pointer_accel.reset();
        self.scroll_accel.reset();
        self.pointer_socd.reset();
        self.scroll_socd.reset();
        released
    }

    #[cfg(test)]
    pub(super) fn update(&mut self, event: &InputEvent) -> Vec<GamepadEvent> {
        self.update_at(
            event,
            event
                .timestamp()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default(),
        )
    }

    /// Keep device timestamps: queued event batches must not shorten the tap gap.
    pub(super) fn update_at(
        &mut self,
        event: &InputEvent,
        timestamp: Duration,
    ) -> Vec<GamepadEvent> {
        self.update_inner(event, timestamp, false)
    }

    /// Popup-open Navi update: keeps modset/chord state and emits only
    /// `XmbToggle` without mutating pointer/keyboard/continuous holds.
    pub(super) fn update_popup_at(
        &mut self,
        event: &InputEvent,
        timestamp: Duration,
    ) -> Vec<GamepadEvent> {
        self.update_inner(event, timestamp, true)
    }

    fn update_inner(
        &mut self,
        event: &InputEvent,
        timestamp: Duration,
        toggles_only: bool,
    ) -> Vec<GamepadEvent> {
        self.event_time = timestamp;
        let mut events = Vec::new();
        match event.event_type() {
            EventType::KEY => {
                self.key_event(event.code(), event.value(), toggles_only, &mut events);
            }
            EventType::ABSOLUTE => {
                self.absolute_event(event.code(), event.value(), toggles_only, &mut events);
            }
            _ => {}
        }
        events
    }

    /// Pull of a speed pedal: the trigger's normalized axis, or 0/1 for a
    /// button pedal.
    fn pedal_value(&self, input: PedalInput) -> f32 {
        match input {
            PedalInput::Axis(code) => self.axes.get(&code).copied().unwrap_or(0.0),
            PedalInput::Button(code) => f32::from(u8::from(self.pedal_buttons.contains(&code))),
        }
    }

    /// Track a button configured as the brake or gas pedal. It also keeps
    /// its own binding; the two are independent.
    fn pedal_button_event(&mut self, code: u16, pressed: bool) {
        let input = PedalInput::Button(code);
        let side = if input == self.navi.pointer.decel_input {
            SpeedSide::Left
        } else if input == self.navi.pointer.accel_input {
            SpeedSide::Right
        } else {
            return;
        };
        if pressed {
            if self.pedal_buttons.insert(code) {
                self.pointer_socd.note_press(side);
                self.scroll_socd.note_press(side);
            }
        } else {
            self.pedal_buttons.remove(&code);
        }
    }

    fn key_event(
        &mut self,
        code: u16,
        value: i32,
        toggles_only: bool,
        events: &mut Vec<GamepadEvent>,
    ) {
        if dpad_index(code).is_some() {
            let bound = self.action_for(code).is_some();
            let delta = self.dpad.key(code, value, bound);
            if let Some(index) = delta.release {
                events.extend(self.button_events(dpad_code(index), false, toggles_only));
            }
            if let Some(index) = delta.press {
                events.extend(self.button_events(dpad_code(index), true, toggles_only));
            }
            return;
        }

        match value {
            1 => events.extend(self.button_events(code, true, toggles_only)),
            0 => events.extend(self.button_events(code, false, toggles_only)),
            _ => {}
        }
    }

    /// Mark a deferred button as used by its modset or combo.
    fn mark_used(&mut self, code: u16) {
        if self.deferred_buttons.contains(&code) {
            self.used.insert(code);
        }
    }

    /// Track open-combo presses so their members do not tap their own action.
    fn combo_press(&mut self, code: u16) {
        if !self.navi.open_combo.contains(&code) {
            return;
        }
        self.combo_down.insert(code);
        if !self.combo_fired && self.combo_down.len() == self.navi.open_combo.len() {
            self.combo_fired = true;
            for member in &self.navi.open_combo {
                self.used.insert(*member);
            }
        }
    }

    fn release_events(&mut self, code: u16) -> Vec<GamepadEvent> {
        let mut events = Vec::new();
        if let Some(button) = self.pointer_hold.remove(&code) {
            events.push(GamepadEvent::PointerButton {
                button: button.code(),
                pressed: false,
            });
        }
        if let Some(chord) = self.keyboard_hold.remove(&code) {
            events.extend(key_events(chord, false));
        }
        let pending = self.pending.remove(&code);
        let set = self.pending_sets.remove(&code);
        let used = self.used.remove(&code);
        if !used && let Some(action) = pending {
            if set.is_some() && set == self.xhb.active() {
                self.xhb.note_set_action();
            }
            events.extend(self.tap_events(action));
        }
        events
    }

    /// Emit a deferred action as a tap: presses and releases arrive together.
    fn tap_events(&mut self, action: NaviAction) -> Vec<GamepadEvent> {
        match action {
            NaviAction::Pointer(button) => vec![
                GamepadEvent::PointerButton {
                    button: button.code(),
                    pressed: true,
                },
                GamepadEvent::PointerButton {
                    button: button.code(),
                    pressed: false,
                },
            ],
            NaviAction::Key(chord) => {
                let mut events = key_events(chord, true);
                events.extend(key_events(chord, false));
                events
            }
            NaviAction::Scroll(direction) => self
                .digital_scroll_event(direction, 0)
                .into_iter()
                .collect(),
            NaviAction::ScrollH(direction) => self
                .digital_scroll_event(0, direction)
                .into_iter()
                .collect(),
            NaviAction::Niri(action) => vec![GamepadEvent::Navi(NaviAction::Niri(action))],
            NaviAction::XmbToggle => vec![GamepadEvent::Navi(NaviAction::XmbToggle)],
            // Directional movement is hold-driven; deferred buttons wait for
            // release and have no discrete tap step.
            NaviAction::Move(..) => Vec::new(),
        }
    }

    fn button_events(&mut self, code: u16, pressed: bool, toggles_only: bool) -> Vec<GamepadEvent> {
        if pressed {
            if !self.pressed.insert(code) {
                return Vec::new();
            }
            if !toggles_only {
                self.pedal_button_event(code, true);
            }
            if self.navi.xhb_enabled {
                self.xhb.press(code, self.event_time, self.navi.tap_window);
                // Any chord use suppresses mod button taps, including Base fall-through.
                for modifier in self.navi.mod_buttons.clone() {
                    if modifier != code && self.pressed.contains(&modifier) {
                        self.mark_used(modifier);
                        if self.navi.mod_buttons.contains(&code) {
                            self.mark_used(code);
                        }
                    }
                }
            }
            if self.deferred_buttons.contains(&code) {
                self.combo_press(code);
                // A mod button only holds its modset: no Base or modset action.
                let mod_button = self.navi.xhb_enabled && self.navi.mod_buttons.contains(&code);
                let own = if mod_button {
                    None
                } else {
                    self.set_action(code)
                };
                let resolved = if mod_button {
                    None
                } else {
                    own.or_else(|| self.navi.bindings.get(&code).copied())
                };
                if let Some(action) = resolved
                    && (!toggles_only || action == NaviAction::XmbToggle)
                {
                    if own.is_some() && self.navi.xhb_return_after_action {
                        self.pending_sets
                            .insert(code, self.xhb.active().expect("set action"));
                    }
                    self.pending.insert(code, action);
                }
                return Vec::new();
            }
            self.button_press(code, toggles_only)
        } else {
            if !self.pressed.remove(&code) {
                return Vec::new();
            }
            self.pedal_button_event(code, false);
            if self.navi.open_combo.contains(&code) {
                self.combo_down.remove(&code);
                self.combo_fired = false;
            }
            if self.navi.xhb_enabled {
                self.xhb.release(code, self.event_time);
            }
            self.held_actions.remove(&code);
            self.release_events(code)
        }
    }

    fn button_press(&mut self, code: u16, toggles_only: bool) -> Vec<GamepadEvent> {
        let (action, from_set) = self.action_and_source(code);
        let Some(action) = action else {
            return Vec::new();
        };
        if toggles_only && action != NaviAction::XmbToggle {
            return Vec::new();
        }
        if from_set && self.navi.xhb_return_after_action {
            self.xhb.note_set_action();
        }
        if !toggles_only {
            self.held_actions.insert(code, action);
        }
        self.dispatch_action(code, action)
    }

    fn dispatch_action(&mut self, code: u16, action: NaviAction) -> Vec<GamepadEvent> {
        let event = match action {
            NaviAction::Pointer(button) => {
                self.pointer_hold.insert(code, button);
                Some(GamepadEvent::PointerButton {
                    button: button.code(),
                    pressed: true,
                })
            }
            NaviAction::Scroll(direction) => self.digital_scroll_event(direction, 0),
            NaviAction::ScrollH(direction) => self.digital_scroll_event(0, direction),
            // Directional button movement is generated by `tick` while
            // the button remains in `pressed`, just like stick motion.
            // A single fixed jump here made a held D-pad unusable.
            NaviAction::Move(..) => None,
            NaviAction::Niri(action) => Some(GamepadEvent::Navi(NaviAction::Niri(action))),
            NaviAction::XmbToggle => Some(GamepadEvent::Navi(NaviAction::XmbToggle)),
            NaviAction::Key(chord) => {
                self.keyboard_hold.insert(code, chord);
                return key_events(chord, true);
            }
        };
        event.into_iter().collect()
    }

    fn action_for(&self, code: u16) -> Option<NaviAction> {
        self.action_and_source(code).0
    }

    /// Resolve an action and whether the active modset supplied it.
    fn action_and_source(&self, code: u16) -> (Option<NaviAction>, bool) {
        if let Some(action) = self.set_action(code) {
            return (Some(action), true);
        }
        (self.navi.bindings.get(&code).copied(), false)
    }

    /// Treat `code` as already held, without emitting anything: a modset
    /// activator that stays down across a popup open or close.
    pub(super) fn carry_held(&mut self, code: u16) {
        let _ = self.button_events(code, true, false);
    }

    /// Trigger counterpart of [`Self::carry_held`].
    pub(super) fn carry_trigger(&mut self, code: u16, normalized: f32) {
        self.trigger_moved(code, normalized);
    }

    fn trigger_moved(&mut self, code: u16, normalized: f32) {
        self.axes.insert(code, normalized);
        if self.navi.xhb_enabled {
            // A threshold of 0 means any pull; a released trigger never holds.
            let held = normalized > 0.0 && normalized >= self.navi.trigger_threshold;
            self.xhb.axis(code, held);
        }
    }

    /// The action the currently held modset binds to `code`, if any.
    pub(super) fn modset_action(&self, code: u16) -> Option<NaviAction> {
        self.set_action(code)
    }

    fn set_action(&self, code: u16) -> Option<NaviAction> {
        if !self.navi.xhb_enabled {
            return None;
        }
        let set = self.xhb.active()?;
        self.navi.sets[set].get(&code).copied()
    }

    /// One-step credit for a digital scroll press. A stick-source scroll
    /// consumer ignores digital input entirely, including this tap.
    fn digital_scroll_event(&self, vertical: i8, horizontal: i8) -> Option<GamepadEvent> {
        if !self.navi.pointer.scroll_enabled
            || self.navi.pointer.scroll_source == PointerSource::Stick
        {
            return None;
        }
        Some(GamepadEvent::PointerScroll {
            steps: f32::from(vertical)
                * if self.navi.pointer.scroll_invert_y {
                    -1.0
                } else {
                    1.0
                },
            horizontal: f32::from(horizontal)
                * if self.navi.pointer.scroll_invert_x {
                    -1.0
                } else {
                    1.0
                },
        })
    }

    fn absolute_event(
        &mut self,
        code: u16,
        value: i32,
        toggles_only: bool,
        events: &mut Vec<GamepadEvent>,
    ) {
        if let Some(axis) = hat_axis(code) {
            self.hat_event(axis, value, toggles_only, events);
        } else if is_trigger_axis(code) {
            let (min, max) = self.ranges.get(&code).copied().unwrap_or((0, 255));
            let normalized = normalize_unsigned(value, min, max);
            let previous = self.axes.get(&code).copied().unwrap_or(0.0);
            let side = if PedalInput::Axis(code) == self.navi.pointer.decel_input {
                Some(SpeedSide::Left)
            } else if PedalInput::Axis(code) == self.navi.pointer.accel_input {
                Some(SpeedSide::Right)
            } else {
                None
            };
            if let Some(side) = side {
                self.pointer_socd.note_axis(
                    side,
                    previous,
                    normalized,
                    self.navi.pointer.trigger_deadzone,
                );
                self.scroll_socd.note_axis(
                    side,
                    previous,
                    normalized,
                    self.navi.pointer.scroll_trigger_deadzone,
                );
            }
            self.trigger_moved(code, normalized);
        } else if code == AbsoluteAxisCode::ABS_X.0
            || code == AbsoluteAxisCode::ABS_Y.0
            || code == AbsoluteAxisCode::ABS_RX.0
            || code == AbsoluteAxisCode::ABS_RY.0
        {
            let (min, max) = self.ranges.get(&code).copied().unwrap_or((-32768, 32767));
            self.axes.insert(code, normalize_signed(value, min, max));
        }
    }

    fn hat_event(
        &mut self,
        axis: HatAxis,
        value: i32,
        toggles_only: bool,
        events: &mut Vec<GamepadEvent>,
    ) {
        let bound = hat_direction(axis, value)
            .is_some_and(|index| self.action_for(dpad_code(index)).is_some());
        let delta = self.dpad.axis(axis, value, bound);
        // If the corresponding key is still held it takes ownership, and its
        // release will emit the button-up.
        if let Some(index) = delta.release {
            events.extend(self.button_events(dpad_code(index), false, toggles_only));
        }
        if let Some(index) = delta.press {
            events.extend(self.button_events(dpad_code(index), true, toggles_only));
        }
    }

    #[cfg(test)]
    fn speed_socd_inputs(&mut self, lt: f32, rt: f32) -> (f32, f32) {
        self.pointer_socd.resolve(
            lt,
            rt,
            self.navi.pointer.trigger_deadzone,
            self.navi.pointer.speed_socd,
        )
    }

    #[cfg(test)]
    fn scroll_speed_socd_inputs(&mut self, lt: f32, rt: f32) -> (f32, f32) {
        self.scroll_socd.resolve(
            lt,
            rt,
            self.navi.pointer.scroll_trigger_deadzone,
            self.navi.pointer.speed_socd,
        )
    }

    /// True when analog sticks, digital move/scroll holds, or trigger
    /// smoothing require periodic 8 ms ticking. When false, the reader thread
    /// can sleep until the next evdev or context wakeup.
    pub(super) fn needs_tick(&self) -> bool {
        if !self.navi.pointer.enabled && !self.navi.pointer.scroll_enabled {
            return false;
        }
        if (self.pointer_accel.multiplier - 1.0).abs() >= 1e-3
            || (self.scroll_accel.multiplier - 1.0).abs() >= 1e-3
        {
            return true;
        }
        let raw_lt = self.pedal_value(self.navi.pointer.decel_input);
        let raw_rt = self.pedal_value(self.navi.pointer.accel_input);
        let min_trig_dz = self
            .navi
            .pointer
            .trigger_deadzone
            .min(self.navi.pointer.scroll_trigger_deadzone);
        if raw_lt > min_trig_dz || raw_rt > min_trig_dz {
            return true;
        }
        if self.navi.pointer.enabled && self.navi.pointer.source != PointerSource::Dpad {
            let (sx, sy) = if self.navi.pointer.stick_left {
                self.stick(AbsoluteAxisCode::ABS_X, AbsoluteAxisCode::ABS_Y)
            } else {
                self.stick(AbsoluteAxisCode::ABS_RX, AbsoluteAxisCode::ABS_RY)
            };
            let (sx, sy) = apply_radial_deadzone(sx, sy, self.navi.pointer.deadzone);
            if sx != 0.0 || sy != 0.0 {
                return true;
            }
        }
        if self.navi.pointer.scroll_enabled
            && self.navi.pointer.scroll_source != PointerSource::Dpad
        {
            let (sx, sy) = if self.navi.pointer.scroll_left {
                self.stick(AbsoluteAxisCode::ABS_X, AbsoluteAxisCode::ABS_Y)
            } else {
                self.stick(AbsoluteAxisCode::ABS_RX, AbsoluteAxisCode::ABS_RY)
            };
            let (sx, sy) = apply_radial_deadzone(sx, sy, self.navi.pointer.scroll_deadzone);
            if sx != 0.0 || sy != 0.0 {
                return true;
            }
        }
        self.pressed.iter().any(|code| {
            matches!(
                self.held_actions.get(code),
                Some(NaviAction::Move(..) | NaviAction::Scroll(..) | NaviAction::ScrollH(..))
            )
        })
    }

    pub(super) fn clear_tick_clock(&mut self) {
        self.last_tick = None;
    }

    pub(super) fn tick(&mut self, now: Instant) -> Vec<GamepadEvent> {
        let Some(last) = self.last_tick else {
            self.last_tick = Some(now);
            return Vec::new();
        };
        let dt = now.saturating_duration_since(last).as_secs_f32().min(0.05);
        if dt < NAVI_TICK.as_secs_f32() * 0.5 {
            return Vec::new();
        }
        self.last_tick = Some(now);
        if !self.navi.pointer.enabled && !self.navi.pointer.scroll_enabled {
            return Vec::new();
        }

        let mut events = Vec::with_capacity(2);
        let raw_lt = self.pedal_value(self.navi.pointer.decel_input);
        let raw_rt = self.pedal_value(self.navi.pointer.accel_input);
        let trigger_deadzone = self.navi.pointer.trigger_deadzone;
        let trigger_curve = self.navi.pointer.trigger_curve;
        let (pointer_lt, pointer_rt) = self.pointer_socd.resolve(
            raw_lt,
            raw_rt,
            trigger_deadzone,
            self.navi.pointer.speed_socd,
        );
        let pointer_multiplier = self.pointer_accel.step(
            pointer_lt,
            pointer_rt,
            trigger_deadzone,
            self.navi.pointer.full_pull,
            trigger_curve,
            dt,
        );

        let (mut x, mut y) = if self.navi.pointer.source == PointerSource::Dpad {
            (0.0, 0.0)
        } else {
            let (stick_x, stick_y) = if self.navi.pointer.stick_left {
                self.stick(AbsoluteAxisCode::ABS_X, AbsoluteAxisCode::ABS_Y)
            } else {
                self.stick(AbsoluteAxisCode::ABS_RX, AbsoluteAxisCode::ABS_RY)
            };
            let (stick_x, stick_y) =
                apply_radial_deadzone(stick_x, stick_y, self.navi.pointer.deadzone);
            (
                shape_value(stick_x, self.navi.pointer.curve),
                shape_value(stick_y, self.navi.pointer.curve),
            )
        };

        // Button bindings share the stick's time-based motion path. Keeping
        // the direction in `pressed` makes a press start motion and release
        // stop it without synthetic key repeats. Deferred chord buttons wait in
        // `pending` and never drive continuous motion while held. An explicit
        // stick source ignores these bindings, and an explicit D-pad source
        // parks the stick above, so the two can never drive the pointer together.
        if self.navi.pointer.source != PointerSource::Stick {
            let (button_x, button_y) = self
                .pressed
                .iter()
                .filter_map(|code| match self.held_actions.get(code).copied() {
                    Some(NaviAction::Move(dx, dy)) => Some((dx, dy)),
                    _ => None,
                })
                .fold((0_i16, 0_i16), |(x, y), (dx, dy)| {
                    (x.saturating_add(dx), y.saturating_add(dy))
                });
            x = (x + f32::from(button_x)).clamp(-1.0, 1.0);
            y = (y + f32::from(button_y)).clamp(-1.0, 1.0);
        }
        if self.navi.pointer.invert_x {
            x = -x;
        }
        if self.navi.pointer.invert_y {
            y = -y;
        }
        let dx = clamp_step(
            x * self.navi.pointer.speed * pointer_multiplier * dt,
            self.navi.pointer.max_step,
        );
        let dy = clamp_step(
            y * self.navi.pointer.speed * pointer_multiplier * dt,
            self.navi.pointer.max_step,
        );
        if self.navi.pointer.enabled && (dx.abs() > 0.01 || dy.abs() > 0.01) {
            events.push(GamepadEvent::PointerMotion { dx, dy });
        }

        if self.navi.pointer.scroll_enabled {
            let scroll_source = self.navi.pointer.scroll_source;
            // The stick's Y axis scrolls vertically and its X axis
            // horizontally, each through its own deadzone so a mostly
            // vertical push does not drift sideways.
            let (mut scroll_x, mut scroll) = if scroll_source == PointerSource::Dpad {
                (0.0, 0.0)
            } else {
                let (scroll_x, scroll_y) = if self.navi.pointer.scroll_left {
                    self.stick(AbsoluteAxisCode::ABS_X, AbsoluteAxisCode::ABS_Y)
                } else {
                    self.stick(AbsoluteAxisCode::ABS_RX, AbsoluteAxisCode::ABS_RY)
                };
                let axis = |value: f32| {
                    shape_value(
                        apply_deadzone(value, self.navi.pointer.scroll_deadzone),
                        self.navi.pointer.scroll_curve,
                    )
                };
                (axis(scroll_x), axis(scroll_y))
            };
            // Held digital scroll joins the same time-based path as the
            // stick. The press itself still credits one step in
            // `button_press`/`dispatch_action`, while deferred chord buttons
            // wait in `pending` until an unused release.
            if scroll_source != PointerSource::Stick {
                let (mut digital, mut digital_x) = (0_i32, 0_i32);
                for code in &self.pressed {
                    match self.held_actions.get(code).copied() {
                        Some(NaviAction::Scroll(direction)) => {
                            digital = digital.saturating_add(i32::from(direction));
                        }
                        Some(NaviAction::ScrollH(direction)) => {
                            digital_x = digital_x.saturating_add(i32::from(direction));
                        }
                        _ => {}
                    }
                }
                scroll = (scroll + digital as f32).clamp(-1.0, 1.0);
                scroll_x = (scroll_x + digital_x as f32).clamp(-1.0, 1.0);
            }
            if self.navi.pointer.scroll_invert_x {
                scroll_x = -scroll_x;
            }
            if self.navi.pointer.scroll_invert_y {
                scroll = -scroll;
            }
            let scroll_deadzone = self.navi.pointer.scroll_trigger_deadzone;
            let (scroll_lt, scroll_rt) = self.scroll_socd.resolve(
                raw_lt,
                raw_rt,
                scroll_deadzone,
                self.navi.pointer.speed_socd,
            );
            let scroll_multiplier = self.scroll_accel.step(
                scroll_lt,
                scroll_rt,
                scroll_deadzone,
                self.navi.pointer.scroll_full_pull,
                self.navi.pointer.scroll_trigger_curve,
                dt,
            );
            let rate = self.navi.pointer.scroll_speed * scroll_multiplier * dt;
            self.scroll_remainder += scroll * rate;
            self.scroll_remainder_x += scroll_x * rate;
            if self.scroll_remainder.abs() >= 0.01 || self.scroll_remainder_x.abs() >= 0.01 {
                events.push(GamepadEvent::PointerScroll {
                    steps: self.scroll_remainder,
                    horizontal: self.scroll_remainder_x,
                });
                self.scroll_remainder = 0.0;
                self.scroll_remainder_x = 0.0;
            }
        }
        events
    }

    fn stick(&self, axis_x: AbsoluteAxisCode, axis_y: AbsoluteAxisCode) -> (f32, f32) {
        (
            self.axes.get(&axis_x.0).copied().unwrap_or(0.0),
            self.axes.get(&axis_y.0).copied().unwrap_or(0.0),
        )
    }
}

pub(super) fn normalize_signed(value: i32, min: i32, max: i32) -> f32 {
    let center = (min as f32 + max as f32) * 0.5;
    let half = (max as f32 - min as f32) * 0.5;
    if half <= 0.0 {
        0.0
    } else {
        ((value as f32 - center) / half).clamp(-1.0, 1.0)
    }
}

pub(super) fn normalize_unsigned(value: i32, min: i32, max: i32) -> f32 {
    if max <= min {
        0.0
    } else {
        ((value as f32 - min as f32) / (max as f32 - min as f32)).clamp(0.0, 1.0)
    }
}

fn apply_radial_deadzone(x: f32, y: f32, deadzone: f32) -> (f32, f32) {
    let magnitude = (x * x + y * y).sqrt();
    if magnitude <= deadzone || magnitude == 0.0 {
        return (0.0, 0.0);
    }
    let scale = ((magnitude - deadzone) / (1.0 - deadzone).max(0.001)).min(1.0);
    (x / magnitude * scale, y / magnitude * scale)
}

fn apply_deadzone(value: f32, deadzone: f32) -> f32 {
    let magnitude = value.abs();
    if magnitude <= deadzone {
        0.0
    } else {
        value.signum() * ((magnitude - deadzone) / (1.0 - deadzone).max(0.001))
    }
}

fn clamp_step(value: f32, max_step: f32) -> f32 {
    // Validation rejects negative values, so zero is the documented "no cap"
    // value. Returning zero here used to stop the pointer completely.
    if max_step > 0.0 {
        value.clamp(-max_step, max_step)
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{GamepadModsetConfig, PointerSource};
    use crate::gamepad::test_support::{
        abs, key, navi_tracker, navi_tracker_from, navi_tracker_with_button_motion,
        navi_tracker_with_socd,
    };
    use evdev::KeyCode;
    use std::collections::BTreeMap;

    /// Base fixture with D-pad move and scroll bindings plus explicit sources.
    fn tracker_with(pointer_source: PointerSource, scroll_source: PointerSource) -> NaviTracker {
        let mut config = GamepadConfig::default();
        config.navi.pointer.source = pointer_source;
        config.navi.pointer.scroll_source = scroll_source;
        config
            .navi
            .bindings
            .insert("BTN_DPAD_UP".into(), "pointer.move-up".into());
        config
            .navi
            .bindings
            .insert("BTN_DPAD_DOWN".into(), "pointer.scroll-down".into());
        config
            .navi
            .bindings
            .insert("BTN_DPAD_LEFT".into(), "pointer.move-left".into());
        navi_tracker_from(config)
    }

    fn scroll_steps(events: &[GamepadEvent]) -> f32 {
        events
            .iter()
            .filter_map(|event| match event {
                GamepadEvent::PointerScroll { steps, .. } => Some(*steps),
                _ => None,
            })
            .sum()
    }

    fn pointer_dx(events: &[GamepadEvent]) -> f32 {
        events
            .iter()
            .filter_map(|event| match event {
                GamepadEvent::PointerMotion { dx, .. } => Some(*dx),
                _ => None,
            })
            .sum()
    }

    #[test]
    fn navi_base_maps_clicks_and_xmb_toggle() {
        let mut tracker = navi_tracker();
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
            vec![GamepadEvent::PointerButton {
                button: PointerButton::Left.code(),
                pressed: true,
            }]
        );
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 0)),
            vec![GamepadEvent::PointerButton {
                button: PointerButton::Left.code(),
                pressed: false,
            }]
        );
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_NORTH, 1)),
            vec![GamepadEvent::Navi(NaviAction::XmbToggle)]
        );
    }

    #[test]
    fn navi_modsets_resolve_dpad_and_triggers() {
        let mut config = GamepadConfig::default();
        config.navi.modset.push(modset(
            "monitors",
            &["ABS_Z"],
            "BTN_DPAD_RIGHT",
            "niri.focus-monitor-next",
        ));
        let mut tracker = navi_tracker_from(config);
        assert!(tracker.update(&key(KeyCode::BTN_TL, 1)).is_empty());
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 1)),
            vec![GamepadEvent::Navi(NaviAction::Niri(
                crate::config::NaviNiriAction::FocusWorkspacePrev
            ))]
        );
        tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 0));
        tracker.update(&key(KeyCode::BTN_TL, 0));

        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_RIGHT, 1)),
            vec![GamepadEvent::Navi(NaviAction::Niri(
                crate::config::NaviNiriAction::FocusMonitorNext
            ))]
        );
    }

    fn modset(name: &str, activator: &[&str], button: &str, action: &str) -> GamepadModsetConfig {
        GamepadModsetConfig {
            name: name.into(),
            activator: activator.iter().map(|input| (*input).to_string()).collect(),
            bindings: BTreeMap::from([(button.to_string(), action.to_string())]),
        }
    }

    #[test]
    fn mod_button_only_holds_its_modset_even_with_a_base_binding() {
        // A Base binding left on a mod button by an older config never runs.
        let mut config = GamepadConfig::default();
        config
            .navi
            .bindings
            .insert("BTN_TL".into(), "pointer.back".into());
        let mut tracker = navi_tracker_from(config);
        assert!(tracker.update(&key(KeyCode::BTN_TL, 1)).is_empty());
        assert!(tracker.update(&key(KeyCode::BTN_TL, 0)).is_empty());
    }

    #[test]
    fn activator_button_used_by_its_modset_does_not_tap_on_release() {
        let mut tracker = navi_tracker();
        assert!(tracker.update(&key(KeyCode::BTN_TL, 1)).is_empty());
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 1)),
            vec![GamepadEvent::Navi(NaviAction::Niri(
                crate::config::NaviNiriAction::FocusWorkspacePrev
            ))]
        );
        tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 0));
        assert!(tracker.update(&key(KeyCode::BTN_TL, 0)).is_empty());
    }

    #[test]
    fn key_combo_holds_in_order_and_releases_in_reverse() {
        let mut config = GamepadConfig::default();
        config
            .navi
            .bindings
            .insert("BTN_WEST".into(), "key.leftctrl+leftshift+t".into());
        config
            .navi
            .bindings
            .insert("BTN_NORTH".into(), "key.ctrl+w".into());
        let mut tracker = navi_tracker_from(config);
        let keys = |codes: &[KeyCode], pressed: bool| {
            codes
                .iter()
                .map(|code| GamepadEvent::Keyboard {
                    code: code.0,
                    pressed,
                })
                .collect::<Vec<_>>()
        };
        let chord = [
            KeyCode::KEY_LEFTCTRL,
            KeyCode::KEY_LEFTSHIFT,
            KeyCode::KEY_T,
        ];
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_WEST, 1)),
            keys(&chord, true)
        );
        let reversed = [
            KeyCode::KEY_T,
            KeyCode::KEY_LEFTSHIFT,
            KeyCode::KEY_LEFTCTRL,
        ];
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_WEST, 0)),
            keys(&reversed, false)
        );
        // Aliases resolve to the same left-hand keys.
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_NORTH, 1)),
            keys(&[KeyCode::KEY_LEFTCTRL, KeyCode::KEY_W], true)
        );
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_NORTH, 0)),
            keys(&[KeyCode::KEY_W, KeyCode::KEY_LEFTCTRL], false)
        );
    }

    #[test]
    fn dpad_mod_button_only_holds_its_modset() {
        let mut config = GamepadConfig::default();
        config.navi.modset = Vec::from([modset(
            "dpad",
            &["BTN_DPAD_UP"],
            "BTN_DPAD_LEFT",
            "niri.focus-monitor-prev",
        )]);
        let mut tracker = navi_tracker_from(config);
        assert!(tracker.update(&key(KeyCode::BTN_DPAD_UP, 1)).is_empty());
        // Its Base Up key never runs while it holds a modset.
        assert!(tracker.update(&key(KeyCode::BTN_DPAD_UP, 0)).is_empty());
    }

    #[test]
    fn list_order_wins_when_multiple_single_activators_are_held() {
        let mut config = GamepadConfig::default();
        config.navi.modset = Vec::from([
            modset(
                "zzz_first_trigger",
                &["ABS_Z"],
                "BTN_DPAD_LEFT",
                "niri.focus-monitor-prev",
            ),
            modset(
                "aaa_second_trigger",
                &["ABS_RZ"],
                "BTN_DPAD_LEFT",
                "niri.focus-monitor-next",
            ),
        ]);
        let mut tracker = navi_tracker_from(config);
        tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 1)),
            vec![GamepadEvent::Navi(NaviAction::Niri(
                crate::config::NaviNiriAction::FocusMonitorPrev
            ))]
        );
        tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 0));
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 0));
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 1)),
            vec![GamepadEvent::Navi(NaviAction::Niri(
                crate::config::NaviNiriAction::FocusMonitorNext
            ))]
        );
    }

    #[test]
    fn trigger_modsets_share_the_pointer_threshold() {
        let mut config = GamepadConfig::default();
        config.navi.modset = Vec::from([modset(
            "trigger",
            &["ABS_Z"],
            "BTN_DPAD_LEFT",
            "niri.focus-monitor-prev",
        )]);
        config.navi.pointer.trigger_threshold = 0.7;
        let mut tracker = navi_tracker_from(config);

        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 153));
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 1)),
            vec![GamepadEvent::Keyboard {
                code: KeyCode::KEY_LEFT.0,
                pressed: true,
            }],
            "below the shared threshold the Desktop key runs"
        );
        tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 0));

        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 204));
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 1)),
            vec![GamepadEvent::Navi(NaviAction::Niri(
                crate::config::NaviNiriAction::FocusMonitorPrev
            ))]
        );
    }

    #[test]
    fn combo_member_tap_runs_its_own_action_on_release() {
        let config = GamepadConfig {
            open_combo: vec!["BTN_SELECT".into(), "BTN_START".into()],
            ..GamepadConfig::default()
        };
        let mut tracker = navi_tracker_from(config);
        assert!(tracker.update(&key(KeyCode::BTN_START, 1)).is_empty());
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_START, 0)),
            vec![
                GamepadEvent::Keyboard {
                    code: KeyCode::KEY_LEFTMETA.0,
                    pressed: true,
                },
                GamepadEvent::Keyboard {
                    code: KeyCode::KEY_LEFTMETA.0,
                    pressed: false,
                },
            ]
        );
    }

    #[test]
    fn combo_members_used_together_do_not_tap_on_release() {
        let config = GamepadConfig {
            open_combo: vec!["BTN_SELECT".into(), "BTN_START".into()],
            ..GamepadConfig::default()
        };
        let mut tracker = navi_tracker_from(config);
        assert!(tracker.update(&key(KeyCode::BTN_SELECT, 1)).is_empty());
        assert!(tracker.update(&key(KeyCode::BTN_START, 1)).is_empty());
        assert!(tracker.update(&key(KeyCode::BTN_START, 0)).is_empty());
        assert!(tracker.update(&key(KeyCode::BTN_SELECT, 0)).is_empty());
    }

    #[test]
    fn navi_hat_dpad_uses_the_same_modsets() {
        let mut tracker = navi_tracker();
        tracker.update(&key(KeyCode::BTN_TL, 1));
        assert_eq!(
            tracker.update(&abs(AbsoluteAxisCode::ABS_HAT0X, -1)),
            vec![GamepadEvent::Navi(NaviAction::Niri(
                crate::config::NaviNiriAction::FocusWorkspacePrev
            ))]
        );
        assert!(
            tracker
                .update(&abs(AbsoluteAxisCode::ABS_HAT0X, 0))
                .is_empty()
        );
    }

    #[test]
    fn navi_pointer_deadzone_and_motion() {
        let mut tracker = navi_tracker();
        let now = Instant::now();
        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 0));
        tracker.last_tick = Some(now - Duration::from_millis(20));
        assert!(tracker.tick(now).is_empty());

        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 32767));
        tracker.last_tick = Some(now - Duration::from_millis(20));
        let events = tracker.tick(now);
        assert!(matches!(
            events.as_slice(),
            [GamepadEvent::PointerMotion { dx, .. }] if *dx > 0.0
        ));
    }

    #[test]
    fn held_button_motion_repeats_on_ticks_and_stops_on_release() {
        let mut tracker = navi_tracker_with_button_motion();
        let now = Instant::now();
        assert!(tracker.update(&key(KeyCode::BTN_DPAD_UP, 1)).is_empty());

        tracker.last_tick = Some(now - Duration::from_millis(20));
        let first = tracker.tick(now);
        assert!(matches!(
            first.as_slice(),
            [GamepadEvent::PointerMotion { dx, dy }]
                if dx.abs() < 0.01 && *dy < 0.0
        ));

        tracker.last_tick = Some(now - Duration::from_millis(20));
        assert!(matches!(
            tracker.tick(now).as_slice(),
            [GamepadEvent::PointerMotion { dy, .. }] if *dy < 0.0
        ));

        assert!(tracker.update(&key(KeyCode::BTN_DPAD_UP, 0)).is_empty());
        tracker.last_tick = Some(now - Duration::from_millis(20));
        assert!(tracker.tick(now).is_empty());
    }

    #[test]
    fn trigger_accel_multiplier_targets_and_deadzone() {
        let mut accel = TriggerAccel::new(
            AccelRuntime {
                enabled: true,
                decel_floor: 0.30,
                boost_cap: 2.50,
                smoothing_secs: 0.0,
            },
            Vec::new(),
        );
        assert!((accel.step(0.0, 0.0, 0.08, 1.0, 1.0, 0.008) - 1.0).abs() < 1e-5);
        assert!((accel.step(1.0, 0.0, 0.08, 1.0, 1.0, 0.008) - 0.30).abs() < 1e-5);
        assert!((accel.step(0.0, 1.0, 0.08, 1.0, 1.0, 0.008) - 2.50).abs() < 1e-5);
        assert!((accel.step(1.0, 1.0, 0.08, 1.0, 1.0, 0.008) - 0.75).abs() < 1e-5);
        assert!((accel.step(0.08, 0.0, 0.08, 1.0, 1.0, 0.008) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn speed_socd_modes_resolve_simultaneous_inputs() {
        let mut multiply = navi_tracker_with_socd(SpeedSocd::Multiply);
        assert_eq!(multiply.speed_socd_inputs(0.8, 0.6), (0.8, 0.6));

        let mut last = navi_tracker_with_socd(SpeedSocd::Last);
        last.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
        last.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
        assert_eq!(last.speed_socd_inputs(1.0, 1.0), (0.0, 1.0));

        let mut first = navi_tracker_with_socd(SpeedSocd::First);
        first.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
        first.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
        assert_eq!(first.speed_socd_inputs(1.0, 1.0), (1.0, 0.0));
        first.update(&abs(AbsoluteAxisCode::ABS_Z, 0));
        assert_eq!(first.speed_socd_inputs(0.0, 1.0), (0.0, 1.0));

        let mut cancel = navi_tracker_with_socd(SpeedSocd::Cancel);
        assert_eq!(cancel.speed_socd_inputs(1.0, 1.0), (0.0, 0.0));
        assert_eq!(cancel.speed_socd_inputs(1.0, 0.0), (1.0, 0.0));

        let mut prio_decel = navi_tracker_with_socd(SpeedSocd::PrioDecel);
        assert_eq!(prio_decel.speed_socd_inputs(1.0, 1.0), (1.0, 0.0));
        assert_eq!(prio_decel.speed_socd_inputs(1.0, 0.0), (1.0, 0.0));

        let mut prio_accel = navi_tracker_with_socd(SpeedSocd::PrioAccel);
        assert_eq!(prio_accel.speed_socd_inputs(1.0, 1.0), (0.0, 1.0));
        assert_eq!(prio_accel.speed_socd_inputs(0.0, 1.0), (0.0, 1.0));

        last.update(&abs(AbsoluteAxisCode::ABS_RZ, 0));
        assert_eq!(last.speed_socd_inputs(1.0, 0.0), (1.0, 0.0));
        assert_eq!(last.speed_socd_inputs(0.0, 0.0), (0.0, 0.0));
    }

    #[test]
    fn trigger_points_interpolate_and_fall_back() {
        let points = [
            GamepadTriggerPoint {
                pull: 0.25,
                output: 0.10,
            },
            GamepadTriggerPoint {
                pull: 0.50,
                output: 0.30,
            },
            GamepadTriggerPoint {
                pull: 0.75,
                output: 0.70,
            },
        ];
        assert!((shape_trigger(0.08, 0.08, 0.90, 1.0, &points) - 0.0).abs() < 1e-6);
        assert!((shape_trigger(0.25, 0.08, 0.90, 1.0, &points) - 0.10).abs() < 1e-6);
        assert!((shape_trigger(0.50, 0.08, 0.90, 1.0, &points) - 0.30).abs() < 1e-6);
        assert!((shape_trigger(0.75, 0.08, 0.90, 1.0, &points) - 0.70).abs() < 1e-6);
        assert!((shape_trigger(0.85, 0.08, 0.90, 1.0, &points) - 0.90).abs() < 1e-6);
        assert_eq!(shape_trigger(0.90, 0.08, 0.90, 1.0, &points), 1.0);
        assert_eq!(shape_trigger(1.0, 0.08, 0.90, 1.0, &points), 1.0);
        assert!(
            (shape_trigger(0.50, 0.08, 0.90, 3.0, &[]) - (0.42_f32 / 0.82).powf(3.0)).abs() < 1e-6
        );
        assert!((shape_trigger(0.50, 0.08, 0.90, 1.0, &[]) - 0.42 / 0.82).abs() < 1e-6);
    }

    #[test]
    fn trigger_accel_smoothing_converges() {
        let mut accel = TriggerAccel::new(
            AccelRuntime {
                enabled: true,
                decel_floor: 0.30,
                boost_cap: 2.50,
                smoothing_secs: 0.09,
            },
            Vec::new(),
        );
        let first = accel.step(0.0, 1.0, 0.08, 1.0, 1.0, 0.09);
        assert!(first > 1.0 && first < 2.5);
        for _ in 0..20 {
            accel.step(0.0, 1.0, 0.08, 1.0, 1.0, 0.09);
        }
        assert!((accel.step(0.0, 1.0, 0.08, 1.0, 1.0, 0.09) - 2.5).abs() < 0.01);
    }

    fn zero_floor_accel(smoothing_secs: f32) -> TriggerAccel {
        TriggerAccel::new(
            AccelRuntime {
                enabled: true,
                decel_floor: 0.0,
                boost_cap: 2.50,
                smoothing_secs,
            },
            Vec::new(),
        )
    }

    #[test]
    fn zero_floor_follows_the_curve_toward_a_hundredth_and_stops_at_full_pull() {
        let mut accel = zero_floor_accel(0.0);
        // Inside the trigger deadzone the brake is not engaged.
        assert_eq!(accel.step(0.08, 0.0, 0.08, 1.0, 1.0, 0.008), 1.0);
        // Halfway through the pull range the factor is 0.01^0.5, as for any
        // other floor.
        assert!((accel.step(0.54, 0.0, 0.08, 1.0, 1.0, 0.008) - 0.1).abs() < 1e-5);
        // Just short of full pull it is still about 0.01, not 0.
        assert!(accel.step(0.998, 0.0, 0.08, 1.0, 1.0, 0.008) > 0.009);
        assert_eq!(accel.step(1.0, 1.0, 0.08, 1.0, 1.0, 0.008), 0.0);
        // Gas alone keeps its boost.
        assert!((accel.step(0.0, 1.0, 0.08, 1.0, 1.0, 0.008) - 2.5).abs() < 1e-5);
    }

    #[test]
    fn zero_floor_smoothing_ramps_down_and_back_up() {
        let mut accel = zero_floor_accel(0.09);
        let first = accel.step(1.0, 0.0, 0.08, 1.0, 1.0, 0.008);
        assert!(
            first > 0.0 && first < 1.0,
            "smoothing ramps into the stop: {first}"
        );
        let mut previous = first;
        for _ in 0..200 {
            let next = accel.step(1.0, 0.0, 0.08, 1.0, 1.0, 0.008);
            assert!(next <= previous);
            previous = next;
        }
        assert_eq!(previous, 0.0, "the ramp lands on a true stop");

        let release = accel.step(0.0, 0.0, 0.08, 1.0, 1.0, 0.008);
        assert!(
            release > 0.0 && release < 1.0,
            "smoothing ramps back: {release}"
        );
        for _ in 0..200 {
            accel.step(0.0, 0.0, 0.08, 1.0, 1.0, 0.008);
        }
        assert_eq!(accel.multiplier, 1.0);
    }

    fn tick_dt(tracker: &mut NaviTracker, ms: u64) -> Vec<GamepadEvent> {
        let now = Instant::now();
        tracker.last_tick = Some(now - Duration::from_millis(ms));
        tracker.tick(now)
    }

    #[test]
    fn zero_floor_brake_stops_the_pointer_at_full_pull() {
        let mut config = GamepadConfig::default();
        config.navi.pointer.full_pull = 0.95;
        let mut tracker = navi_tracker_from(config);
        tracker.pointer_accel = zero_floor_accel(0.0);
        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 32767));
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 247));
        let events = tick_dt(&mut tracker, 8);
        assert_eq!(tracker.pointer_accel.multiplier, 0.0);
        assert!(events.is_empty(), "full stop must stop motion: {events:?}");

        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 0));
        assert!(matches!(
            tick_dt(&mut tracker, 8).as_slice(),
            [GamepadEvent::PointerMotion { dx, .. }] if *dx > 0.0
        ));
    }

    #[test]
    fn navi_pointer_tick_uses_trigger_accel() {
        let mut tracker = navi_tracker();
        tracker.pointer_accel = TriggerAccel::new(
            AccelRuntime {
                enabled: true,
                decel_floor: 0.30,
                boost_cap: 2.50,
                smoothing_secs: 0.0,
            },
            Vec::new(),
        );
        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 32767));

        let base = tick_dt(&mut tracker, 8);
        let base_dx = match base.as_slice() {
            [GamepadEvent::PointerMotion { dx, .. }] => *dx,
            _ => panic!("expected pointer motion: {base:?}"),
        };

        tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
        let boosted = tick_dt(&mut tracker, 8);
        let boosted_dx = match boosted.as_slice() {
            [GamepadEvent::PointerMotion { dx, .. }] => *dx,
            _ => panic!("expected boosted pointer motion: {boosted:?}"),
        };
        assert!(boosted_dx > base_dx);

        tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 0));
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
        let slowed = tick_dt(&mut tracker, 8);
        let slowed_dx = match slowed.as_slice() {
            [GamepadEvent::PointerMotion { dx, .. }] => *dx,
            _ => panic!("expected slowed pointer motion: {slowed:?}"),
        };
        assert!(slowed_dx < base_dx);
    }

    #[test]
    fn pointer_and_scroll_trigger_shapes_are_independent() {
        let mut config = GamepadConfig::default();
        config.navi.pointer.source = PointerSource::Dpad;
        config.navi.pointer.scroll_source = PointerSource::Dpad;
        config.navi.pointer.accel.smoothing_ms = 0.0;
        config.navi.pointer.scroll_accel.smoothing_ms = 0.0;
        config.navi.pointer.trigger_deadzone = 0.08;
        config.navi.pointer.trigger_curve = 1.0;
        config.navi.pointer.trigger_points = vec![GamepadTriggerPoint {
            pull: 0.50,
            output: 0.20,
        }];
        config.navi.pointer.scroll_trigger_deadzone = 0.40;
        config.navi.pointer.scroll_trigger_curve = 2.0;
        config.navi.pointer.scroll_trigger_points = vec![GamepadTriggerPoint {
            pull: 0.70,
            output: 0.90,
        }];
        config
            .navi
            .bindings
            .insert("BTN_DPAD_UP".into(), "pointer.move-up".into());
        config
            .navi
            .bindings
            .insert("BTN_DPAD_DOWN".into(), "pointer.scroll-down".into());
        let mut tracker = navi_tracker_from(config);

        tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 153)); // The same 0.6 pull reaches both paths.
        tracker.update(&key(KeyCode::BTN_DPAD_UP, 1));
        tracker.update(&key(KeyCode::BTN_DPAD_DOWN, 1));
        tick_dt(&mut tracker, 20);

        assert_ne!(
            tracker.pointer_accel.multiplier,
            tracker.scroll_accel.multiplier
        );
        assert!(
            tracker.pointer_accel.multiplier < tracker.scroll_accel.multiplier,
            "pointer {} vs scroll {}",
            tracker.pointer_accel.multiplier,
            tracker.scroll_accel.multiplier
        );
    }

    #[test]
    fn remapped_trigger_axes_swap_decel_and_accel() {
        fn multiplier_probe(config: GamepadConfig) -> (f32, f32, f32) {
            let mut tracker = navi_tracker_from(config);
            tracker.update(&abs(AbsoluteAxisCode::ABS_X, 32767));
            let base = pointer_dx(&tick_dt(&mut tracker, 8));

            tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
            let z = pointer_dx(&tick_dt(&mut tracker, 8));
            tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 0));

            tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
            let rz = pointer_dx(&tick_dt(&mut tracker, 8));
            (base, z, rz)
        }

        let mut default = GamepadConfig::default();
        default.navi.pointer.accel.smoothing_ms = 0.0;
        let (base, z, rz) = multiplier_probe(default);
        assert!(z < base, "default ABS_Z (LT) must brake: {z} vs {base}");
        assert!(rz > base, "default ABS_RZ (RT) must boost: {rz} vs {base}");

        let mut swapped = GamepadConfig::default();
        swapped.navi.pointer.accel.smoothing_ms = 0.0;
        swapped.navi.pointer.decel_axis = "ABS_RZ".into();
        swapped.navi.pointer.accel_axis = "ABS_Z".into();
        let (base, z, rz) = multiplier_probe(swapped);
        assert!(rz < base, "remapped ABS_RZ must brake: {rz} vs {base}");
        assert!(z > base, "remapped ABS_Z must boost: {z} vs {base}");
    }

    #[test]
    fn a_button_can_be_the_binary_brake_or_gas_pedal() {
        let mut config = GamepadConfig::default();
        config.navi.pointer.accel.smoothing_ms = 0.0;
        config.navi.pointer.accel.decel_floor = 0.0;
        config.navi.pointer.decel_axis = "BTN_TL".into();
        config.navi.pointer.accel_axis = "BTN_TR".into();
        let mut tracker = navi_tracker_from(config);
        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 32767));
        let base = pointer_dx(&tick_dt(&mut tracker, 8));
        assert!(base > 0.0);

        // A held button is a full pull; a zero floor stops the pointer.
        tracker.update(&key(KeyCode::BTN_TL, 1));
        assert!(
            tick_dt(&mut tracker, 8).is_empty(),
            "binary brake at 0 must stop"
        );
        tracker.update(&key(KeyCode::BTN_TL, 0));

        tracker.update(&key(KeyCode::BTN_TR, 1));
        assert!(pointer_dx(&tick_dt(&mut tracker, 8)) > base);
        tracker.update(&key(KeyCode::BTN_TR, 0));
        assert!((pointer_dx(&tick_dt(&mut tracker, 8)) - base).abs() < 1e-3);
    }

    #[test]
    fn zero_max_step_disables_the_cap() {
        let mut config = GamepadConfig::default();
        config.navi.pointer.max_step = 0.0;
        let mut tracker = navi_tracker_from(config);
        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 32767));
        let dx = pointer_dx(&tick_dt(&mut tracker, 20));
        assert!(
            dx > 0.0,
            "a held stick must move the pointer when the cap is disabled: {dx}"
        );
    }

    #[test]
    fn pointer_source_stick_ignores_move_bindings() {
        let mut tracker = tracker_with(PointerSource::Stick, PointerSource::Auto);
        assert!(tracker.update(&key(KeyCode::BTN_DPAD_UP, 1)).is_empty());
        assert!(tick_dt(&mut tracker, 20).is_empty());

        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 32767));
        assert!(pointer_dx(&tick_dt(&mut tracker, 20)) > 0.0);
    }

    #[test]
    fn pointer_source_dpad_ignores_stick() {
        let mut tracker = tracker_with(PointerSource::Dpad, PointerSource::Auto);
        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 32767));
        assert!(tick_dt(&mut tracker, 20).is_empty());

        tracker.update(&key(KeyCode::BTN_DPAD_UP, 1));
        let events = tick_dt(&mut tracker, 20);
        assert!(matches!(
            events.as_slice(),
            [GamepadEvent::PointerMotion { dy, .. }] if *dy < 0.0
        ));
    }

    #[test]
    fn pointer_source_auto_keeps_additive_legacy() {
        // Default deadzone, curve and speed, 20 ms tick.
        let defaults = GamepadConfig::default().navi.pointer;
        let shaped = ((0.5 - defaults.deadzone) / (1.0 - defaults.deadzone)).powf(defaults.curve);
        let expected_dx = shaped * defaults.speed * 0.02;

        let mut stick_only = tracker_with(PointerSource::Auto, PointerSource::Auto);
        stick_only.update(&abs(AbsoluteAxisCode::ABS_X, 16384));
        let events = tick_dt(&mut stick_only, 20);
        assert!(
            (pointer_dx(&events) - expected_dx).abs() < 1.0,
            "{events:?}"
        );

        let mut both = tracker_with(PointerSource::Auto, PointerSource::Auto);
        both.update(&abs(AbsoluteAxisCode::ABS_X, 16384));
        both.update(&key(KeyCode::BTN_DPAD_UP, 1));
        let events = tick_dt(&mut both, 20);
        assert!(
            matches!(
                events.as_slice(),
                [GamepadEvent::PointerMotion { dx, dy }]
                    if (*dx - expected_dx).abs() < 1.0 && *dy < -20.0
            ),
            "{events:?}"
        );
    }

    #[test]
    fn pointer_scroll_source_resolve_independently() {
        let mut tracker = tracker_with(PointerSource::Dpad, PointerSource::Stick);
        // A fully deflected pointer stick has no effect while D-pad drives it.
        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 32767));
        tracker.update(&abs(AbsoluteAxisCode::ABS_RY, 30000));
        let events = tick_dt(&mut tracker, 50);
        assert!(pointer_dx(&events).abs() < 0.01, "{events:?}");
        assert!(scroll_steps(&events).abs() > 0.1, "{events:?}");

        // The digital scroll binding is inert while the stick scrolls.
        tracker.update(&abs(AbsoluteAxisCode::ABS_RY, 0));
        assert!(tracker.update(&key(KeyCode::BTN_DPAD_DOWN, 1)).is_empty());
        assert!(scroll_steps(&tick_dt(&mut tracker, 20)).abs() < 0.01);

        tracker.update(&key(KeyCode::BTN_DPAD_UP, 1));
        let events = tick_dt(&mut tracker, 20);
        assert!(
            matches!(
                events.as_slice(),
                [GamepadEvent::PointerMotion { dy, .. }] if *dy < 0.0
            ),
            "{events:?}"
        );
        assert!(scroll_steps(&events).abs() < 0.01);
    }

    #[test]
    fn scroll_source_dpad_holds_continuously() {
        let mut tracker = tracker_with(PointerSource::Auto, PointerSource::Dpad);
        // Press credits one step for the initial tap.
        assert_eq!(
            scroll_steps(&tracker.update(&key(KeyCode::BTN_DPAD_DOWN, 1))),
            1.0
        );

        // Ten 50 ms ticks integrate scroll_speed * 0.5 steps.
        let expected = GamepadConfig::default().navi.pointer.scroll_speed * 0.5;
        let mut total = 0.0;
        for _ in 0..10 {
            total += scroll_steps(&tick_dt(&mut tracker, 60));
        }
        assert!((total - expected).abs() < 0.05, "{total}");

        // RT raises the magnitude of the same hold through scroll_accel.
        tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
        let boosted = scroll_steps(&tick_dt(&mut tracker, 60));
        tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 0));
        let base = scroll_steps(&tick_dt(&mut tracker, 60));
        assert!(boosted.abs() > base.abs(), "{boosted} vs {base}");
    }

    #[test]
    fn scroll_tap_emits_one_step() {
        let mut tracker = tracker_with(PointerSource::Auto, PointerSource::Dpad);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_DOWN, 1)),
            vec![GamepadEvent::PointerScroll {
                steps: 1.0,
                horizontal: 0.0
            }]
        );
        assert!(tracker.update(&key(KeyCode::BTN_DPAD_DOWN, 0)).is_empty());
        assert!(tick_dt(&mut tracker, 20).is_empty());
    }

    #[test]
    fn horizontal_scroll_binding_taps_and_holds_sideways() {
        let mut config = GamepadConfig::default();
        config.navi.pointer.scroll_source = PointerSource::Dpad;
        config
            .navi
            .bindings
            .insert("BTN_DPAD_RIGHT".into(), "pointer.scroll-right".into());
        let mut tracker = navi_tracker_from(config);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_RIGHT, 1)),
            vec![GamepadEvent::PointerScroll {
                steps: 0.0,
                horizontal: 1.0
            }]
        );
        let held = tick_dt(&mut tracker, 60);
        assert!(
            matches!(held.as_slice(), [GamepadEvent::PointerScroll { steps, horizontal }]
                if *steps == 0.0 && *horizontal > 0.1),
            "{held:?}"
        );
    }

    #[test]
    fn scroll_release_stops_and_flushes_remainder() {
        let mut tracker = tracker_with(PointerSource::Auto, PointerSource::Dpad);
        tracker.update(&key(KeyCode::BTN_DPAD_DOWN, 1));
        assert!(scroll_steps(&tick_dt(&mut tracker, 60)).abs() > 0.1);
        tracker.update(&key(KeyCode::BTN_DPAD_DOWN, 0));
        assert!(tick_dt(&mut tracker, 60).is_empty());

        // A remainder that was never large enough to emit flushes exactly once.
        tracker.scroll_remainder = 0.02;
        assert_eq!(
            tick_dt(&mut tracker, 60),
            vec![GamepadEvent::PointerScroll {
                steps: 0.02,
                horizontal: 0.0
            }]
        );
        assert!(tick_dt(&mut tracker, 60).is_empty());
    }

    #[test]
    fn invert_x_flips_pointer_and_horizontal_scroll() {
        let tick = |invert: bool| {
            let mut config = GamepadConfig::default();
            config.navi.pointer.source = PointerSource::Stick;
            config.navi.pointer.scroll_source = PointerSource::Stick;
            config.navi.pointer.invert_x = invert;
            config.navi.pointer.scroll_invert_x = invert;
            let mut tracker = navi_tracker_from(config);
            tracker.update(&abs(AbsoluteAxisCode::ABS_X, 22938)); // pointer right
            tracker.update(&abs(AbsoluteAxisCode::ABS_RX, 22938)); // scroll right
            let events = tick_dt(&mut tracker, 60);
            let horizontal = events
                .iter()
                .find_map(|event| match event {
                    GamepadEvent::PointerScroll { horizontal, .. } => Some(*horizontal),
                    _ => None,
                })
                .expect("horizontal scroll");
            (pointer_dx(&events), horizontal, scroll_steps(&events))
        };
        let (dx, horizontal, vertical) = tick(false);
        assert!(dx > 0.1 && horizontal > 0.01, "{dx} {horizontal}");
        assert!(
            vertical.abs() < 1e-6,
            "a sideways push must not scroll vertically"
        );
        let (inverted_dx, inverted_horizontal, _) = tick(true);
        assert!((inverted_dx + dx).abs() < 1e-3);
        assert!((inverted_horizontal + horizontal).abs() < 1e-3);
    }

    #[test]
    fn scroll_curve_linear_default_is_unchanged() {
        for deadzone in [0.0_f32, 0.2, 0.5] {
            let mut config = GamepadConfig::default();
            config.navi.pointer.scroll_source = PointerSource::Stick;
            config.navi.pointer.scroll_deadzone = deadzone;
            config.navi.pointer.scroll_curve = 1.0;
            let mut tracker = navi_tracker_from(config);
            tracker.update(&abs(AbsoluteAxisCode::ABS_RY, 22938)); // 0.7
            let speed = GamepadConfig::default().navi.pointer.scroll_speed;
            let expected = apply_deadzone(0.7, deadzone) * speed * 0.05;
            assert!(
                (scroll_steps(&tick_dt(&mut tracker, 60)) - expected).abs()
                    < 1e-3 * expected.max(1.0),
                "deadzone {deadzone}"
            );
        }
    }

    #[test]
    fn scroll_curve_shapes_deadzoned_axis() {
        let tick_with_curve = |curve: f32| {
            let mut config = GamepadConfig::default();
            config.navi.pointer.scroll_source = PointerSource::Stick;
            config.navi.pointer.scroll_deadzone = 0.2;
            config.navi.pointer.scroll_curve = curve;
            let mut tracker = navi_tracker_from(config);
            tracker.update(&abs(AbsoluteAxisCode::ABS_RY, 19661)); // 0.6
            scroll_steps(&tick_dt(&mut tracker, 60))
        };
        let linear = tick_with_curve(1.0);
        let squared = tick_with_curve(2.0);
        let base = 0.5 * GamepadConfig::default().navi.pointer.scroll_speed * 0.05;
        assert!((linear - base).abs() < 1e-3 * base, "{linear}");
        assert!((squared - base / 2.0).abs() < 1e-3 * base, "{squared}");
    }

    #[test]
    fn scroll_socd_uses_scroll_trigger_deadzone_independently_of_pointer() {
        // Case 1: scroll_trigger_deadzone (0.05) < trigger_deadzone (0.40).
        // A 0.25 RT pull is inside pointer deadzone but above scroll deadzone.
        let mut config = GamepadConfig::default();
        config.navi.pointer.accel.smoothing_ms = 0.0;
        config.navi.pointer.scroll_accel.smoothing_ms = 0.0;
        config.navi.pointer.trigger_deadzone = 0.40;
        config.navi.pointer.scroll_trigger_deadzone = 0.05;
        let mut tracker = navi_tracker_from(config);
        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 32767));
        tracker.update(&abs(AbsoluteAxisCode::ABS_RY, 32767));
        tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 64)); // ~0.251
        tick_dt(&mut tracker, 20);
        assert!(
            (tracker.pointer_accel.multiplier - 1.0).abs() < 1e-5,
            "pointer should stay unboosted below its deadzone: {}",
            tracker.pointer_accel.multiplier
        );
        assert!(
            tracker.scroll_accel.multiplier > 1.05,
            "scroll should boost above its own deadzone: {}",
            tracker.scroll_accel.multiplier
        );

        // Case 2: scroll_trigger_deadzone (0.40) > trigger_deadzone (0.05) under Cancel SOCD.
        // LT at 0.20 cancels pointer against RT at 0.80, but must NOT cancel scroll.
        let mut cancel_cfg = GamepadConfig::default();
        cancel_cfg.navi.pointer.accel.smoothing_ms = 0.0;
        cancel_cfg.navi.pointer.scroll_accel.smoothing_ms = 0.0;
        cancel_cfg.navi.pointer.trigger_deadzone = 0.05;
        cancel_cfg.navi.pointer.scroll_trigger_deadzone = 0.40;
        cancel_cfg.navi.pointer.speed_socd = SpeedSocd::Cancel;
        let mut cancel_tracker = navi_tracker_from(cancel_cfg);
        cancel_tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 51)); // ~0.20
        cancel_tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 204)); // ~0.80
        tick_dt(&mut cancel_tracker, 20);
        assert!(
            (cancel_tracker.pointer_accel.multiplier - 1.0).abs() < 1e-5,
            "pointer should cancel when both triggers exceed pointer deadzone: {}",
            cancel_tracker.pointer_accel.multiplier
        );
        assert!(
            cancel_tracker.scroll_accel.multiplier > 1.2,
            "sub-deadzone LT must not cancel scroll RT: {}",
            cancel_tracker.scroll_accel.multiplier
        );

        // Case 3: independent First/Last tracking across differing deadzones.
        let mut first_cfg = GamepadConfig::default();
        first_cfg.navi.pointer.trigger_deadzone = 0.05;
        first_cfg.navi.pointer.scroll_trigger_deadzone = 0.40;
        first_cfg.navi.pointer.speed_socd = SpeedSocd::First;
        let mut first_tracker = navi_tracker_from(first_cfg);
        // LT crosses 0.05 first (0.20), then RT crosses 0.40 first (0.80), then LT crosses 0.40 (0.80).
        first_tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 51));
        first_tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 204));
        first_tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 204));
        let (p_lt, p_rt) = first_tracker.speed_socd_inputs(0.8, 0.8);
        let (s_lt, s_rt) = first_tracker.scroll_speed_socd_inputs(0.8, 0.8);
        assert_eq!((p_lt, p_rt), (0.8, 0.0), "pointer saw LT cross 0.05 first");
        assert_eq!((s_lt, s_rt), (0.0, 0.8), "scroll saw RT cross 0.40 first");
    }

    #[test]
    fn deferred_move_and_scroll_bindings_do_not_fire_on_tick_during_chords() {
        let mut config = GamepadConfig::default();
        config.navi.pointer.source = PointerSource::Auto;
        config.navi.pointer.scroll_source = PointerSource::Auto;
        config
            .navi
            .bindings
            .insert("BTN_TL".into(), "pointer.move-up".into());
        config
            .navi
            .bindings
            .insert("BTN_TR".into(), "pointer.scroll-down".into());
        config
            .navi
            .bindings
            .insert("BTN_DPAD_UP".into(), "pointer.move-up".into());
        config
            .navi
            .bindings
            .insert("BTN_DPAD_DOWN".into(), "pointer.scroll-down".into());
        let mut tracker = navi_tracker_from(config);

        // Holding deferred modset activator BTN_TL (bound to Move) must not move
        // the pointer on tick before or after a chord marks it used.
        assert!(tracker.update(&key(KeyCode::BTN_TL, 1)).is_empty());
        assert!(tick_dt(&mut tracker, 30).is_empty());
        // Chord action marks BTN_TL as used.
        let _ = tracker.update(&key(KeyCode::BTN_SOUTH, 1));
        let _ = tracker.update(&key(KeyCode::BTN_SOUTH, 0));
        assert!(tick_dt(&mut tracker, 30).is_empty());
        assert!(tracker.update(&key(KeyCode::BTN_TL, 0)).is_empty());

        // Holding activator BTN_TR (Base Scroll left by an older config):
        // no scroll on tick, and none on an unused release.
        assert!(tracker.update(&key(KeyCode::BTN_TR, 1)).is_empty());
        assert!(tick_dt(&mut tracker, 60).is_empty());
        assert!(tracker.update(&key(KeyCode::BTN_TR, 0)).is_empty());

        // Used deferred scroll chord emits zero scroll on tick and zero on release.
        assert!(tracker.update(&key(KeyCode::BTN_TR, 1)).is_empty());
        let _ = tracker.update(&key(KeyCode::BTN_SOUTH, 1));
        let _ = tracker.update(&key(KeyCode::BTN_SOUTH, 0));
        assert!(tick_dt(&mut tracker, 60).is_empty());
        assert!(tracker.update(&key(KeyCode::BTN_TR, 0)).is_empty());

        // Ordinary non-deferred Move and Scroll bindings still hold continuously on tick.
        assert!(tracker.update(&key(KeyCode::BTN_DPAD_UP, 1)).is_empty());
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_DOWN, 1)),
            vec![GamepadEvent::PointerScroll {
                steps: 1.0,
                horizontal: 0.0,
            }]
        );
        let held = tick_dt(&mut tracker, 60);
        assert!(
            held.iter()
                .any(|e| matches!(e, GamepadEvent::PointerMotion { dy, .. } if *dy < 0.0)),
            "ordinary held Move keeps running: {held:?}"
        );
        assert!(
            scroll_steps(&held) > 0.1,
            "ordinary held Scroll keeps running: {held:?}"
        );
    }

    #[test]
    fn dpad_hat_axes_drive_button_pedals_with_same_parity_as_keys() {
        let mut config = GamepadConfig::default();
        config.navi.pointer.accel.smoothing_ms = 0.0;
        config.navi.pointer.accel.decel_floor = 0.0;
        config.navi.pointer.decel_axis = "BTN_DPAD_LEFT".into();
        config.navi.pointer.accel_axis = "BTN_DPAD_RIGHT".into();
        let mut tracker = navi_tracker_from(config);
        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 32767));
        let base = pointer_dx(&tick_dt(&mut tracker, 8));
        assert!(base > 0.0);

        // Hat left engages brake -> stops pointer.
        tracker.update(&abs(AbsoluteAxisCode::ABS_HAT0X, -1));
        assert!(
            tick_dt(&mut tracker, 8).is_empty(),
            "ABS_HAT0X = -1 must engage BTN_DPAD_LEFT brake pedal"
        );

        // Direct reversal on hat axis releases brake and engages boost.
        tracker.update(&abs(AbsoluteAxisCode::ABS_HAT0X, 1));
        assert!(
            pointer_dx(&tick_dt(&mut tracker, 8)) > base,
            "ABS_HAT0X = 1 must engage BTN_DPAD_RIGHT accel pedal"
        );

        // Neutral releases boost and restores base speed.
        tracker.update(&abs(AbsoluteAxisCode::ABS_HAT0X, 0));
        assert!((pointer_dx(&tick_dt(&mut tracker, 8)) - base).abs() < 1e-3);

        // Hybrid pad emitting both hat and key keeps brake active until both release.
        tracker.update(&abs(AbsoluteAxisCode::ABS_HAT0X, -1));
        tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 1));
        tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 0));
        assert!(
            tick_dt(&mut tracker, 8).is_empty(),
            "hat still held must keep pedal active after key release"
        );
        tracker.update(&abs(AbsoluteAxisCode::ABS_HAT0X, 0));
        assert!((pointer_dx(&tick_dt(&mut tracker, 8)) - base).abs() < 1e-3);
    }
}

#[cfg(test)]
#[path = "navi_xhb_tests.rs"]
mod xhb_tests;

#[cfg(test)]
#[path = "navi_modset_boundary_tests.rs"]
mod modset_boundary_tests;

#[cfg(test)]
#[path = "navi_audit_tests.rs"]
mod audit_tests;
