use super::*;
use crate::config::{NaviNiriAction, XhbActivation};
use crate::gamepad::test_support::{abs, key, navi_tracker_from};
use evdev::KeyCode;

fn configured() -> GamepadConfig {
    let mut config = GamepadConfig::default();
    for (set, action) in config
        .navi
        .modset
        .iter_mut()
        .zip(["key.a", "key.b", "key.g", "key.e"])
    {
        set.bindings.insert("BTN_SOUTH".into(), action.into());
    }
    config
}

fn keyboard(code: KeyCode, pressed: bool) -> Vec<GamepadEvent> {
    vec![GamepadEvent::Keyboard {
        code: code.0,
        pressed,
    }]
}

#[test]
fn composed_modset_is_order_independent_in_every_mode_and_releases_to_remaining() {
    for mode in [
        XhbActivation::Hold,
        XhbActivation::Toggle,
        XhbActivation::Mixed,
    ] {
        for (first, other, single, remaining) in [
            (
                KeyCode::BTN_TL,
                KeyCode::BTN_TR,
                KeyCode::KEY_A,
                KeyCode::KEY_B,
            ),
            (
                KeyCode::BTN_TR,
                KeyCode::BTN_TL,
                KeyCode::KEY_B,
                KeyCode::KEY_A,
            ),
        ] {
            let mut config = configured();
            config.navi.xhb.activation = mode;
            let mut tracker = navi_tracker_from(config);
            tracker.update(&key(first, 1));
            assert_eq!(
                tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
                keyboard(single, true)
            );
            tracker.update(&key(KeyCode::BTN_SOUTH, 0));
            tracker.update(&key(other, 1));
            assert_eq!(tracker.xhb.active(), Some(3));
            assert_eq!(
                tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
                keyboard(KeyCode::KEY_E, true)
            );
            tracker.update(&key(KeyCode::BTN_SOUTH, 0));
            tracker.update(&key(first, 0));
            assert_eq!(
                tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
                keyboard(remaining, true)
            );
            tracker.update(&key(other, 0));
            assert_eq!(tracker.xhb.active(), None);
            assert_eq!(
                tracker.update(&key(KeyCode::BTN_SOUTH, 0)),
                keyboard(remaining, false)
            );
        }
    }
}

#[test]
fn modset_base_tap_reset_and_deferred_combo_member() {
    let mut config = configured();
    config.navi.modset[0]
        .bindings
        .insert("BTN_START".into(), "key.z".into());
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
    assert_eq!(tracker.xhb.active(), Some(0));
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
    assert_eq!(tracker.xhb.active(), Some(0));
    tracker.update(&key(KeyCode::BTN_TL, 0));
    tracker.update(&key(KeyCode::BTN_WEST, 1));
    tracker.update(&key(KeyCode::BTN_WEST, 0));
    tracker.update(&key(KeyCode::BTN_TL, 1));
    assert_eq!(tracker.xhb.active(), Some(0));
}

#[test]
fn pedals_stay_active_and_specificity_selects_monitor_modset() {
    for set in [0, 1, 3] {
        let mut config = configured();
        config.navi.pointer.accel.smoothing_ms = 0.0;
        config.navi.pointer.scroll_accel.smoothing_ms = 0.0;
        config.navi.pointer.accel.decel_floor = 0.0;
        config.navi.pointer.scroll_accel.decel_floor = 0.0;
        let mut tracker = navi_tracker_from(config);
        match set {
            0 => {
                tracker.update(&key(KeyCode::BTN_TL, 1));
            }
            1 => {
                tracker.update(&key(KeyCode::BTN_TR, 1));
            }
            3 => {
                tracker.update(&key(KeyCode::BTN_TL, 1));
                tracker.update(&key(KeyCode::BTN_TR, 1));
            }
            _ => {
                tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
                tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
            }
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
            tracker.xhb.active(),
            Some(2),
            "monitor actions keep their default priority even with both button activators held"
        );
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
    config.navi.modset[0]
        .bindings
        .insert("BTN_WEST".into(), "pointer.right".into());
    config.navi.modset[0]
        .bindings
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
fn disabled_modsets_use_base_bindings() {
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
fn custom_activators_use_specificity_stable_ties_and_direct_base_fallback() {
    use crate::config::GamepadModsetConfig;
    let entry = |name: &str, inputs: &[&str], bindings: &[(&str, &str)]| GamepadModsetConfig {
        name: name.into(),
        activator: inputs.iter().map(|input| (*input).into()).collect(),
        bindings: bindings
            .iter()
            .map(|(code, action)| ((*code).into(), (*action).into()))
            .collect(),
    };
    let mut config = GamepadConfig::default();
    config.navi.modset = vec![
        entry(
            "Custom",
            &["BTN_WEST"],
            &[("BTN_SOUTH", "key.a"), ("BTN_EAST", "key.c")],
        ),
        entry(
            "Pair",
            &["BTN_WEST", "BTN_NORTH"],
            &[("BTN_SOUTH", "key.b")],
        ),
        entry(
            "Other pair",
            &["BTN_WEST", "BTN_THUMBL"],
            &[("BTN_SOUTH", "key.d")],
        ),
        entry("Triple", &["BTN_WEST", "BTN_NORTH", "BTN_THUMBL"], &[]),
    ];
    config
        .navi
        .bindings
        .insert("BTN_EAST".into(), "key.e".into());
    config
        .navi
        .bindings
        .insert("BTN_SOUTH".into(), "key.f".into());
    assert!(
        crate::config::Config {
            gamepad: config.clone(),
            ..Default::default()
        }
        .validate()
        .is_ok()
    );
    let mut ties = config.clone();
    ties.navi.modset.truncate(3);
    let mut tracker = navi_tracker_from(config);
    for (input, expected) in [
        (KeyCode::BTN_WEST, 0),
        (KeyCode::BTN_THUMBL, 2),
        (KeyCode::BTN_NORTH, 3),
    ] {
        tracker.update(&key(input, 1));
        assert_eq!(tracker.xhb.active(), Some(expected));
    }
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
        keyboard(KeyCode::KEY_F, true)
    );
    tracker.update(&key(KeyCode::BTN_SOUTH, 0));
    let mut tracker = navi_tracker_from(ties);
    for input in [KeyCode::BTN_THUMBL, KeyCode::BTN_NORTH, KeyCode::BTN_WEST] {
        tracker.update(&key(input, 1));
    }
    assert_eq!(
        tracker.xhb.active(),
        Some(1),
        "list order breaks a tie, not press order"
    );
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_EAST, 1)),
        keyboard(KeyCode::KEY_E, true),
        "unbound pair skips the single entry"
    );
}

#[test]
fn composed_and_trigger_activators_never_latch_and_unconfigured_axes_do_not_cancel_a_tap() {
    use crate::config::GamepadModsetConfig;
    for mode in [XhbActivation::Toggle, XhbActivation::Mixed] {
        for inputs in [
            vec!["BTN_WEST", "BTN_NORTH"],
            vec!["BTN_WEST", "ABS_Z"],
            vec!["ABS_Z"],
        ] {
            let mut config = GamepadConfig::default();
            config.navi.xhb.activation = mode;
            config.navi.modset = vec![GamepadModsetConfig {
                name: "Custom".into(),
                activator: inputs.iter().map(|input| (*input).into()).collect(),
                bindings: Default::default(),
            }];
            let mut tracker = navi_tracker_from(config);
            for input in &inputs {
                if *input == "ABS_Z" {
                    tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
                } else {
                    tracker.update(&key(
                        if *input == "BTN_WEST" {
                            KeyCode::BTN_WEST
                        } else {
                            KeyCode::BTN_NORTH
                        },
                        1,
                    ));
                }
            }
            assert_eq!(tracker.xhb.active(), Some(0));
            tracker.update(&key(KeyCode::BTN_WEST, 0));
            tracker.update(&key(KeyCode::BTN_NORTH, 0));
            tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 0));
            assert_eq!(tracker.xhb.active(), None, "{mode:?} {inputs:?}");
        }
        let mut config = configured();
        config.navi.modset.truncate(1);
        config.navi.xhb.activation = mode;
        let mut tracker = navi_tracker_from(config);
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
        tracker.update(&key(KeyCode::BTN_TL, 1));
        tracker.update(&key(KeyCode::BTN_TL, 0));
        assert_eq!(tracker.xhb.active(), Some(0));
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
    assert_eq!(tracker.xhb.active(), Some(0));
    assert_eq!(tracker.learning_state().active, Some(0));
    assert_eq!(
        tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), at(1020)),
        keyboard(KeyCode::KEY_A, true)
    );
    tracker.update_at(&key(KeyCode::BTN_SOUTH, 0), at(1030));
    // Actions do not clear a latch by default.
    assert_eq!(tracker.xhb.active(), Some(0));

    tracker.update_at(&key(KeyCode::BTN_TR, 1), at(1040));
    assert_eq!(tracker.xhb.active(), Some(1));
    tracker.update_at(&key(KeyCode::BTN_TR, 0), at(1050));
    assert_eq!(tracker.xhb.active(), Some(1));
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
    assert_eq!(tracker.xhb.active(), Some(0));
    assert_eq!(tracker.learning_state().active, Some(0));
    tracker.update_at(&key(KeyCode::BTN_TL, 1), at(1520));
    tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1530));
    assert_eq!(tracker.xhb.active(), None);
}

#[test]
fn return_after_action_clears_latches() {
    let at = Duration::from_millis;
    for mode in [XhbActivation::Toggle, XhbActivation::Mixed] {
        let mut config = configured();
        config.navi.xhb.activation = mode;
        config.navi.xhb.return_after_action = true;
        let mut tracker = navi_tracker_from(config);
        tracker.update_at(&key(KeyCode::BTN_TL, 1), at(2000));
        tracker.update_at(&key(KeyCode::BTN_TL, 0), at(2010));
        assert_eq!(tracker.xhb.active(), Some(0));
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_WEST, 1), at(2012)),
            vec![GamepadEvent::PointerButton {
                button: KeyCode::BTN_MIDDLE.0,
                pressed: true
            }]
        );
        assert_eq!(
            tracker.xhb.active(),
            Some(0),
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
fn return_after_action_waits_for_a_deferred_tap_and_keeps_a_consumed_combo() {
    for mode in [XhbActivation::Toggle, XhbActivation::Mixed] {
        for used in [false, true] {
            let mut config = configured();
            config.navi.xhb.activation = mode;
            config.navi.xhb.return_after_action = true;
            config.navi.modset[0]
                .bindings
                .insert("BTN_START".into(), "key.z".into());
            config.open_combo = vec!["BTN_START".into(), "BTN_SELECT".into()];
            let mut tracker = navi_tracker_from(config);
            tracker.update(&key(KeyCode::BTN_TL, 1));
            tracker.update(&key(KeyCode::BTN_TL, 0));
            assert!(tracker.update(&key(KeyCode::BTN_START, 1)).is_empty());
            assert_eq!(
                tracker.xhb.active(),
                Some(0),
                "{mode:?}: no action has run yet"
            );
            if used {
                assert_eq!(
                    tracker.update(&key(KeyCode::BTN_SELECT, 1)),
                    Vec::<GamepadEvent>::new()
                );
                tracker.update(&key(KeyCode::BTN_SELECT, 0));
            }
            let released = tracker.update(&key(KeyCode::BTN_START, 0));
            if used {
                assert!(released.is_empty(), "used combo must not tap");
                assert_eq!(
                    tracker.xhb.active(),
                    Some(0),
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
fn learning_active_slots_match_dispatch_with_modsets_pedals_and_reset() {
    use niri_xmb::xhb_grid::CODES;
    for events in [
        vec![(KeyCode::BTN_TL, 1)],
        vec![(KeyCode::BTN_TR, 1)],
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
            assert!(state.active.is_some());
            for (index, code) in CODES.into_iter().enumerate() {
                let code = gamepad_button_code(code).unwrap();
                assert_eq!(
                    state.slots[index],
                    tracker.action_for(code),
                    "{} {code}",
                    state.label
                );
            }
        }
        tracker.reset();
        assert_eq!(tracker.learning_state().active, None);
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
        ("single", vec![(KeyCode::BTN_TL, 1)]),
        (
            "custom",
            vec![(KeyCode::BTN_WEST, 1), (KeyCode::BTN_NORTH, 1)],
        ),
        ("composed", vec![(KeyCode::BTN_TL, 1), (KeyCode::BTN_TR, 1)]),
        (
            "reverse-composed",
            vec![(KeyCode::BTN_TR, 1), (KeyCode::BTN_TL, 1)],
        ),
    ] {
        let config = if name == "custom" {
            crate::config::Config::from_toml_str(
                include_str!("../../tests/fixtures/modsets-custom.toml"),
                std::path::Path::new("."),
            )
            .unwrap()
            .gamepad
        } else {
            GamepadConfig::default()
        };
        let mut tracker = navi_tracker_from(config);
        for (code, value) in events {
            tracker.update(&key(code, value));
        }
        let state = tracker.learning_state();
        renderer
            .render(1440, 900, 1, &state)
            .unwrap()
            .save_png(format!("{dir}/overlay-{name}.png"))
            .unwrap();
        if name == "single" {
            renderer
                .render(900, 700, 1, &state)
                .unwrap()
                .save_png(format!("{dir}/overlay-single-900.png"))
                .unwrap();
            renderer
                .render(900, 700, 2, &state)
                .unwrap()
                .save_png(format!("{dir}/overlay-single-scale2.png"))
                .unwrap();
        }
    }
}
