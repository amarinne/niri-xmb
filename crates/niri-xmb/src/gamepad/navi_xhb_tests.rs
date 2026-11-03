use super::*;
use crate::config::{NaviNiriAction, XhbActivation, XhbSet};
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

#[test]
fn toggle_latches_switches_and_unlatches_without_changing_base_taps() {
    let mut config = configured();
    config.navi.xhb.activation = XhbActivation::Toggle;
    let mut tracker = navi_tracker_from(config);
    let at = |ms| Duration::from_millis(ms);
    tracker.update_at(&key(KeyCode::BTN_TL, 1), at(1000));
    tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1010));
    assert_eq!(tracker.xhb.active(), Some(XhbSet::L));
    assert_eq!(tracker.learning_state().active, Some(XhbSet::L));
    assert_eq!(
        tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), at(1020)),
        keyboard(KeyCode::KEY_A, true)
    );
    tracker.update_at(&key(KeyCode::BTN_SOUTH, 0), at(1030));
    // Actions do not clear a latch by default.
    assert_eq!(tracker.xhb.active(), Some(XhbSet::L));

    tracker.update_at(&key(KeyCode::BTN_TR, 1), at(1040));
    assert_eq!(tracker.xhb.active(), Some(XhbSet::R));
    tracker.update_at(&key(KeyCode::BTN_TR, 0), at(1050));
    assert_eq!(tracker.xhb.active(), Some(XhbSet::R));
    assert_eq!(
        tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), at(1060)),
        keyboard(KeyCode::KEY_B, true)
    );
    tracker.update_at(&key(KeyCode::BTN_SOUTH, 0), at(1065));

    tracker.update_at(&key(KeyCode::BTN_TR, 1), at(1070));
    tracker.update_at(&key(KeyCode::BTN_TR, 0), at(1080));
    assert_eq!(tracker.xhb.active(), None);
    assert_eq!(tracker.learning_state().active, None);
    assert_eq!(
        tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), at(1090)),
        vec![GamepadEvent::PointerButton {
            button: KeyCode::BTN_LEFT.0,
            pressed: true
        }]
    );
}

#[test]
fn toggle_chord_press_does_not_latch() {
    let mut config = configured();
    config.navi.xhb.activation = XhbActivation::Toggle;
    let mut tracker = navi_tracker_from(config);
    tracker.update_at(&key(KeyCode::BTN_TL, 1), Duration::from_millis(1000));
    tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), Duration::from_millis(1005));
    tracker.update_at(&key(KeyCode::BTN_SOUTH, 0), Duration::from_millis(1008));
    tracker.update_at(&key(KeyCode::BTN_TL, 0), Duration::from_millis(1010));
    assert_eq!(tracker.xhb.active(), None);
}

#[test]
fn mixed_short_tap_latches_but_long_press_does_not() {
    let mut config = configured();
    config.navi.xhb.activation = XhbActivation::Mixed;
    let mut tracker = navi_tracker_from(config);
    let at = |ms| Duration::from_millis(ms);
    tracker.update_at(&key(KeyCode::BTN_TL, 1), at(1000));
    tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1400));
    assert_eq!(tracker.xhb.active(), None, "long press does not latch");

    tracker.update_at(&key(KeyCode::BTN_TL, 1), at(1500));
    tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1510));
    assert_eq!(tracker.xhb.active(), Some(XhbSet::L));
    assert_eq!(tracker.learning_state().active, Some(XhbSet::L));
    tracker.update_at(&key(KeyCode::BTN_TL, 1), at(1520));
    tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1530));
    assert_eq!(tracker.xhb.active(), None);
}

#[test]
fn mixed_has_no_double_set_but_keeps_ordered_pairs() {
    let mut config = configured();
    config.navi.xhb.activation = XhbActivation::Mixed;
    let mut tracker = navi_tracker_from(config);
    let at = |ms| Duration::from_millis(ms);
    tracker.update_at(&key(KeyCode::BTN_TL, 1), at(1000));
    tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1010));
    tracker.update_at(&key(KeyCode::BTN_TL, 1), at(1020));
    assert_eq!(tracker.xhb.active(), Some(XhbSet::L), "no LL in mixed");
    tracker.update_at(&key(KeyCode::BTN_TR, 1), at(1030));
    assert_eq!(tracker.xhb.active(), Some(XhbSet::LThenR));
    assert_eq!(
        tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), at(1040)),
        keyboard(KeyCode::KEY_E, true)
    );
    tracker.update_at(&key(KeyCode::BTN_SOUTH, 0), at(1045));
    tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1050));
    assert_eq!(tracker.xhb.active(), Some(XhbSet::R));
}

#[test]
fn return_after_action_falls_back_from_double_and_clears_latches() {
    let mut config = configured();
    config.navi.xhb.return_after_action = true;
    let mut tracker = navi_tracker_from(config);
    let at = |ms| Duration::from_millis(ms);
    tracker.update_at(&key(KeyCode::BTN_TL, 1), at(1000));
    tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1010));
    tracker.update_at(&key(KeyCode::BTN_TL, 1), at(1020));
    assert_eq!(tracker.xhb.active(), Some(XhbSet::Ll));
    assert_eq!(
        tracker.update_at(&key(KeyCode::BTN_WEST, 1), at(1022)),
        vec![GamepadEvent::PointerButton {
            button: KeyCode::BTN_MIDDLE.0,
            pressed: true
        }]
    );
    assert_eq!(
        tracker.xhb.active(),
        Some(XhbSet::Ll),
        "Base fall-through does not return"
    );
    tracker.update_at(&key(KeyCode::BTN_WEST, 0), at(1024));
    assert_eq!(
        tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), at(1030)),
        keyboard(KeyCode::KEY_C, true)
    );
    assert_eq!(tracker.xhb.active(), Some(XhbSet::L));
    tracker.update_at(&key(KeyCode::BTN_SOUTH, 0), at(1035));
    assert_eq!(
        tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), at(1040)),
        keyboard(KeyCode::KEY_A, true)
    );
    tracker.update_at(&key(KeyCode::BTN_SOUTH, 0), at(1045));
    tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1050));
    assert_eq!(tracker.xhb.active(), None);

    for mode in [XhbActivation::Toggle, XhbActivation::Mixed] {
        let mut config = configured();
        config.navi.xhb.activation = mode;
        config.navi.xhb.return_after_action = true;
        let mut tracker = navi_tracker_from(config);
        tracker.update_at(&key(KeyCode::BTN_TL, 1), at(2000));
        tracker.update_at(&key(KeyCode::BTN_TL, 0), at(2010));
        assert_eq!(tracker.xhb.active(), Some(XhbSet::L));
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_WEST, 1), at(2012)),
            vec![GamepadEvent::PointerButton {
                button: KeyCode::BTN_MIDDLE.0,
                pressed: true
            }]
        );
        assert_eq!(
            tracker.xhb.active(),
            Some(XhbSet::L),
            "{mode:?} Base fall-through keeps the latch"
        );
        tracker.update_at(&key(KeyCode::BTN_WEST, 0), at(2014));
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), at(2020)),
            keyboard(KeyCode::KEY_A, true)
        );
        assert_eq!(tracker.xhb.active(), None, "{mode:?} latch clears");
        tracker.update_at(&key(KeyCode::BTN_SOUTH, 0), at(2025));
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), at(2030)),
            vec![GamepadEvent::PointerButton {
                button: KeyCode::BTN_LEFT.0,
                pressed: true
            }]
        );
    }
}

#[test]
fn return_after_action_waits_for_a_deferred_tap_and_keeps_a_consumed_hold() {
    for mode in [XhbActivation::Toggle, XhbActivation::Mixed] {
        for used in [false, true] {
            let mut config = configured();
            config.navi.xhb.activation = mode;
            config.navi.xhb.return_after_action = true;
            config.navi.xhb.l.insert("BTN_START".into(), "key.z".into());
            config.navi.layers.insert(
                "custom".into(),
                crate::config::GamepadLayerConfig {
                    hold: vec!["BTN_START".into()],
                    bindings: [("BTN_WEST".into(), "key.w".into())].into(),
                    ..Default::default()
                },
            );
            let mut tracker = navi_tracker_from(config);
            tracker.update(&key(KeyCode::BTN_TL, 1));
            tracker.update(&key(KeyCode::BTN_TL, 0));
            assert!(tracker.update(&key(KeyCode::BTN_START, 1)).is_empty());
            assert_eq!(
                tracker.xhb.active(),
                Some(XhbSet::L),
                "{mode:?}: no action has run yet"
            );
            if used {
                assert_eq!(
                    tracker.update(&key(KeyCode::BTN_WEST, 1)),
                    keyboard(KeyCode::KEY_W, true)
                );
                tracker.update(&key(KeyCode::BTN_WEST, 0));
            }
            let released = tracker.update(&key(KeyCode::BTN_START, 0));
            if used {
                assert!(released.is_empty(), "used Hold must not tap");
                assert_eq!(
                    tracker.xhb.active(),
                    Some(XhbSet::L),
                    "consumed tap must not clear the latch"
                );
            } else {
                assert_eq!(
                    released,
                    [
                        keyboard(KeyCode::KEY_Z, true),
                        keyboard(KeyCode::KEY_Z, false)
                    ]
                    .concat()
                );
                assert_eq!(
                    tracker.xhb.active(),
                    None,
                    "the completed set tap clears the latch"
                );
            }
        }
    }
}

#[test]
fn learning_active_slots_match_dispatch_with_sets_holds_pedals_and_reset() {
    use niri_xmb::xhb_grid::CODES;
    for events in [
        vec![(KeyCode::BTN_TL, 1)],
        vec![(KeyCode::BTN_TR, 1)],
        vec![
            (KeyCode::BTN_TL, 1),
            (KeyCode::BTN_TL, 0),
            (KeyCode::BTN_TL, 1),
        ],
        vec![
            (KeyCode::BTN_TR, 1),
            (KeyCode::BTN_TR, 0),
            (KeyCode::BTN_TR, 1),
        ],
        vec![(KeyCode::BTN_TL, 1), (KeyCode::BTN_TR, 1)],
        vec![(KeyCode::BTN_TR, 1), (KeyCode::BTN_TL, 1)],
    ] {
        let mut tracker = navi_tracker_from(configured());
        for (code, value) in events {
            tracker.update(&key(code, value));
        }
        for pedals in [false, true] {
            if pedals {
                tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
                tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
            }
            let state = tracker.learning_state();
            let side = state.active_side().unwrap();
            for (index, code) in CODES.into_iter().enumerate() {
                let code = gamepad_button_code(code).unwrap();
                assert_eq!(
                    state.sides[side][index],
                    tracker.action_for(code),
                    "{} {code}",
                    state.active.unwrap().label()
                );
            }
        }
        tracker.reset();
        assert_eq!(tracker.learning_state().active, None);
    }
}

#[test]
fn idle_learning_previews_legacy_shoulder_holds_without_changing_input() {
    let mut tracker = navi_tracker_from(configured());
    let idle = tracker.learning_state();
    assert_eq!(idle.active, None);
    for (side, code) in [KeyCode::BTN_TL, KeyCode::BTN_TR].into_iter().enumerate() {
        tracker.update(&key(code, 1));
        assert_eq!(idle.sides[side], tracker.learning_state().sides[side]);
        tracker.reset();
    }
}

#[test]
#[ignore = "headless learning-overlay renders from the input tracker; run explicitly"]
fn render_learning_png() {
    let dir = std::env::var("LEARNING_SHOT_DIR").expect("LEARNING_SHOT_DIR");
    std::fs::create_dir_all(&dir).unwrap();
    let mut renderer = niri_xmb::learning::LearningRenderer::default();
    for (name, events) in [
        ("idle", vec![]),
        ("l", vec![(KeyCode::BTN_TL, 1)]),
        ("r", vec![(KeyCode::BTN_TR, 1)]),
        (
            "ll",
            vec![
                (KeyCode::BTN_TL, 1),
                (KeyCode::BTN_TL, 0),
                (KeyCode::BTN_TL, 1),
            ],
        ),
        (
            "rr",
            vec![
                (KeyCode::BTN_TR, 1),
                (KeyCode::BTN_TR, 0),
                (KeyCode::BTN_TR, 1),
            ],
        ),
        ("l_r", vec![(KeyCode::BTN_TL, 1), (KeyCode::BTN_TR, 1)]),
        ("r_l", vec![(KeyCode::BTN_TR, 1), (KeyCode::BTN_TL, 1)]),
    ] {
        let mut tracker = navi_tracker_from(GamepadConfig::default());
        for (code, value) in events {
            tracker.update(&key(code, value));
        }
        let state = tracker.learning_state();
        renderer
            .render(1440, 900, 1, &state)
            .unwrap()
            .save_png(format!("{dir}/overlay-{name}.png"))
            .unwrap();
        if name == "l" {
            renderer
                .render(900, 700, 1, &state)
                .unwrap()
                .save_png(format!("{dir}/overlay-l-900.png"))
                .unwrap();
            renderer
                .render(900, 700, 2, &state)
                .unwrap()
                .save_png(format!("{dir}/overlay-l-scale2.png"))
                .unwrap();
        }
    }
}
