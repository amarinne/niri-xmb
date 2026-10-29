//! Game mode: button bindings, D-pad/hat deduplication, and the open combo.

use super::hat::{HatAxis, dpad_code, dpad_index, hat_direction};
use crate::config::GamepadAction;
use evdev::{AbsoluteAxisCode, EventType, InputEvent};
use std::collections::{HashMap, HashSet};

/// Translate key, hat, and open-combo events into one action while
/// suppressing duplicate reports when a device exposes both `BTN_DPAD_*` and
/// `ABS_HAT0*`.
#[derive(Debug, Default)]
pub(super) struct HatTracker {
    hat_x: i32,
    hat_y: i32,
    /// A direction whose hat transition already dispatched an action.
    hat_active: [bool; 4],
    /// A bound `BTN_DPAD_*` key currently owns this direction.
    dpad_down: [bool; 4],
    /// Configured simultaneous codes; empty disables the open combo.
    combo_codes: HashSet<u16>,
    /// Combo codes currently held down.
    combo_down: HashSet<u16>,
    /// The current completion already emitted Open.
    combo_fired: bool,
}

impl HatTracker {
    pub(super) fn new(combo_codes: HashSet<u16>) -> Self {
        Self {
            combo_codes,
            ..Self::default()
        }
    }

    pub(super) fn update(
        &mut self,
        event: &InputEvent,
        bindings: &HashMap<u16, GamepadAction>,
    ) -> Option<GamepadAction> {
        match event.event_type() {
            EventType::KEY => {
                let completed = self.combo_event(event.code(), event.value());
                let action = self.key_event(event.code(), event.value(), bindings);
                if completed {
                    Some(GamepadAction::Open)
                } else {
                    action
                }
            }
            EventType::ABSOLUTE => self.absolute_event(event.code(), event.value(), bindings),
            _ => None,
        }
    }

    /// Track simultaneous combo presses. Returns true only on the press that
    /// completes the combo; a release re-arms it for the next completion.
    fn combo_event(&mut self, code: u16, value: i32) -> bool {
        if !self.combo_codes.contains(&code) {
            return false;
        }
        match value {
            1 => {
                self.combo_down.insert(code);
                if !self.combo_fired && self.combo_down.len() == self.combo_codes.len() {
                    self.combo_fired = true;
                    return true;
                }
            }
            0 => {
                self.combo_down.remove(&code);
                self.combo_fired = false;
            }
            _ => {}
        }
        false
    }

    fn key_event(
        &mut self,
        code: u16,
        value: i32,
        bindings: &HashMap<u16, GamepadAction>,
    ) -> Option<GamepadAction> {
        if let Some(index) = dpad_index(code) {
            return match value {
                1 => {
                    let bound = bindings.contains_key(&code);
                    let duplicate = self.hat_active[index];
                    self.dpad_down[index] = bound;
                    if bound && !duplicate {
                        bindings.get(&code).copied()
                    } else {
                        None
                    }
                }
                0 => {
                    self.dpad_down[index] = false;
                    None
                }
                _ => None,
            };
        }
        if value == 1 {
            bindings.get(&code).copied()
        } else {
            None
        }
    }

    fn absolute_event(
        &mut self,
        code: u16,
        value: i32,
        bindings: &HashMap<u16, GamepadAction>,
    ) -> Option<GamepadAction> {
        let axis = if code == AbsoluteAxisCode::ABS_HAT0X.0 {
            HatAxis::X
        } else if code == AbsoluteAxisCode::ABS_HAT0Y.0 {
            HatAxis::Y
        } else {
            return None;
        };
        let old = match axis {
            HatAxis::X => self.hat_x,
            HatAxis::Y => self.hat_y,
        };
        let new = value.signum();
        if new == old {
            return None;
        }
        if let Some(index) = hat_direction(axis, old) {
            self.hat_active[index] = false;
        }
        match axis {
            HatAxis::X => self.hat_x = new,
            HatAxis::Y => self.hat_y = new,
        }
        let index = hat_direction(axis, new)?;
        let code = dpad_code(index);
        let bound = bindings.contains_key(&code);
        self.hat_active[index] = bound;
        if bound && !self.dpad_down[index] {
            bindings.get(&code).copied()
        } else {
            None
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct ComboTracker {
    codes: HashSet<u16>,
    down: HashSet<u16>,
    fired: bool,
}

impl ComboTracker {
    pub(super) fn new(codes: HashSet<u16>) -> Self {
        Self {
            codes,
            ..Self::default()
        }
    }

    /// Returns true on the press that completes the combo.
    pub(super) fn feed(&mut self, code: u16, value: i32) -> bool {
        if !self.codes.contains(&code) {
            return false;
        }
        match value {
            1 => {
                self.down.insert(code);
                if !self.fired && self.down.len() == self.codes.len() {
                    self.fired = true;
                    true
                } else {
                    false
                }
            }
            0 => {
                self.down.remove(&code);
                self.fired = false;
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GamepadPreset;
    use crate::gamepad::test_support::{combo_tracker, explicit_bindings, hat, key, preset_map};
    use evdev::KeyCode;

    #[test]
    fn only_key_presses_become_actions() {
        let map = explicit_bindings();
        let mut tracker = HatTracker::default();
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1), &map),
            Some(GamepadAction::Confirm)
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_SOUTH, 0), &map), None);
        assert_eq!(tracker.update(&key(KeyCode::BTN_SOUTH, 2), &map), None);
        assert_eq!(
            tracker.update(&InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 1), &map),
            None
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_EAST, 1), &map), None);
    }

    #[test]
    fn combo_requires_simultaneous_presses_and_fires_once() {
        let map = preset_map(GamepadPreset::Xbox);
        let mut tracker = combo_tracker(&[KeyCode::BTN_SELECT, KeyCode::BTN_START]);

        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SELECT, 1), &map),
            Some(GamepadAction::Back)
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_SELECT, 0), &map), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_START, 1), &map),
            Some(GamepadAction::Confirm)
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_START, 0), &map), None);

        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SELECT, 1), &map),
            Some(GamepadAction::Back)
        );
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_START, 1), &map),
            Some(GamepadAction::Open)
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_START, 2), &map), None);
    }

    #[test]
    fn combo_rearms_after_one_combo_button_releases() {
        let map = HashMap::new();
        let mut tracker = combo_tracker(&[KeyCode::BTN_SELECT, KeyCode::BTN_START]);

        assert_eq!(tracker.update(&key(KeyCode::BTN_SELECT, 1), &map), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_START, 1), &map),
            Some(GamepadAction::Open)
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_START, 0), &map), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_START, 1), &map),
            Some(GamepadAction::Open)
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_SELECT, 0), &map), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SELECT, 1), &map),
            Some(GamepadAction::Open)
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_SELECT, 1), &map), None);
    }

    #[test]
    fn combo_completion_replaces_that_buttons_action() {
        let map = preset_map(GamepadPreset::Xbox);
        let mut tracker = combo_tracker(&[KeyCode::BTN_SELECT, KeyCode::BTN_START]);

        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SELECT, 1), &map),
            Some(GamepadAction::Back)
        );
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_START, 1), &map),
            Some(GamepadAction::Open),
            "the completing press must not also confirm"
        );
    }

    #[test]
    fn empty_combo_preserves_normal_button_actions() {
        let map = preset_map(GamepadPreset::Xbox);
        let mut tracker = HatTracker::default();

        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SELECT, 1), &map),
            Some(GamepadAction::Back)
        );
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_START, 1), &map),
            Some(GamepadAction::Confirm)
        );
    }

    #[test]
    fn hat_axis_values_map_to_dpad_actions() {
        let map = preset_map(GamepadPreset::Xbox);
        let mut tracker = HatTracker::default();

        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0X, -1), &map),
            Some(GamepadAction::Left)
        );
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0X, -1), &map),
            None,
            "a held hat value must not repeat"
        );
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0X, 0), &map),
            None,
            "neutral is a release, not an action"
        );
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0X, -1), &map),
            Some(GamepadAction::Left)
        );
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0X, 1), &map),
            Some(GamepadAction::Right),
            "a direct reversal dispatches the new direction"
        );
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0Y, -1), &map),
            Some(GamepadAction::Up)
        );
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0Y, 1), &map),
            Some(GamepadAction::Down)
        );
    }

    #[test]
    fn diagonal_hat_axes_emit_both_directions() {
        let map = preset_map(GamepadPreset::Xbox);
        let mut tracker = HatTracker::default();
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0X, -1), &map),
            Some(GamepadAction::Left)
        );
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0Y, -1), &map),
            Some(GamepadAction::Up)
        );
    }

    #[test]
    fn dpad_key_and_hat_do_not_double_dispatch() {
        let map = preset_map(GamepadPreset::Xbox);

        // Key event first.
        let mut tracker = HatTracker::default();
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_UP, 1), &map),
            Some(GamepadAction::Up)
        );
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0Y, -1), &map),
            None
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_DPAD_UP, 0), &map), None);
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0Y, 0), &map),
            None
        );

        // Hat event first.
        let mut tracker = HatTracker::default();
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0Y, -1), &map),
            Some(GamepadAction::Up)
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_DPAD_UP, 1), &map), None);
        assert_eq!(tracker.update(&key(KeyCode::BTN_DPAD_UP, 0), &map), None);
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0Y, 0), &map),
            None
        );
    }

    #[test]
    fn non_hat_absolute_axes_are_ignored() {
        let map = preset_map(GamepadPreset::Xbox);
        let mut tracker = HatTracker::default();
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_X, 100), &map),
            None
        );
    }

    #[test]
    fn mode_combo_toggles_once_until_release() {
        let mut combo =
            ComboTracker::new(HashSet::from([KeyCode::BTN_MODE.0, KeyCode::BTN_START.0]));
        assert!(!combo.feed(KeyCode::BTN_MODE.0, 1));
        assert!(combo.feed(KeyCode::BTN_START.0, 1));
        assert!(!combo.feed(KeyCode::BTN_START.0, 2));
        assert!(!combo.feed(KeyCode::BTN_START.0, 0));
        assert!(combo.feed(KeyCode::BTN_START.0, 1));
    }
}
