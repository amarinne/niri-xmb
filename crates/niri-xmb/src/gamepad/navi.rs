//! Navi mode: pointer/scroll sticks, triggers, layers, and keyboard actions.

use super::GamepadEvent;
use super::hat::{HatAxis, dpad_code, dpad_index, hat_direction};
use crate::config::{
    GamepadConfig, GamepadMode, GamepadNaviConfig, GamepadPointerAccelConfig, GamepadPointerStick,
    GamepadTriggerPoint, NaviAction, PointerButton, SpeedSocd, gamepad_axis_code,
    gamepad_button_code, parse_navi_action,
};
use anyhow::Result;
use evdev::{AbsoluteAxisCode, EventType, InputEvent};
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
    stick_left: bool,
    deadzone: f32,
    curve: f32,
    speed: f32,
    max_step: f32,
    invert_y: bool,
    scroll_left: bool,
    scroll_deadzone: f32,
    scroll_speed: f32,
    scroll_invert_y: bool,
    trigger_deadzone: f32,
    trigger_curve: f32,
    trigger_points: Vec<GamepadTriggerPoint>,
    speed_socd: SpeedSocd,
    accel: AccelRuntime,
    scroll_accel: AccelRuntime,
}

#[derive(Debug, Clone)]
pub(super) struct LayerRuntime {
    hold_buttons: HashSet<u16>,
    hold_axes: HashMap<u16, f32>,
    bindings: HashMap<u16, NaviAction>,
}

#[derive(Debug, Clone)]
pub(super) struct NaviRuntime {
    pub(super) mode_toggle: HashSet<u16>,
    pub(super) default_mode: GamepadMode,
    pub(super) grab_in_navi: bool,
    pub(super) reset_on_disconnect: bool,
    pub(super) pointer: PointerRuntime,
    pub(super) bindings: HashMap<u16, NaviAction>,
    pub(super) layers: Vec<LayerRuntime>,
}

impl NaviRuntime {
    pub(super) fn from_config(config: &GamepadConfig) -> Result<Self> {
        let navi: &GamepadNaviConfig = &config.navi;
        let pointer = &navi.pointer;
        Ok(Self {
            mode_toggle: config.mode_toggle_codes()?,
            default_mode: config.mode.default,
            grab_in_navi: config.mode.grab_in_navi,
            reset_on_disconnect: config.mode.reset_on_disconnect,
            pointer: PointerRuntime {
                enabled: pointer.enabled,
                scroll_enabled: pointer.scroll_enabled,
                stick_left: pointer.stick == GamepadPointerStick::Left,
                deadzone: pointer.deadzone,
                curve: pointer.curve,
                speed: pointer.speed,
                max_step: pointer.max_step,
                invert_y: pointer.invert_y,
                scroll_left: pointer.scroll_stick == GamepadPointerStick::Left,
                scroll_deadzone: pointer.scroll_deadzone,
                scroll_speed: pointer.scroll_speed,
                scroll_invert_y: pointer.scroll_invert_y,
                trigger_deadzone: pointer.trigger_deadzone,
                trigger_curve: pointer.trigger_curve,
                trigger_points: pointer.trigger_points.clone(),
                speed_socd: pointer.speed_socd,
                accel: AccelRuntime::from_config(&pointer.accel),
                scroll_accel: AccelRuntime::from_config(&pointer.scroll_accel),
            },
            bindings: navi_action_map(&navi.bindings)?,
            layers: navi
                .layers
                .values()
                .map(|layer| {
                    let mut hold_buttons = HashSet::new();
                    for button in &layer.hold {
                        hold_buttons.insert(gamepad_button_code(button)?);
                    }
                    let mut hold_axes = HashMap::new();
                    for axis in &layer.hold_axes {
                        hold_axes.insert(gamepad_axis_code(&axis.axis)?, axis.threshold);
                    }
                    Ok(LayerRuntime {
                        hold_buttons,
                        hold_axes,
                        bindings: navi_action_map(&layer.bindings)?,
                    })
                })
                .collect::<Result<Vec<_>>>()?,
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

pub(super) fn is_trigger_axis(code: u16) -> bool {
    code == AbsoluteAxisCode::ABS_Z.0 || code == AbsoluteAxisCode::ABS_RZ.0
}

pub(super) fn is_hat_axis(code: u16) -> bool {
    code == AbsoluteAxisCode::ABS_HAT0X.0 || code == AbsoluteAxisCode::ABS_HAT0Y.0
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

    fn step(&mut self, lt: f32, rt: f32, deadzone: f32, curve: f32, dt: f32) -> f32 {
        let target = if self.config.enabled {
            let lt = shape_trigger(lt, deadzone, curve, &self.points);
            let rt = shape_trigger(rt, deadzone, curve, &self.points);
            self.config.decel_floor.powf(lt) * self.config.boost_cap.powf(rt)
        } else {
            1.0
        };
        if self.config.smoothing_secs <= 0.0 {
            self.multiplier = target;
        } else {
            let alpha = 1.0 - (-dt / self.config.smoothing_secs).exp();
            self.multiplier += (target - self.multiplier) * alpha;
        }
        self.multiplier
    }
}

fn shape_trigger(value: f32, deadzone: f32, curve: f32, points: &[GamepadTriggerPoint]) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= deadzone {
        return 0.0;
    }
    if points.is_empty() {
        let normalized = ((value - deadzone) / (1.0 - deadzone).max(0.001)).clamp(0.0, 1.0);
        return normalized.powf(curve.max(0.05));
    }
    let mut previous_pull = deadzone;
    let mut previous_output = 0.0_f32;
    for point in points {
        if value <= point.pull {
            let span = (point.pull - previous_pull).max(0.001);
            let t = ((value - previous_pull) / span).clamp(0.0, 1.0);
            return previous_output + (point.output - previous_output) * t;
        }
        previous_pull = point.pull;
        previous_output = point.output;
    }
    let span = (1.0 - previous_pull).max(0.001);
    previous_output + (1.0 - previous_output) * ((value - previous_pull) / span).clamp(0.0, 1.0)
}

pub(super) struct NaviTracker {
    navi: Arc<NaviRuntime>,
    ranges: HashMap<u16, (i32, i32)>,
    pressed: HashSet<u16>,
    pointer_hold: HashMap<u16, PointerButton>,
    keyboard_hold: HashMap<u16, u16>,
    axes: HashMap<u16, f32>,
    hat_x: i32,
    hat_y: i32,
    hat_active: [bool; 4],
    key_down: [bool; 4],
    last_speed_side: Option<SpeedSide>,
    first_speed_side: Option<SpeedSide>,
    last_tick: Instant,
    scroll_remainder: f32,
    pointer_accel: TriggerAccel,
    scroll_accel: TriggerAccel,
}

impl NaviTracker {
    pub(super) fn new(navi: Arc<NaviRuntime>, ranges: HashMap<u16, (i32, i32)>) -> Self {
        let pointer_accel =
            TriggerAccel::new(navi.pointer.accel, navi.pointer.trigger_points.clone());
        let scroll_accel = TriggerAccel::new(
            navi.pointer.scroll_accel,
            navi.pointer.trigger_points.clone(),
        );
        Self {
            navi,
            ranges,
            pressed: HashSet::new(),
            pointer_hold: HashMap::new(),
            keyboard_hold: HashMap::new(),
            axes: HashMap::new(),
            hat_x: 0,
            hat_y: 0,
            hat_active: [false; 4],
            key_down: [false; 4],
            last_speed_side: None,
            first_speed_side: None,
            last_tick: Instant::now(),
            scroll_remainder: 0.0,
            pointer_accel,
            scroll_accel,
        }
    }

    pub(super) fn reset(&mut self) -> Vec<GamepadEvent> {
        let released = self
            .keyboard_hold
            .drain()
            .map(|(_, code)| GamepadEvent::Keyboard {
                code,
                pressed: false,
            })
            .collect();
        self.pressed.clear();
        self.pointer_hold.clear();
        self.hat_x = 0;
        self.hat_y = 0;
        self.hat_active = [false; 4];
        self.key_down = [false; 4];
        self.axes.clear();
        self.last_tick = Instant::now();
        self.scroll_remainder = 0.0;
        self.pointer_accel.reset();
        self.scroll_accel.reset();
        self.last_speed_side = None;
        self.first_speed_side = None;
        released
    }

    pub(super) fn update(&mut self, event: &InputEvent) -> Vec<GamepadEvent> {
        let mut events = Vec::new();
        match event.event_type() {
            EventType::KEY => self.key_event(event.code(), event.value(), &mut events),
            EventType::ABSOLUTE => self.absolute_event(event.code(), event.value(), &mut events),
            _ => {}
        }
        events
    }

    fn key_event(&mut self, code: u16, value: i32, events: &mut Vec<GamepadEvent>) {
        if let Some(index) = dpad_index(code) {
            match value {
                1 if !self.key_down[index] => {
                    self.key_down[index] = true;
                    if !self.hat_active[index]
                        && let Some(event) = self.button_event(code, true)
                    {
                        events.push(event);
                    }
                }
                0 if self.key_down[index] => {
                    self.key_down[index] = false;
                    if !self.hat_active[index]
                        && let Some(event) = self.button_event(code, false)
                    {
                        events.push(event);
                    }
                }
                _ => {}
            }
            return;
        }

        match value {
            1 if self.pressed.insert(code) => {
                if let Some(event) = self.action_event(code) {
                    events.push(event);
                }
            }
            0 if self.pressed.remove(&code) => {
                if let Some(button) = self.pointer_hold.remove(&code) {
                    events.push(GamepadEvent::PointerButton {
                        button: button.code(),
                        pressed: false,
                    });
                }
                if let Some(key) = self.keyboard_hold.remove(&code) {
                    events.push(GamepadEvent::Keyboard {
                        code: key,
                        pressed: false,
                    });
                }
            }
            _ => {}
        }
    }

    fn absolute_event(&mut self, code: u16, value: i32, events: &mut Vec<GamepadEvent>) {
        if code == AbsoluteAxisCode::ABS_HAT0X.0 {
            self.hat_event(HatAxis::X, value, events);
        } else if code == AbsoluteAxisCode::ABS_HAT0Y.0 {
            self.hat_event(HatAxis::Y, value, events);
        } else if code == AbsoluteAxisCode::ABS_Z.0 || code == AbsoluteAxisCode::ABS_RZ.0 {
            let (min, max) = self.ranges.get(&code).copied().unwrap_or((0, 255));
            let normalized = normalize_unsigned(value, min, max);
            let deadzone = self.navi.pointer.trigger_deadzone;
            let previous = self.axes.get(&code).copied().unwrap_or(0.0);
            if normalized > deadzone && previous <= deadzone {
                let side = if code == AbsoluteAxisCode::ABS_Z.0 {
                    SpeedSide::Left
                } else {
                    SpeedSide::Right
                };
                self.last_speed_side = Some(side);
                self.first_speed_side.get_or_insert(side);
            }
            self.axes.insert(code, normalized);
        } else if code == AbsoluteAxisCode::ABS_X.0
            || code == AbsoluteAxisCode::ABS_Y.0
            || code == AbsoluteAxisCode::ABS_RX.0
            || code == AbsoluteAxisCode::ABS_RY.0
        {
            let (min, max) = self.ranges.get(&code).copied().unwrap_or((-32768, 32767));
            self.axes.insert(code, normalize_signed(value, min, max));
        }
    }

    fn hat_event(&mut self, axis: HatAxis, value: i32, events: &mut Vec<GamepadEvent>) {
        let old = match axis {
            HatAxis::X => self.hat_x,
            HatAxis::Y => self.hat_y,
        };
        let new = value.signum();
        if new == old {
            return;
        }
        if let Some(index) = hat_direction(axis, old)
            && self.hat_active[index]
        {
            self.hat_active[index] = false;
            // If the corresponding key is still held, it takes ownership and
            // its release will emit the button-up.
            if !self.key_down[index]
                && let Some(event) = self.button_event(dpad_code(index), false)
            {
                events.push(event);
            }
        }
        match axis {
            HatAxis::X => self.hat_x = new,
            HatAxis::Y => self.hat_y = new,
        }
        let Some(index) = hat_direction(axis, new) else {
            return;
        };
        self.hat_active[index] = true;
        if !self.key_down[index]
            && let Some(event) = self.button_event(dpad_code(index), true)
        {
            events.push(event);
        }
    }

    fn button_event(&mut self, code: u16, pressed: bool) -> Option<GamepadEvent> {
        if pressed {
            if !self.pressed.insert(code) {
                return None;
            }
            let action = self.action_for(code)?;
            match action {
                NaviAction::Pointer(button) => {
                    self.pointer_hold.insert(code, button);
                    Some(GamepadEvent::PointerButton {
                        button: button.code(),
                        pressed: true,
                    })
                }
                NaviAction::Scroll(direction) => Some(GamepadEvent::PointerScroll {
                    steps: direction as f32,
                }),
                // Directional button movement is generated by `tick` while
                // the button remains in `pressed`, just like stick motion.
                // A single fixed jump here made a held D-pad unusable.
                NaviAction::Move(..) => None,
                NaviAction::Niri(action) => Some(GamepadEvent::Navi(NaviAction::Niri(action))),
                NaviAction::XmbOpen => Some(GamepadEvent::Navi(NaviAction::XmbOpen)),
                NaviAction::Key(key_code) => {
                    self.keyboard_hold.insert(code, key_code);
                    Some(GamepadEvent::Keyboard {
                        code: key_code,
                        pressed: true,
                    })
                }
            }
        } else {
            self.pressed.remove(&code);
            self.pointer_hold
                .remove(&code)
                .map(|button| GamepadEvent::PointerButton {
                    button: button.code(),
                    pressed: false,
                })
                .or_else(|| {
                    self.keyboard_hold
                        .remove(&code)
                        .map(|key| GamepadEvent::Keyboard {
                            code: key,
                            pressed: false,
                        })
                })
        }
    }

    fn action_event(&mut self, code: u16) -> Option<GamepadEvent> {
        let action = self.action_for(code)?;
        match action {
            NaviAction::Pointer(button) => {
                self.pointer_hold.insert(code, button);
                Some(GamepadEvent::PointerButton {
                    button: button.code(),
                    pressed: true,
                })
            }
            NaviAction::Scroll(direction) => Some(GamepadEvent::PointerScroll {
                steps: direction as f32,
            }),
            // Directional button movement is generated by `tick` while the
            // button remains held; see the matching branch in `button_event`.
            NaviAction::Move(..) => None,
            NaviAction::Niri(action) => Some(GamepadEvent::Navi(NaviAction::Niri(action))),
            NaviAction::XmbOpen => Some(GamepadEvent::Navi(NaviAction::XmbOpen)),
            NaviAction::Key(key) => {
                self.keyboard_hold.insert(code, key);
                Some(GamepadEvent::Keyboard {
                    code: key,
                    pressed: true,
                })
            }
        }
    }

    fn action_for(&self, code: u16) -> Option<NaviAction> {
        self.active_layer()
            .and_then(|layer| layer.bindings.get(&code).copied())
            .or_else(|| self.navi.bindings.get(&code).copied())
    }

    fn active_layer(&self) -> Option<&LayerRuntime> {
        self.navi.layers.iter().find(|layer| {
            layer
                .hold_buttons
                .iter()
                .all(|code| self.pressed.contains(code))
                && layer.hold_axes.iter().all(|(code, threshold)| {
                    self.axes.get(code).is_some_and(|value| value >= threshold)
                })
        })
    }

    fn speed_socd_inputs(&mut self, lt: f32, rt: f32) -> (f32, f32) {
        let deadzone = self.navi.pointer.trigger_deadzone;
        let lt_active = lt > deadzone;
        let rt_active = rt > deadzone;
        if !lt_active && !rt_active {
            self.last_speed_side = None;
            self.first_speed_side = None;
            return (0.0, 0.0);
        }
        if lt_active != rt_active {
            let side = if lt_active {
                SpeedSide::Left
            } else {
                SpeedSide::Right
            };
            self.last_speed_side = Some(side);
            self.first_speed_side = Some(side);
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
        let last = self
            .last_speed_side
            .filter(|side| active(*side))
            .unwrap_or(fallback);
        let first = self
            .first_speed_side
            .filter(|side| active(*side))
            .unwrap_or(last);
        self.last_speed_side = Some(last);
        self.first_speed_side = Some(first);

        match self.navi.pointer.speed_socd {
            SpeedSocd::Last => selected_inputs(last, lt, rt),
            SpeedSocd::First => selected_inputs(first, lt, rt),
            SpeedSocd::Cancel => (0.0, 0.0),
            SpeedSocd::Multiply => (lt, rt),
            SpeedSocd::PrioDecel => (lt, 0.0),
            SpeedSocd::PrioAccel => (0.0, rt),
        }
    }

    pub(super) fn tick(&mut self) -> Vec<GamepadEvent> {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_tick)
            .as_secs_f32()
            .min(0.05);
        if dt < NAVI_TICK.as_secs_f32() * 0.5 {
            return Vec::new();
        }
        self.last_tick = now;
        if !self.navi.pointer.enabled {
            return Vec::new();
        }

        let mut events = Vec::with_capacity(2);
        let lt = self
            .axes
            .get(&AbsoluteAxisCode::ABS_Z.0)
            .copied()
            .unwrap_or(0.0);
        let rt = self
            .axes
            .get(&AbsoluteAxisCode::ABS_RZ.0)
            .copied()
            .unwrap_or(0.0);
        let trigger_deadzone = self.navi.pointer.trigger_deadzone;
        let trigger_curve = self.navi.pointer.trigger_curve;
        let (lt, rt) = self.speed_socd_inputs(lt, rt);
        let pointer_multiplier =
            self.pointer_accel
                .step(lt, rt, trigger_deadzone, trigger_curve, dt);

        let (stick_x, stick_y) = if self.navi.pointer.stick_left {
            self.stick(AbsoluteAxisCode::ABS_X, AbsoluteAxisCode::ABS_Y)
        } else {
            self.stick(AbsoluteAxisCode::ABS_RX, AbsoluteAxisCode::ABS_RY)
        };
        let (stick_x, stick_y) =
            apply_radial_deadzone(stick_x, stick_y, self.navi.pointer.deadzone);
        let mut x = shape(stick_x, self.navi.pointer.curve);
        let mut y = shape(stick_y, self.navi.pointer.curve);

        // Button bindings share the stick's time-based motion path. Keeping
        // the direction in `pressed` makes a press start motion and release
        // stop it without synthetic key repeats.
        let (button_x, button_y) = self
            .pressed
            .iter()
            .filter_map(|code| match self.action_for(*code) {
                Some(NaviAction::Move(dx, dy)) => Some((dx, dy)),
                _ => None,
            })
            .fold((0_i16, 0_i16), |(x, y), (dx, dy)| {
                (x.saturating_add(dx), y.saturating_add(dy))
            });
        x = (x + f32::from(button_x)).clamp(-1.0, 1.0);
        y = (y + f32::from(button_y)).clamp(-1.0, 1.0);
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
        if dx.abs() > 0.01 || dy.abs() > 0.01 {
            events.push(GamepadEvent::PointerMotion { dx, dy });
        }

        if self.navi.pointer.scroll_enabled {
            let (_scroll_x, mut scroll_y) = if self.navi.pointer.scroll_left {
                self.stick(AbsoluteAxisCode::ABS_X, AbsoluteAxisCode::ABS_Y)
            } else {
                self.stick(AbsoluteAxisCode::ABS_RX, AbsoluteAxisCode::ABS_RY)
            };
            if self.navi.pointer.scroll_invert_y {
                scroll_y = -scroll_y;
            }
            let scroll = apply_deadzone(scroll_y, self.navi.pointer.scroll_deadzone);
            let scroll_multiplier =
                self.scroll_accel
                    .step(lt, rt, trigger_deadzone, trigger_curve, dt);
            self.scroll_remainder +=
                scroll * self.navi.pointer.scroll_speed * scroll_multiplier * dt;
            if self.scroll_remainder.abs() >= 0.01 {
                events.push(GamepadEvent::PointerScroll {
                    steps: self.scroll_remainder,
                });
                self.scroll_remainder = 0.0;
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

fn shape(value: f32, curve: f32) -> f32 {
    value.signum() * value.abs().powf(curve.max(0.05))
}

fn clamp_step(value: f32, max_step: f32) -> f32 {
    if max_step <= 0.0 {
        0.0
    } else {
        value.clamp(-max_step, max_step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad::test_support::{
        abs, key, navi_tracker, navi_tracker_with_button_motion, navi_tracker_with_socd,
    };
    use evdev::KeyCode;

    #[test]
    fn navi_base_maps_clicks_and_xmb_open() {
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
            vec![GamepadEvent::Navi(NaviAction::XmbOpen)]
        );
    }

    #[test]
    fn navi_layers_resolve_dpad_and_trigger_holds() {
        let mut tracker = navi_tracker();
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
        tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_RIGHT, 1)),
            vec![GamepadEvent::Navi(NaviAction::Niri(
                crate::config::NaviNiriAction::FocusMonitorNext
            ))]
        );
    }

    #[test]
    fn navi_hat_dpad_uses_the_same_layers() {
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
        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 0));
        tracker.last_tick = Instant::now() - Duration::from_millis(20);
        assert!(tracker.tick().is_empty());

        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 32767));
        tracker.last_tick = Instant::now() - Duration::from_millis(20);
        let events = tracker.tick();
        assert!(matches!(
            events.as_slice(),
            [GamepadEvent::PointerMotion { dx, .. }] if *dx > 0.0
        ));
    }

    #[test]
    fn held_button_motion_repeats_on_ticks_and_stops_on_release() {
        let mut tracker = navi_tracker_with_button_motion();
        assert!(tracker.update(&key(KeyCode::BTN_DPAD_UP, 1)).is_empty());

        tracker.last_tick = Instant::now() - Duration::from_millis(20);
        let first = tracker.tick();
        assert!(matches!(
            first.as_slice(),
            [GamepadEvent::PointerMotion { dx, dy }]
                if dx.abs() < 0.01 && *dy < 0.0
        ));

        tracker.last_tick = Instant::now() - Duration::from_millis(20);
        assert!(matches!(
            tracker.tick().as_slice(),
            [GamepadEvent::PointerMotion { dy, .. }] if *dy < 0.0
        ));

        assert!(tracker.update(&key(KeyCode::BTN_DPAD_UP, 0)).is_empty());
        tracker.last_tick = Instant::now() - Duration::from_millis(20);
        assert!(tracker.tick().is_empty());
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
        assert!((accel.step(0.0, 0.0, 0.08, 1.0, 0.008) - 1.0).abs() < 1e-5);
        assert!((accel.step(1.0, 0.0, 0.08, 1.0, 0.008) - 0.30).abs() < 1e-5);
        assert!((accel.step(0.0, 1.0, 0.08, 1.0, 0.008) - 2.50).abs() < 1e-5);
        assert!((accel.step(1.0, 1.0, 0.08, 1.0, 0.008) - 0.75).abs() < 1e-5);
        assert!((accel.step(0.08, 0.0, 0.08, 1.0, 0.008) - 1.0).abs() < 1e-5);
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
        assert!((shape_trigger(0.08, 0.08, 1.0, &points) - 0.0).abs() < 1e-6);
        assert!((shape_trigger(0.25, 0.08, 1.0, &points) - 0.10).abs() < 1e-6);
        assert!((shape_trigger(0.50, 0.08, 1.0, &points) - 0.30).abs() < 1e-6);
        assert!((shape_trigger(0.75, 0.08, 1.0, &points) - 0.70).abs() < 1e-6);
        assert!((shape_trigger(1.0, 0.08, 1.0, &points) - 1.0).abs() < 1e-6);
        assert!((shape_trigger(0.50, 0.08, 3.0, &[]) - (0.42_f32 / 0.92).powf(3.0)).abs() < 1e-6);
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
        let first = accel.step(0.0, 1.0, 0.08, 1.0, 0.09);
        assert!(first > 1.0 && first < 2.5);
        for _ in 0..20 {
            accel.step(0.0, 1.0, 0.08, 1.0, 0.09);
        }
        assert!((accel.step(0.0, 1.0, 0.08, 1.0, 0.09) - 2.5).abs() < 0.01);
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

        tracker.last_tick = Instant::now() - Duration::from_millis(8);
        let base = tracker.tick();
        let base_dx = match base.as_slice() {
            [GamepadEvent::PointerMotion { dx, .. }] => *dx,
            _ => panic!("expected pointer motion: {base:?}"),
        };

        tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
        tracker.last_tick = Instant::now() - Duration::from_millis(8);
        let boosted = tracker.tick();
        let boosted_dx = match boosted.as_slice() {
            [GamepadEvent::PointerMotion { dx, .. }] => *dx,
            _ => panic!("expected boosted pointer motion: {boosted:?}"),
        };
        assert!(boosted_dx > base_dx);

        tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 0));
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
        tracker.last_tick = Instant::now() - Duration::from_millis(8);
        let slowed = tracker.tick();
        let slowed_dx = match slowed.as_slice() {
            [GamepadEvent::PointerMotion { dx, .. }] => *dx,
            _ => panic!("expected slowed pointer motion: {slowed:?}"),
        };
        assert!(slowed_dx < base_dx);
    }
}
