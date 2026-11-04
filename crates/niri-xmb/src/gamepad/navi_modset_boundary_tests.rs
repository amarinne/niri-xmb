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
fn single_set_modes_keep_taps_fallback_and_release_identity() {
    for mode in [
        XhbActivation::Hold,
        XhbActivation::Toggle,
        XhbActivation::Mixed,
    ] {
        let mut config = GamepadConfig::default();
        config.navi.xhb.activation = mode;
        config.navi.xhb.l.insert("BTN_SOUTH".into(), "key.a".into());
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
        assert!(tracker.update_at(&key(K::BTN_TL, 1), at(2000)).is_empty());
        assert_eq!(
            tracker.update_at(&key(K::BTN_TL, 0), at(2010)),
            [keyboard(K::KEY_B, true), keyboard(K::KEY_B, false)].concat()
        );
        assert_eq!(tracker.xhb.active().is_some(), mode != XhbActivation::Hold);
    }
}

#[test]
fn unbound_single_and_composed_sets_use_most_specific_hold_then_base() {
    for held in [
        vec![K::BTN_TL],
        vec![K::BTN_TR],
        vec![K::BTN_TL, K::BTN_TR],
        vec![K::BTN_TR, K::BTN_TL],
    ] {
        let mut config = GamepadConfig::default();
        config.navi.layers.clear();
        config.navi.layers.insert(
            "custom".into(),
            crate::config::GamepadLayerConfig {
                hold: vec!["BTN_TL".into()],
                bindings: [("BTN_SOUTH".into(), "key.h".into())].into(),
                ..Default::default()
            },
        );
        config
            .navi
            .bindings
            .insert("BTN_WEST".into(), "key.b".into());
        let mut tracker = navi_tracker_from(config);
        for button in &held {
            tracker.update(&key(*button, 1));
        }
        if held.contains(&K::BTN_TL) {
            assert_eq!(
                tracker.update(&key(K::BTN_SOUTH, 1)),
                keyboard(K::KEY_H, true)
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
        config.navi.xhb.l.insert("BTN_SOUTH".into(), "key.a".into());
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
    tracker.last_tick = Instant::now() - Duration::from_secs(1);
    assert!(tracker.tick().is_empty());
    assert_eq!(tracker.keyboard_hold.len(), 2);
    assert_eq!(
        tracker.update(&key(K::BTN_SOUTH, 0)),
        keyboard(K::KEY_A, false)
    );
    assert_eq!(
        tracker.keyboard_hold.get(&K::BTN_EAST.0),
        Some(&K::KEY_LEFTCTRL.0)
    );
    assert_eq!(
        tracker.update(&key(K::BTN_EAST, 0)),
        keyboard(K::KEY_LEFTCTRL, false)
    );
    assert!(tracker.keyboard_hold.is_empty());
}
