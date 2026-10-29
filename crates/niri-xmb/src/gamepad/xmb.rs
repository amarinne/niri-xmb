//! Game mode: button bindings, D-pad/hat deduplication, and the open combo.

use super::hat::{HatMachine, XMB, dpad_code, dpad_index, hat_axis, hat_direction};
use crate::config::GamepadAction;
use evdev::{EventType, InputEvent};
use std::collections::{HashMap, HashSet};

/// Translate key, hat, and open-combo events into one action while
/// suppressing duplicate reports when a device exposes both `BTN_DPAD_*` and
/// `ABS_HAT0*`.
#[derive(Debug)]
pub(super) struct HatTracker {
    dpad: HatMachine,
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
            dpad: HatMachine::new(XMB),
            combo_codes,
            combo_down: HashSet::new(),
            combo_fired: false,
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
        if dpad_index(code).is_some() {
            let delta = self.dpad.key(code, value, bindings.contains_key(&code));
            return delta
                .press
                .and_then(|index| bindings.get(&dpad_code(index)).copied());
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
        let axis = hat_axis(code)?;
        let bound = hat_direction(axis, value)
            .is_some_and(|index| bindings.contains_key(&dpad_code(index)));
        let delta = self.dpad.axis(axis, value, bound);
        delta
            .press
            .and_then(|index| bindings.get(&dpad_code(index)).copied())
    }
}

impl Default for HatTracker {
    fn default() -> Self {
        Self::new(HashSet::new())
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
    use evdev::{AbsoluteAxisCode, KeyCode};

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
