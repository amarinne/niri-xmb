//! Game mode: button bindings, D-pad/hat deduplication, and the open combo.

use super::GamepadEvent;
use crate::config::{NaviAction, PopupVerb};
use evdev::{EventType, InputEvent};
use niri_xmb::gamepad_hat::{HatMachine, XMB, dpad_code, dpad_index, hat_axis, hat_direction};
use std::collections::{HashMap, HashSet};

/// Translate key, hat, and open-combo events into one action while
/// suppressing duplicate reports when a device exposes both `BTN_DPAD_*` and
/// `ABS_HAT0*`.
#[derive(Debug)]
pub(super) struct HatTracker {
    dpad: HatMachine,
    /// Configured simultaneous codes; empty disables the open combo.
    combo_codes: HashSet<u16>,
    /// Mode-toggle codes are deferred like combo members, but the supervisor
    /// consumes their completion.
    deferred_codes: HashSet<u16>,
    /// Own Popup action waiting for the button's release.
    pending: HashMap<u16, PopupVerb>,
    /// Deferred buttons whose combo ran while they were held.
    used: HashSet<u16>,
    /// Combo codes currently held down.
    combo_down: HashSet<u16>,
    /// The current completion already emitted Open.
    combo_fired: bool,
}

impl HatTracker {
    pub(super) fn new(combo_codes: HashSet<u16>, toggle_codes: HashSet<u16>) -> Self {
        let mut deferred_codes = combo_codes.clone();
        deferred_codes.extend(toggle_codes.iter().copied());
        Self {
            dpad: HatMachine::new(XMB),
            combo_codes,
            deferred_codes,
            pending: HashMap::new(),
            used: HashSet::new(),
            combo_down: HashSet::new(),
            combo_fired: false,
        }
    }

    /// Drop in-flight combo and tap state, for example when a mode toggle
    /// consumed the completing press and the trackers are reset.
    pub(super) fn reset(&mut self) {
        self.dpad.reset();
        self.pending.clear();
        self.used.clear();
        self.combo_down.clear();
        self.combo_fired = false;
    }

    pub(super) fn update(
        &mut self,
        event: &InputEvent,
        bindings: &HashMap<u16, PopupVerb>,
    ) -> Option<GamepadEvent> {
        match event.event_type() {
            EventType::KEY => {
                if self.combo_event(event.code(), event.value()) {
                    return Some(GamepadEvent::Navi(NaviAction::XmbToggle));
                }
                self.key_event(event.code(), event.value(), bindings)
                    .map(GamepadEvent::Popup)
            }
            EventType::ABSOLUTE => self
                .absolute_event(event.code(), event.value(), bindings)
                .map(GamepadEvent::Popup),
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
                    for member in &self.combo_codes {
                        self.used.insert(*member);
                    }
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
        bindings: &HashMap<u16, PopupVerb>,
    ) -> Option<PopupVerb> {
        if dpad_index(code).is_some() {
            let delta = self.dpad.key(code, value, bindings.contains_key(&code));
            return delta
                .press
                .and_then(|index| bindings.get(&dpad_code(index)).copied());
        }
        match value {
            1 => {
                if self.deferred_codes.contains(&code) {
                    if let Some(action) = bindings.get(&code).copied() {
                        self.pending.insert(code, action);
                    }
                    None
                } else {
                    bindings.get(&code).copied()
                }
            }
            0 => {
                let used = self.used.remove(&code);
                let pending = self.pending.remove(&code);
                if used { None } else { pending }
            }
            _ => None,
        }
    }

    fn absolute_event(
        &mut self,
        code: u16,
        value: i32,
        bindings: &HashMap<u16, PopupVerb>,
    ) -> Option<PopupVerb> {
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
        Self::new(HashSet::new(), HashSet::new())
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
    use crate::gamepad::test_support::{
        combo_tracker, combo_tracker_with_toggle, default_popup_map, explicit_bindings, hat, key,
    };
    use evdev::{AbsoluteAxisCode, KeyCode};

    #[test]
    fn game_mode_face_buttons_follow_setting_on_every_layout() {
        use crate::config::{GamepadConfig, GamepadHints, GamepadMode, PopupConfirmButton};
        for hints in [
            GamepadHints::Auto,
            GamepadHints::Playstation,
            GamepadHints::Xbox,
            GamepadHints::Nintendo,
        ] {
            for (setting, confirm, close) in [
                (
                    PopupConfirmButton::Cross,
                    KeyCode::BTN_SOUTH,
                    KeyCode::BTN_EAST,
                ),
                (
                    PopupConfirmButton::Circle,
                    KeyCode::BTN_EAST,
                    KeyCode::BTN_SOUTH,
                ),
            ] {
                let config = GamepadConfig {
                    button_glyphs: hints,
                    popup_confirm_button: setting,
                    ..GamepadConfig::default()
                };
                assert_eq!(config.mode.default, GamepadMode::Game);
                let map = crate::gamepad::presets::binding_map_for(&config).unwrap();
                let mut tracker = HatTracker::default();
                assert_eq!(
                    tracker.update(&key(confirm, 1), &map),
                    Some(GamepadEvent::Popup(PopupVerb::Confirm))
                );
                assert_eq!(tracker.update(&key(confirm, 0), &map), None);
                assert_eq!(
                    tracker.update(&key(close, 1), &map),
                    Some(GamepadEvent::Popup(PopupVerb::Close))
                );
                assert_eq!(
                    tracker.update(&key(KeyCode::BTN_SELECT, 1), &map),
                    Some(GamepadEvent::Popup(PopupVerb::Close))
                );
            }
        }
    }

    #[test]
    fn only_key_presses_become_actions() {
        let map = explicit_bindings();
        let mut tracker = HatTracker::default();
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1), &map),
            Some(GamepadEvent::Popup(PopupVerb::Confirm))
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
        let map = default_popup_map();
        let mut tracker = combo_tracker(&[KeyCode::BTN_MODE, KeyCode::BTN_START]);

        assert_eq!(tracker.update(&key(KeyCode::BTN_MODE, 1), &map), None);
        assert_eq!(tracker.update(&key(KeyCode::BTN_MODE, 0), &map), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_TR, 1), &map),
            Some(GamepadEvent::Popup(PopupVerb::Next))
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_START, 0), &map), None);

        assert_eq!(tracker.update(&key(KeyCode::BTN_MODE, 1), &map), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_START, 1), &map),
            Some(GamepadEvent::Navi(NaviAction::XmbToggle))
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
            Some(GamepadEvent::Navi(NaviAction::XmbToggle))
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_START, 0), &map), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_START, 1), &map),
            Some(GamepadEvent::Navi(NaviAction::XmbToggle))
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_SELECT, 0), &map), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SELECT, 1), &map),
            Some(GamepadEvent::Navi(NaviAction::XmbToggle))
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_SELECT, 1), &map), None);
    }

    #[test]
    fn combo_completion_replaces_that_buttons_action() {
        let map = default_popup_map();
        let mut tracker = combo_tracker(&[KeyCode::BTN_SELECT, KeyCode::BTN_START]);

        assert_eq!(tracker.update(&key(KeyCode::BTN_SELECT, 1), &map), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_START, 1), &map),
            Some(GamepadEvent::Navi(NaviAction::XmbToggle)),
            "the completing press must not also cycle outputs"
        );
    }

    #[test]
    fn combo_members_do_not_tap_their_popup_action_on_release() {
        let map = default_popup_map();
        let mut tracker = combo_tracker(&[KeyCode::BTN_SELECT, KeyCode::BTN_START]);
        assert_eq!(tracker.update(&key(KeyCode::BTN_SELECT, 1), &map), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_START, 1), &map),
            Some(GamepadEvent::Navi(NaviAction::XmbToggle))
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_START, 0), &map), None);
        assert_eq!(tracker.update(&key(KeyCode::BTN_SELECT, 0), &map), None);
    }

    #[test]
    fn toggle_member_tap_sends_its_popup_action_once() {
        let map = HashMap::from([(KeyCode::BTN_MODE.0, PopupVerb::Close)]);
        let mut tracker = combo_tracker_with_toggle(&[], &[KeyCode::BTN_MODE, KeyCode::BTN_START]);
        assert_eq!(tracker.update(&key(KeyCode::BTN_MODE, 1), &map), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_MODE, 0), &map),
            Some(GamepadEvent::Popup(PopupVerb::Close))
        );
        assert_eq!(tracker.update(&key(KeyCode::BTN_MODE, 0), &map), None);
    }

    #[test]
    fn completed_toggle_sends_no_popup_action_and_resets_taps() {
        let map = HashMap::from([
            (KeyCode::BTN_MODE.0, PopupVerb::Close),
            (KeyCode::BTN_START.0, PopupVerb::Next),
        ]);
        let mut tracker = combo_tracker_with_toggle(&[], &[KeyCode::BTN_MODE, KeyCode::BTN_START]);
        assert_eq!(tracker.update(&key(KeyCode::BTN_MODE, 1), &map), None);
        assert_eq!(tracker.update(&key(KeyCode::BTN_START, 1), &map), None);
        // The supervisor consumes the completing press and resets both
        // trackers, so neither release may emit a Popup action.
        tracker.reset();
        assert_eq!(tracker.update(&key(KeyCode::BTN_START, 0), &map), None);
        assert_eq!(tracker.update(&key(KeyCode::BTN_MODE, 0), &map), None);
    }

    #[test]
    fn empty_combo_preserves_normal_button_actions() {
        let map = default_popup_map();
        let mut tracker = HatTracker::default();

        assert_eq!(
            tracker.update(&key(KeyCode::BTN_EAST, 1), &map),
            Some(GamepadEvent::Popup(PopupVerb::Close))
        );
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_TR, 1), &map),
            Some(GamepadEvent::Popup(PopupVerb::Next))
        );
    }

    #[test]
    fn hat_axis_values_map_to_dpad_actions() {
        let map = default_popup_map();
        let mut tracker = HatTracker::default();

        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0X, -1), &map),
            Some(GamepadEvent::Popup(PopupVerb::Left))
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
            Some(GamepadEvent::Popup(PopupVerb::Left))
        );
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0X, 1), &map),
            Some(GamepadEvent::Popup(PopupVerb::Right)),
            "a direct reversal dispatches the new direction"
        );
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0Y, -1), &map),
            Some(GamepadEvent::Popup(PopupVerb::Up))
        );
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0Y, 1), &map),
            Some(GamepadEvent::Popup(PopupVerb::Down))
        );
    }

    #[test]
    fn diagonal_hat_axes_emit_both_directions() {
        let map = default_popup_map();
        let mut tracker = HatTracker::default();
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0X, -1), &map),
            Some(GamepadEvent::Popup(PopupVerb::Left))
        );
        assert_eq!(
            tracker.update(&hat(AbsoluteAxisCode::ABS_HAT0Y, -1), &map),
            Some(GamepadEvent::Popup(PopupVerb::Up))
        );
    }

    #[test]
    fn dpad_key_and_hat_do_not_double_dispatch() {
        let map = default_popup_map();

        // Key event first.
        let mut tracker = HatTracker::default();
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_UP, 1), &map),
            Some(GamepadEvent::Popup(PopupVerb::Up))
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
            Some(GamepadEvent::Popup(PopupVerb::Up))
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
        let map = default_popup_map();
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
