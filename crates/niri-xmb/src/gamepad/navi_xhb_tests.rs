use super::*;
use crate::config::{NaviNiriAction, XhbSet};
use crate::gamepad::test_support::{abs, key, navi_tracker_from};
use evdev::KeyCode;

fn configured() -> GamepadConfig {
    let mut config = GamepadConfig::default();
    config.navi.xhb.l.insert("BTN_SOUTH".into(), "key.a".into());
    config.navi.xhb.r.insert("BTN_SOUTH".into(), "key.b".into());
    config
        .navi
        .xhb
        .ll
        .insert("BTN_SOUTH".into(), "key.c".into());
    config
        .navi
        .xhb
        .rr
        .insert("BTN_SOUTH".into(), "key.d".into());
    config
        .navi
        .xhb
        .l_r
        .insert("BTN_SOUTH".into(), "key.e".into());
    config
        .navi
        .xhb
        .r_l
        .insert("BTN_SOUTH".into(), "key.f".into());
    config
}

fn keyboard(code: KeyCode, pressed: bool) -> Vec<GamepadEvent> {
    vec![GamepadEvent::Keyboard {
        code: code.0,
        pressed,
    }]
}

#[test]
fn all_six_sets_dispatch_and_do_not_clear_after_actions() {
    for (side, single, double, pair, expected_pair) in [
        (
            KeyCode::BTN_TL,
            KeyCode::KEY_A,
            KeyCode::KEY_C,
            KeyCode::KEY_E,
            XhbSet::LThenR,
        ),
        (
            KeyCode::BTN_TR,
            KeyCode::KEY_B,
            KeyCode::KEY_D,
            KeyCode::KEY_F,
            XhbSet::RThenL,
        ),
    ] {
        let other = if side == KeyCode::BTN_TL {
            KeyCode::BTN_TR
        } else {
            KeyCode::BTN_TL
        };
        let mut tracker = navi_tracker_from(configured());
        assert!(tracker.update(&key(side, 1)).is_empty());
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
            keyboard(single, true)
        );
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 0)),
            keyboard(single, false)
        );
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
            keyboard(single, true)
        );
        tracker.update(&key(KeyCode::BTN_SOUTH, 0));
        assert!(
            tracker.update(&key(side, 0)).is_empty(),
            "used modifier must not tap"
        );
        // Used first hold cannot arm a double.
        tracker.update(&key(side, 1));
        assert_eq!(
            tracker.action_for(KeyCode::BTN_SOUTH.0),
            Some(NaviAction::Key(single.0))
        );
        tracker.update(&key(side, 0));
        tracker.update(&key(side, 1));
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
            keyboard(double, true)
        );
        tracker.update(&key(KeyCode::BTN_SOUTH, 0));
        tracker.update(&key(other, 1));
        assert_eq!(tracker.xhb.active(), Some(expected_pair));
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
            keyboard(pair, true)
        );
        tracker.update(&key(KeyCode::BTN_SOUTH, 0));
        assert!(tracker.update(&key(other, 0)).is_empty());
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
            keyboard(double, true)
        );
        // Release the modifier before its action: release still matches press.
        assert!(tracker.update(&key(side, 0)).is_empty());
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 0)),
            keyboard(double, false)
        );
    }
}

#[test]
fn fallback_legacy_tap_reset_and_deferred_combo_member() {
    let mut config = configured();
    config.navi.xhb.l.insert("BTN_START".into(), "key.z".into());
    let mut tracker = navi_tracker_from(config);
    tracker.update(&key(KeyCode::BTN_TL, 1));
    let tap = tracker.update(&key(KeyCode::BTN_TL, 0));
    assert!(matches!(
        tap.as_slice(),
        [
            GamepadEvent::PointerButton { pressed: true, .. },
            GamepadEvent::PointerButton { pressed: false, .. }
        ]
    ));
    tracker.reset();
    tracker.update(&key(KeyCode::BTN_TL, 1));
    assert_eq!(tracker.xhb.active(), Some(XhbSet::L));
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 1)),
        vec![GamepadEvent::Navi(NaviAction::Niri(
            NaviNiriAction::FocusWorkspacePrev
        ))]
    );
    tracker.update(&key(KeyCode::BTN_START, 1));
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_START, 0)),
        [
            keyboard(KeyCode::KEY_Z, true),
            keyboard(KeyCode::KEY_Z, false)
        ]
        .concat()
    );
    assert!(tracker.update(&key(KeyCode::BTN_TL, 0)).is_empty());
    tracker.update(&key(KeyCode::BTN_TL, 1));
    tracker.update(&key(KeyCode::BTN_TL, 0));
    tracker.reset();
    tracker.update(&key(KeyCode::BTN_TL, 1));
    assert_eq!(tracker.xhb.active(), Some(XhbSet::L));
    tracker.update(&key(KeyCode::BTN_TL, 0));
    tracker.update(&key(KeyCode::BTN_WEST, 1));
    tracker.update(&key(KeyCode::BTN_WEST, 0));
    tracker.update(&key(KeyCode::BTN_TL, 1));
    assert_eq!(tracker.xhb.active(), Some(XhbSet::L));
}

#[test]
fn pedals_and_monitor_hold_work_during_every_set() {
    for set in XhbSet::ALL {
        let mut config = configured();
        config.navi.pointer.accel.smoothing_ms = 0.0;
        config.navi.pointer.scroll_accel.smoothing_ms = 0.0;
        config.navi.pointer.accel.decel_floor = 0.0;
        config.navi.pointer.scroll_accel.decel_floor = 0.0;
        let mut tracker = navi_tracker_from(config);
        let first = if matches!(set, XhbSet::R | XhbSet::Rr | XhbSet::RThenL) {
            KeyCode::BTN_TR
        } else {
            KeyCode::BTN_TL
        };
        tracker.update(&key(first, 1));
        if matches!(set, XhbSet::Ll | XhbSet::Rr) {
            tracker.update(&key(first, 0));
            tracker.update(&key(first, 1));
        }
        if matches!(set, XhbSet::LThenR | XhbSet::RThenL) {
            tracker.update(&key(
                if first == KeyCode::BTN_TL {
                    KeyCode::BTN_TR
                } else {
                    KeyCode::BTN_TL
                },
                1,
            ));
        }
        assert_eq!(tracker.xhb.active(), Some(set));
        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 24000));
        tracker.update(&abs(AbsoluteAxisCode::ABS_RY, 24000));
        let tick = |tracker: &mut NaviTracker| {
            tracker.last_tick = Instant::now() - Duration::from_millis(20);
            tracker.tick()
        };
        let base = tick(&mut tracker);
        tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
        let boosted = tick(&mut tracker);
        let magnitudes = |events: &[GamepadEvent]| {
            events
                .iter()
                .fold((0.0_f32, 0.0_f32), |(p, s), event| match event {
                    GamepadEvent::PointerMotion { dx, .. } => (p + dx.abs(), s),
                    GamepadEvent::PointerScroll { steps, .. } => (p, s + steps.abs()),
                    _ => (p, s),
                })
        };
        let (p, s) = magnitudes(&base);
        let (bp, bs) = magnitudes(&boosted);
        assert!(bp > p && bs > s, "{set:?}: {base:?} {boosted:?}");
        tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 0));
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
        assert!(tick(&mut tracker).is_empty(), "brake stops both consumers");
        tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 1)),
            vec![GamepadEvent::Navi(NaviAction::Niri(
                NaviNiriAction::FocusMonitorPrev
            ))]
        );
    }
}

#[test]
fn held_pointer_release_and_digital_motion_keep_press_binding() {
    let mut config = configured();
    config
        .navi
        .xhb
        .l
        .insert("BTN_WEST".into(), "pointer.right".into());
    config
        .navi
        .xhb
        .l
        .insert("BTN_DPAD_UP".into(), "pointer.move-right".into());
    let mut tracker = navi_tracker_from(config);
    tracker.update(&key(KeyCode::BTN_TL, 1));
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_WEST, 1)),
        vec![GamepadEvent::PointerButton {
            button: KeyCode::BTN_RIGHT.0,
            pressed: true
        }]
    );
    tracker.update(&key(KeyCode::BTN_DPAD_UP, 1));
    tracker.update(&key(KeyCode::BTN_TL, 0));
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_WEST, 0)),
        vec![GamepadEvent::PointerButton {
            button: KeyCode::BTN_RIGHT.0,
            pressed: false
        }]
    );
    tracker.last_tick = Instant::now() - Duration::from_millis(20);
    assert!(
        matches!(tracker.tick().as_slice(), [GamepadEvent::PointerMotion { dx, dy }] if *dx > 0.0 && *dy == 0.0)
    );
    tracker.update(&key(KeyCode::BTN_DPAD_UP, 0));
    assert!(tracker.tick().is_empty());
}

#[test]
fn disabled_sets_keep_legacy_bindings() {
    let mut config = configured();
    config.navi.xhb.enabled = false;
    let mut tracker = navi_tracker_from(config);
    tracker.update(&key(KeyCode::BTN_TL, 1));
    assert_eq!(
        tracker.action_for(KeyCode::BTN_SOUTH.0),
        Some(NaviAction::Pointer(PointerButton::Left))
    );
}

#[test]
fn device_timestamps_keep_queued_gaps_and_ties_deterministic() {
    for (gap, expected) in [(280, XhbSet::Ll), (281, XhbSet::L)] {
        let mut tracker = navi_tracker_from(configured());
        tracker.update_at(&key(KeyCode::BTN_TL, 1), Duration::from_millis(1000));
        tracker.update_at(&key(KeyCode::BTN_TL, 0), Duration::from_millis(1010));
        tracker.update_at(&key(KeyCode::BTN_TL, 1), Duration::from_millis(1010 + gap));
        assert_eq!(tracker.xhb.active(), Some(expected));
        tracker.update_at(&key(KeyCode::BTN_TR, 1), Duration::from_millis(1010 + gap));
        assert_eq!(tracker.xhb.active(), Some(XhbSet::LThenR));
    }
}
