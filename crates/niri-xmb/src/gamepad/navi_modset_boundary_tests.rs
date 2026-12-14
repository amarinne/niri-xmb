//! Event fixtures for the behaviour retained when mod sets become configurable.
use super::*;
use crate::gamepad::test_support::{key, navi_tracker_from};
use evdev::KeyCode as K;

fn keyboard(code: K, pressed: bool) -> Vec<GamepadEvent> {
    vec![GamepadEvent::Keyboard {
        code: code.0,
        pressed,
    }]
}

#[test]
fn single_set_modes_latch_without_a_base_tap_and_keep_release_identity() {
    for mode in [
        XhbActivation::Hold,
        XhbActivation::Toggle,
        XhbActivation::Mixed,
    ] {
        let mut config = GamepadConfig::default();
        config.navi.xhb.activation = mode;
        config.navi.modset[0]
            .bindings
            .insert("BTN_SOUTH".into(), "key.a".into());
        config.navi.bindings.insert("BTN_TL".into(), "key.b".into());
        let mut tracker = navi_tracker_from(config);
        let at = Duration::from_millis;
        assert!(tracker.update_at(&key(K::BTN_TL, 1), at(1000)).is_empty());
        assert_eq!(
            tracker.update_at(&key(K::BTN_SOUTH, 1), at(1010)),
            keyboard(K::KEY_A, true)
        );
        assert!(tracker.update_at(&key(K::BTN_TL, 0), at(1020)).is_empty());
        assert_eq!(
            tracker.update_at(&key(K::BTN_SOUTH, 0), at(1030)),
            keyboard(K::KEY_A, false)
        );
        assert_eq!(tracker.xhb.active(), None, "chord cannot latch");
        // A lone tap only latches (Toggle, Mixed); the stale Base binding
        // on the mod button never runs.
        assert!(tracker.update_at(&key(K::BTN_TL, 1), at(2000)).is_empty());
        assert!(tracker.update_at(&key(K::BTN_TL, 0), at(2010)).is_empty());
        assert_eq!(tracker.xhb.active().is_some(), mode != XhbActivation::Hold);
    }
}

#[test]
fn unbound_modsets_use_base_without_falling_through_to_other_held_modsets() {
    for held in [
        vec![K::BTN_TL],
        vec![K::BTN_TR],
        vec![K::BTN_TL, K::BTN_TR],
        vec![K::BTN_TR, K::BTN_TL],
    ] {
        let mut config = GamepadConfig::default();
        for set in &mut config.navi.modset {
            set.bindings.clear();
        }
        config.navi.modset[1]
            .bindings
            .insert("BTN_SOUTH".into(), "key.h".into());
        config
            .navi
            .bindings
            .insert("BTN_SOUTH".into(), "key.s".into());
        config
            .navi
            .bindings
            .insert("BTN_WEST".into(), "key.b".into());
        let mut tracker = navi_tracker_from(config);
        for button in &held {
            tracker.update(&key(*button, 1));
        }
        if held == [K::BTN_TR] {
            assert_eq!(
                tracker.update(&key(K::BTN_SOUTH, 1)),
                keyboard(K::KEY_H, true)
            );
        } else {
            // When BTN_TL (index 0) is held alone or with BTN_TR (index 1),
            // index 0 wins by list order and unbound BTN_SOUTH falls back to Base.
            assert_eq!(
                tracker.update(&key(K::BTN_SOUTH, 1)),
                keyboard(K::KEY_S, true)
            );
        }
        assert_eq!(
            tracker.update(&key(K::BTN_WEST, 1)),
            keyboard(K::KEY_B, true)
        );
    }
}

#[test]
fn return_after_action_clears_only_a_latch_not_base_fallback_or_a_hold() {
    for mode in [
        XhbActivation::Hold,
        XhbActivation::Toggle,
        XhbActivation::Mixed,
    ] {
        let mut config = GamepadConfig::default();
        config.navi.xhb.activation = mode;
        config.navi.xhb.return_after_action = true;
        config.navi.modset[0]
            .bindings
            .insert("BTN_SOUTH".into(), "key.a".into());
        let mut tracker = navi_tracker_from(config);
        tracker.update(&key(K::BTN_TL, 1));
        if mode != XhbActivation::Hold {
            tracker.update(&key(K::BTN_TL, 0));
        }
        tracker.update(&key(K::BTN_WEST, 1));
        tracker.update(&key(K::BTN_WEST, 0));
        assert!(tracker.xhb.active().is_some());
        assert_eq!(
            tracker.update(&key(K::BTN_SOUTH, 1)),
            keyboard(K::KEY_A, true)
        );
        assert_eq!(tracker.xhb.active().is_some(), mode == XhbActivation::Hold);
        assert_eq!(
            tracker.update(&key(K::BTN_SOUTH, 0)),
            keyboard(K::KEY_A, false)
        );
    }
}

#[test]
fn desktop_keys_hold_modifiers_ignore_device_repeat_and_never_repeat_on_tick() {
    let mut config = GamepadConfig::default();
    config
        .navi
        .bindings
        .insert("BTN_SOUTH".into(), "key.a".into());
    config
        .navi
        .bindings
        .insert("BTN_EAST".into(), "key.leftctrl".into());
    let mut tracker = navi_tracker_from(config);
    assert_eq!(
        tracker.update(&key(K::BTN_EAST, 1)),
        keyboard(K::KEY_LEFTCTRL, true)
    );
    assert_eq!(
        tracker.update(&key(K::BTN_SOUTH, 1)),
        keyboard(K::KEY_A, true)
    );
    assert!(tracker.update(&key(K::BTN_SOUTH, 2)).is_empty());
    assert!(tracker.update(&key(K::BTN_SOUTH, 1)).is_empty());
    let now = Instant::now();
    tracker.last_tick = Some(now - Duration::from_secs(1));
    assert!(tracker.tick(now).is_empty());
    assert_eq!(tracker.keyboard_hold.len(), 2);
    assert_eq!(
        tracker.update(&key(K::BTN_SOUTH, 0)),
        keyboard(K::KEY_A, false)
    );
    assert_eq!(
        tracker.keyboard_hold.get(&K::BTN_EAST.0),
        Some(&crate::config::KeyChord::single(K::KEY_LEFTCTRL.0))
    );
    assert_eq!(
        tracker.update(&key(K::BTN_EAST, 0)),
        keyboard(K::KEY_LEFTCTRL, false)
    );
    assert!(tracker.keyboard_hold.is_empty());
}

#[test]
fn navi_tracker_reset_clears_toggle_and_mixed_latches_holds_and_deferred_taps() {
    let at = Duration::from_millis;
    for mode in [XhbActivation::Toggle, XhbActivation::Mixed] {
        let mut config = GamepadConfig::default();
        config.navi.xhb.activation = mode;
        config.navi.modset[0]
            .bindings
            .insert("BTN_SOUTH".into(), "key.a".into());
        let mut tracker = navi_tracker_from(config);

        // Latch modset 0 via clean tap.
        tracker.update_at(&key(K::BTN_TL, 1), at(1000));
        tracker.update_at(&key(K::BTN_TL, 0), at(1010));
        assert_eq!(tracker.xhb.active(), Some(0));

        // Hold a modset keyboard key, a Base pointer button, and a deferred combo member.
        assert_eq!(
            tracker.update_at(&key(K::BTN_SOUTH, 1), at(1020)),
            keyboard(K::KEY_A, true)
        );
        assert_eq!(
            tracker.update_at(&key(K::BTN_WEST, 1), at(1025)),
            vec![GamepadEvent::PointerButton {
                button: K::BTN_MIDDLE.0,
                pressed: true,
            }]
        );
        assert!(
            tracker
                .update_at(&key(K::BTN_START, 1), at(1030))
                .is_empty()
        );

        // Reset releases active holds, clears the latch, and cancels the deferred tap.
        let released = tracker.reset();
        assert!(released.contains(&GamepadEvent::Keyboard {
            code: K::KEY_A.0,
            pressed: false,
        }));
        assert!(released.contains(&GamepadEvent::PointerButton {
            button: K::BTN_MIDDLE.0,
            pressed: false,
        }));
        assert_eq!(released.len(), 2, "{mode:?}: no deferred tap on reset");
        assert_eq!(tracker.xhb.active(), None, "{mode:?}: reset clears latch");

        // Releasing the previously held deferred button emits nothing.
        assert!(
            tracker
                .update_at(&key(K::BTN_START, 0), at(1040))
                .is_empty()
        );
        // Subsequent press uses Base, confirming latch stays cleared.
        assert_eq!(
            tracker.update_at(&key(K::BTN_SOUTH, 1), at(1050)),
            vec![GamepadEvent::PointerButton {
                button: K::BTN_LEFT.0,
                pressed: true,
            }]
        );
    }
}
