use super::*;
use crate::config::{NaviNiriAction, XhbActivation};
use crate::gamepad::test_support::{abs, key, navi_tracker_from};
use evdev::KeyCode;

fn configured() -> GamepadConfig {
    let mut config = GamepadConfig::default();
    for (set, action) in config.navi.modset.iter_mut().zip(["key.a", "key.b"]) {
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
fn multiple_held_single_activators_use_list_order_and_release_to_remaining() {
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
            // Config list order wins regardless of press order: index 0 (LB) beats index 1 (RB).
            assert_eq!(tracker.xhb.active(), Some(0));
            assert_eq!(
                tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
                keyboard(KeyCode::KEY_A, true)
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
fn modset_button_tap_reset_and_deferred_combo_member() {
    let mut config = configured();
    config.navi.modset[0]
        .bindings
        .insert("BTN_START".into(), "key.z".into());
    let mut tracker = navi_tracker_from(config);
    tracker.update(&key(KeyCode::BTN_TL, 1));
    assert!(tracker.update(&key(KeyCode::BTN_TL, 0)).is_empty());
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
fn pedals_stay_active_with_button_and_trigger_modsets() {
    use crate::config::GamepadModsetConfig;
    for set in [1, 2] {
        let mut config = configured();
        // Put a single-trigger monitor modset first so list order selects it when pulled.
        config.navi.modset.insert(
            0,
            GamepadModsetConfig {
                name: "Monitors".into(),
                activator: vec!["ABS_Z".into()],
                bindings: [("BTN_DPAD_LEFT".into(), "niri.focus-monitor-prev".into())].into(),
            },
        );
        config.navi.pointer.accel.smoothing_ms = 0.0;
        config.navi.pointer.scroll_accel.smoothing_ms = 0.0;
        config.navi.pointer.accel.decel_floor = 0.0;
        config.navi.pointer.scroll_accel.decel_floor = 0.0;
        let mut tracker = navi_tracker_from(config);
        match set {
            1 => {
                tracker.update(&key(KeyCode::BTN_TL, 1));
            }
            _ => {
                tracker.update(&key(KeyCode::BTN_TR, 1));
            }
        }
        assert_eq!(tracker.xhb.active(), Some(set));
        tracker.update(&abs(AbsoluteAxisCode::ABS_X, 24000));
        tracker.update(&abs(AbsoluteAxisCode::ABS_RY, 24000));
        let tick = |tracker: &mut NaviTracker| {
            let now = Instant::now();
            tracker.last_tick = Some(now - Duration::from_millis(20));
            tracker.tick(now)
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
        assert_eq!(
            tracker.xhb.active(),
            Some(0),
            "earlier trigger modset wins by config list order while button activator is also held"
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
    let now = Instant::now();
    tracker.last_tick = Some(now - Duration::from_millis(20));
    assert!(
        matches!(tracker.tick(now).as_slice(), [GamepadEvent::PointerMotion { dx, dy }] if *dx > 0.0 && *dy == 0.0)
    );
    tracker.update(&key(KeyCode::BTN_DPAD_UP, 0));
    assert!(tracker.tick(now + Duration::from_millis(20)).is_empty());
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
fn custom_activators_use_list_order_and_direct_base_fallback() {
    use crate::config::GamepadModsetConfig;
    let entry = |name: &str, input: &str, bindings: &[(&str, &str)]| GamepadModsetConfig {
        name: name.into(),
        activator: vec![input.into()],
        bindings: bindings
            .iter()
            .map(|(code, action)| ((*code).into(), (*action).into()))
            .collect(),
    };
    let mut config = GamepadConfig::default();
    config.navi.modset = vec![
        entry("First", "BTN_WEST", &[("BTN_SOUTH", "key.a")]),
        entry(
            "Second",
            "BTN_NORTH",
            &[("BTN_SOUTH", "key.b"), ("BTN_EAST", "key.c")],
        ),
        entry("Third", "BTN_THUMBL", &[("BTN_SOUTH", "key.d")]),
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
    // Press in reverse config order (Third -> Second -> First): earliest in config list wins.
    let mut tracker = navi_tracker_from(config);
    for (input, expected) in [
        (KeyCode::BTN_THUMBL, 2),
        (KeyCode::BTN_NORTH, 1),
        (KeyCode::BTN_WEST, 0),
    ] {
        tracker.update(&key(input, 1));
        assert_eq!(tracker.xhb.active(), Some(expected));
    }
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
        keyboard(KeyCode::KEY_A, true),
        "list order wins, not press order"
    );
    tracker.update(&key(KeyCode::BTN_SOUTH, 0));
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_EAST, 1)),
        keyboard(KeyCode::KEY_E, true),
        "unbound button in winning modset falls back to Base, skipping other held modsets"
    );
    tracker.update(&key(KeyCode::BTN_EAST, 0));
    // Releasing index 0 falls back to index 1 (next held modset in config order).
    tracker.update(&key(KeyCode::BTN_WEST, 0));
    assert_eq!(tracker.xhb.active(), Some(1));
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_EAST, 1)),
        keyboard(KeyCode::KEY_C, true)
    );
}

#[test]
fn trigger_activators_never_latch_and_unconfigured_axes_do_not_cancel_a_tap() {
    use crate::config::GamepadModsetConfig;
    for mode in [XhbActivation::Toggle, XhbActivation::Mixed] {
        for axis in [AbsoluteAxisCode::ABS_Z, AbsoluteAxisCode::ABS_RZ] {
            let name = if axis == AbsoluteAxisCode::ABS_Z {
                "ABS_Z"
            } else {
                "ABS_RZ"
            };
            let mut config = GamepadConfig::default();
            config.navi.xhb.activation = mode;
            config.navi.modset = vec![GamepadModsetConfig {
                name: "Trigger".into(),
                activator: vec![name.into()],
                bindings: Default::default(),
            }];
            let mut tracker = navi_tracker_from(config);
            tracker.update(&abs(axis, 255));
            assert_eq!(tracker.xhb.active(), Some(0));
            tracker.update(&abs(axis, 0));
            assert_eq!(tracker.xhb.active(), None, "{mode:?} {name}");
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
fn modsets_and_pedals_dispatch_then_reset_to_base() {
    use crate::config::GamepadModsetConfig;
    for (events, expected) in [
        (vec![KeyCode::BTN_TL], KeyCode::KEY_A),
        (vec![KeyCode::BTN_TR], KeyCode::KEY_B),
        (vec![KeyCode::BTN_TL, KeyCode::BTN_TR], KeyCode::KEY_A),
        (vec![KeyCode::BTN_TR, KeyCode::BTN_TL], KeyCode::KEY_A),
    ] {
        let mut config = configured();
        config.navi.modset.insert(
            0,
            GamepadModsetConfig {
                name: "Trigger".into(),
                activator: vec!["ABS_Z".into()],
                bindings: [("BTN_SOUTH".into(), "key.g".into())].into(),
            },
        );
        let mut tracker = navi_tracker_from(config);
        for code in events {
            tracker.update(&key(code, 1));
        }
        for pedals in [false, true] {
            if pedals {
                tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
            }
            let expected = if pedals { KeyCode::KEY_G } else { expected };
            assert_eq!(
                tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
                keyboard(expected, true)
            );
            assert_eq!(
                tracker.update(&key(KeyCode::BTN_SOUTH, 0)),
                keyboard(expected, false)
            );
        }
        tracker.reset();
        assert_eq!(tracker.xhb.active(), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
            vec![GamepadEvent::PointerButton {
                button: KeyCode::BTN_LEFT.0,
                pressed: true,
            }]
        );
    }
}

#[test]
fn holding_multiple_activators_alone_suppresses_all_base_taps_and_latches() {
    use crate::config::GamepadModsetConfig;
    for mode in [
        XhbActivation::Hold,
        XhbActivation::Toggle,
        XhbActivation::Mixed,
    ] {
        for (release_first, release_second) in [
            (KeyCode::BTN_TL, KeyCode::BTN_TR),
            (KeyCode::BTN_TR, KeyCode::BTN_TL),
        ] {
            let mut config = configured();
            config.navi.xhb.activation = mode;
            let mut tracker = navi_tracker_from(config);
            let at = Duration::from_millis;
            assert!(
                tracker
                    .update_at(&key(KeyCode::BTN_TL, 1), at(1000))
                    .is_empty()
            );
            assert!(
                tracker
                    .update_at(&key(KeyCode::BTN_TR, 1), at(1005))
                    .is_empty()
            );
            assert_eq!(tracker.xhb.active(), Some(0));
            assert!(
                tracker
                    .update_at(&key(release_first, 0), at(1010))
                    .is_empty(),
                "{mode:?}: first released activator must not emit Base tap"
            );
            assert!(
                tracker
                    .update_at(&key(release_second, 0), at(1015))
                    .is_empty(),
                "{mode:?}: second released activator must not emit Base tap"
            );
            assert_eq!(
                tracker.xhb.active(),
                None,
                "{mode:?}: holding multiple activators must not latch"
            );
        }

        // Three separate single-activator modsets held together suppress all three Base taps.
        let mut config = GamepadConfig::default();
        config.navi.xhb.activation = mode;
        config
            .navi
            .bindings
            .insert("BTN_WEST".into(), "key.w".into());
        config
            .navi
            .bindings
            .insert("BTN_NORTH".into(), "key.n".into());
        config
            .navi
            .bindings
            .insert("BTN_THUMBL".into(), "key.l".into());
        config.navi.modset = vec![
            GamepadModsetConfig {
                name: "West".into(),
                activator: vec!["BTN_WEST".into()],
                bindings: Default::default(),
            },
            GamepadModsetConfig {
                name: "North".into(),
                activator: vec!["BTN_NORTH".into()],
                bindings: Default::default(),
            },
            GamepadModsetConfig {
                name: "ThumbL".into(),
                activator: vec!["BTN_THUMBL".into()],
                bindings: Default::default(),
            },
        ];
        let mut tracker = navi_tracker_from(config);
        let at = Duration::from_millis;
        for (idx, code) in [KeyCode::BTN_WEST, KeyCode::BTN_NORTH, KeyCode::BTN_THUMBL]
            .into_iter()
            .enumerate()
        {
            assert!(
                tracker
                    .update_at(&key(code, 1), at(2000 + idx as u64 * 5))
                    .is_empty()
            );
        }
        assert_eq!(tracker.xhb.active(), Some(0));
        for (idx, code) in [KeyCode::BTN_NORTH, KeyCode::BTN_THUMBL, KeyCode::BTN_WEST]
            .into_iter()
            .enumerate()
        {
            assert!(
                tracker
                    .update_at(&key(code, 0), at(2020 + idx as u64 * 5))
                    .is_empty(),
                "{mode:?}: releasing {code:?} in 3-activator hold must not tap"
            );
        }
        assert_eq!(tracker.xhb.active(), None);
    }
}

#[test]
fn unbound_button_during_activation_suppresses_base_tap_and_latch() {
    for mode in [
        XhbActivation::Hold,
        XhbActivation::Toggle,
        XhbActivation::Mixed,
    ] {
        let mut config = configured();
        config.navi.xhb.activation = mode;
        // Ensure BTN_THUMBL is unbound in both Base and every modset.
        assert!(!config.navi.bindings.contains_key("BTN_THUMBL"));
        assert!(
            config
                .navi
                .modset
                .iter()
                .all(|set| !set.bindings.contains_key("BTN_THUMBL"))
        );
        let mut tracker = navi_tracker_from(config);
        let at = Duration::from_millis;
        assert!(
            tracker
                .update_at(&key(KeyCode::BTN_TL, 1), at(1000))
                .is_empty()
        );
        assert_eq!(tracker.xhb.active(), Some(0));
        assert!(
            tracker
                .update_at(&key(KeyCode::BTN_THUMBL, 1), at(1010))
                .is_empty()
        );
        assert!(
            tracker
                .update_at(&key(KeyCode::BTN_THUMBL, 0), at(1015))
                .is_empty()
        );
        assert!(
            tracker
                .update_at(&key(KeyCode::BTN_TL, 0), at(1020))
                .is_empty(),
            "{mode:?}: unbound button press must suppress activator Base tap"
        );
        assert_eq!(
            tracker.xhb.active(),
            None,
            "{mode:?}: unbound button press must prevent latching"
        );
    }
}

#[test]
fn unused_activator_release_emits_nothing_and_mixed_obeys_tap_ms_boundary() {
    let at = Duration::from_millis;
    // A mod button only holds its modset: no release ever emits an action.
    let side_tap: Vec<GamepadEvent> = Vec::new();
    let extra_tap: Vec<GamepadEvent> = Vec::new();

    // Hold: never latches.
    {
        let mut tracker = navi_tracker_from(configured());
        assert!(
            tracker
                .update_at(&key(KeyCode::BTN_TL, 1), at(1000))
                .is_empty()
        );
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1010)),
            side_tap
        );
        assert_eq!(tracker.xhb.active(), None);
    }

    // Toggle: latch, long-press switch (> tap_ms), and unlatch.
    {
        let mut config = configured();
        config.navi.xhb.activation = XhbActivation::Toggle;
        let mut tracker = navi_tracker_from(config);
        assert!(
            tracker
                .update_at(&key(KeyCode::BTN_TL, 1), at(1000))
                .is_empty()
        );
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1010)),
            side_tap
        );
        assert_eq!(tracker.xhb.active(), Some(0));

        // Toggle has no tap_ms cap: a 450 ms clean press still switches the latch.
        assert!(
            tracker
                .update_at(&key(KeyCode::BTN_TR, 1), at(2000))
                .is_empty()
        );
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_TR, 0), at(2450)),
            extra_tap
        );
        assert_eq!(tracker.xhb.active(), Some(1));

        // Same-button clean tap clears the latch.
        assert!(
            tracker
                .update_at(&key(KeyCode::BTN_TR, 1), at(3000))
                .is_empty()
        );
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_TR, 0), at(3020)),
            extra_tap
        );
        assert_eq!(tracker.xhb.active(), None);
    }

    // Mixed: exact boundary tap_ms vs tap_ms + 1 for default (280 ms) and minimum (150 ms).
    for tap_ms in [280_u64, 150_u64] {
        let mut config = configured();
        config.navi.xhb.activation = XhbActivation::Mixed;
        config.navi.xhb.tap_ms = tap_ms;
        let mut tracker = navi_tracker_from(config);

        // Long press at tap_ms + 1 does NOT latch.
        assert!(
            tracker
                .update_at(&key(KeyCode::BTN_TL, 1), at(1000))
                .is_empty()
        );
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1000 + tap_ms + 1)),
            side_tap
        );
        assert_eq!(
            tracker.xhb.active(),
            None,
            "tap_ms={tap_ms}: duration {} must not latch",
            tap_ms + 1
        );

        // Clean tap at exact tap_ms latches.
        assert!(
            tracker
                .update_at(&key(KeyCode::BTN_TL, 1), at(2000))
                .is_empty()
        );
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_TL, 0), at(2000 + tap_ms)),
            side_tap
        );
        assert_eq!(
            tracker.xhb.active(),
            Some(0),
            "tap_ms={tap_ms}: exact boundary must latch"
        );

        // Clean tap of other single-button activator switches latch.
        assert!(
            tracker
                .update_at(&key(KeyCode::BTN_TR, 1), at(3000))
                .is_empty()
        );
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_TR, 0), at(3000 + tap_ms)),
            extra_tap
        );
        assert_eq!(tracker.xhb.active(), Some(1));

        // Clean tap of latched activator clears latch.
        assert!(
            tracker
                .update_at(&key(KeyCode::BTN_TR, 1), at(4000))
                .is_empty()
        );
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_TR, 0), at(4000 + tap_ms)),
            extra_tap
        );
        assert_eq!(tracker.xhb.active(), None);
    }
}

#[test]
fn physical_match_overrides_latch_and_return_after_action_keeps_physical_hold() {
    use crate::config::GamepadModsetConfig;
    let at = Duration::from_millis;
    for mode in [XhbActivation::Toggle, XhbActivation::Mixed] {
        let mut config = configured();
        config.navi.xhb.activation = mode;
        config.navi.modset.push(GamepadModsetConfig {
            name: "Trigger".into(),
            activator: vec!["ABS_Z".into()],
            bindings: [("BTN_SOUTH".into(), "key.g".into())].into(),
        });
        let mut tracker = navi_tracker_from(config);

        // Latch LB (modset 0).
        tracker.update_at(&key(KeyCode::BTN_TL, 1), at(1000));
        tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1010));
        assert_eq!(tracker.xhb.active(), Some(0));

        // Physical trigger-axis match (modset 2) overrides latch, then restores latch on release.
        tracker.update_at(&abs(AbsoluteAxisCode::ABS_Z, 255), at(1020));
        assert_eq!(tracker.xhb.active(), Some(2));
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), at(1025)),
            keyboard(KeyCode::KEY_G, true)
        );
        tracker.update_at(&key(KeyCode::BTN_SOUTH, 0), at(1030));
        tracker.update_at(&abs(AbsoluteAxisCode::ABS_Z, 0), at(1035));
        assert_eq!(tracker.xhb.active(), Some(0));

        // Physical RB chord overrides latch, and releasing RB after chord preserves the LB latch.
        tracker.update_at(&key(KeyCode::BTN_TR, 1), at(1040));
        assert_eq!(tracker.xhb.active(), Some(1));
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), at(1045)),
            keyboard(KeyCode::KEY_B, true)
        );
        tracker.update_at(&key(KeyCode::BTN_SOUTH, 0), at(1050));
        tracker.update_at(&key(KeyCode::BTN_TR, 0), at(1055));
        assert_eq!(tracker.xhb.active(), Some(0));

        // With return_after_action = true in Toggle/Mixed, a physically held activator stays active.
        let mut ret_config = configured();
        ret_config.navi.xhb.activation = mode;
        ret_config.navi.xhb.return_after_action = true;
        let mut ret_tracker = navi_tracker_from(ret_config);
        ret_tracker.update_at(&key(KeyCode::BTN_TL, 1), at(2000));
        assert_eq!(ret_tracker.xhb.active(), Some(0));
        assert_eq!(
            ret_tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), at(2010)),
            keyboard(KeyCode::KEY_A, true)
        );
        assert_eq!(
            ret_tracker.xhb.active(),
            Some(0),
            "{mode:?}: return_after_action must not clear a physically held activator"
        );
        ret_tracker.update_at(&key(KeyCode::BTN_SOUTH, 0), at(2020));
        ret_tracker.update_at(&key(KeyCode::BTN_TL, 0), at(2030));
        assert_eq!(ret_tracker.xhb.active(), None);
    }
}

#[test]
fn trigger_threshold_boundary_and_list_order_with_button_modset() {
    use crate::config::GamepadModsetConfig;
    let entry = |name: &str, input: &str, action: &str| GamepadModsetConfig {
        name: name.into(),
        activator: vec![input.into()],
        bindings: [("BTN_SOUTH".into(), action.into())].into(),
    };
    let ranges = HashMap::from([(AbsoluteAxisCode::ABS_Z.0, (0, 100))]);
    for mode in [
        XhbActivation::Hold,
        XhbActivation::Toggle,
        XhbActivation::Mixed,
    ] {
        let mut config = GamepadConfig::default();
        config.navi.xhb.activation = mode;
        config.navi.pointer.trigger_threshold = 0.5;
        config.navi.modset = vec![
            entry("Button", "BTN_TL", "key.a"),
            entry("Trigger", "ABS_Z", "key.b"),
        ];
        let runtime = Arc::new(NaviRuntime::from_config(&config).unwrap());
        let mut tracker = NaviTracker::new(runtime, ranges.clone());

        // Below threshold (0.49 < 0.5): inactive, uses Base.
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 49));
        assert_eq!(tracker.xhb.active(), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
            vec![GamepadEvent::PointerButton {
                button: KeyCode::BTN_LEFT.0,
                pressed: true,
            }]
        );
        tracker.update(&key(KeyCode::BTN_SOUTH, 0));

        // At threshold (0.50 >= 0.5): activates single trigger modset.
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 50));
        assert_eq!(tracker.xhb.active(), Some(1));
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
            keyboard(KeyCode::KEY_B, true)
        );
        tracker.update(&key(KeyCode::BTN_SOUTH, 0));

        // Dropping back below threshold (0.49) deactivates trigger modset cleanly without latching.
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 49));
        assert_eq!(tracker.xhb.active(), None);

        // Holding both Button (index 0) and Trigger (index 1): config list order picks index 0.
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 50));
        assert_eq!(tracker.xhb.active(), Some(1));
        tracker.update(&key(KeyCode::BTN_TL, 1));
        assert_eq!(tracker.xhb.active(), Some(0));
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
            keyboard(KeyCode::KEY_A, true)
        );
        tracker.update(&key(KeyCode::BTN_SOUTH, 0));

        // Releasing Button falls back to remaining held Trigger modset [1].
        tracker.update(&key(KeyCode::BTN_TL, 0));
        assert_eq!(tracker.xhb.active(), Some(1));
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
            keyboard(KeyCode::KEY_B, true)
        );
        tracker.update(&key(KeyCode::BTN_SOUTH, 0));

        // Releasing Trigger returns to Base and never latches.
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 49));
        assert_eq!(
            tracker.xhb.active(),
            None,
            "{mode:?}: trigger modset must not latch"
        );

        // Holding Trigger + Button alone without a third button also never latches or taps.
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 50));
        tracker.update(&key(KeyCode::BTN_TL, 1));
        assert_eq!(tracker.xhb.active(), Some(0));
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 0));
        assert_eq!(tracker.xhb.active(), Some(0));
        tracker.update(&key(KeyCode::BTN_TL, 0));
        assert_eq!(
            tracker.xhb.active(),
            None,
            "{mode:?}: trigger+button simultaneous hold must never latch"
        );
    }
}

#[test]
fn disabled_xhb_disables_all_modsets_triggers_latches_and_deferral() {
    use crate::config::GamepadModsetConfig;
    for mode in [
        XhbActivation::Hold,
        XhbActivation::Toggle,
        XhbActivation::Mixed,
    ] {
        let mut config = configured();
        config.navi.modset.push(GamepadModsetConfig {
            name: "Trigger".into(),
            activator: vec!["ABS_Z".into()],
            bindings: [("BTN_DPAD_LEFT".into(), "niri.focus-monitor-prev".into())].into(),
        });
        config.navi.xhb.enabled = false;
        config.navi.xhb.activation = mode;
        config
            .navi
            .bindings
            .insert("BTN_TL".into(), "pointer.back".into());
        let mut tracker = navi_tracker_from(config);

        // With xhb disabled, BTN_TL is an ordinary button: its Base
        // pointer.back fires on press (not deferred).
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_TL, 1)),
            vec![GamepadEvent::PointerButton {
                button: KeyCode::BTN_SIDE.0,
                pressed: true,
            }]
        );
        assert_eq!(tracker.xhb.active(), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
            vec![GamepadEvent::PointerButton {
                button: KeyCode::BTN_LEFT.0,
                pressed: true,
            }]
        );
        tracker.update(&key(KeyCode::BTN_SOUTH, 0));
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_TL, 0)),
            vec![GamepadEvent::PointerButton {
                button: KeyCode::BTN_SIDE.0,
                pressed: false,
            }]
        );
        assert_eq!(tracker.xhb.active(), None);

        // Trigger-axis modsets are also disabled.
        tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
        assert_eq!(tracker.xhb.active(), None);
        assert_eq!(
            tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 1)),
            keyboard(KeyCode::KEY_LEFT, true)
        );
    }
}

#[test]
fn chord_of_modset_keys_wins_while_all_are_held_and_never_latches() {
    use crate::config::GamepadModsetConfig;
    let at = Duration::from_millis;
    for mode in [
        XhbActivation::Hold,
        XhbActivation::Toggle,
        XhbActivation::Mixed,
    ] {
        let mut config = configured();
        config.navi.xhb.activation = mode;
        config.navi.modset.push(GamepadModsetConfig {
            name: String::new(),
            activator: vec!["BTN_TL".into(), "BTN_TR".into()],
            bindings: [("BTN_SOUTH".into(), "key.c".into())].into(),
        });
        let mut tracker = navi_tracker_from(config);
        tracker.update_at(&key(KeyCode::BTN_TL, 1), at(1000));
        assert_eq!(tracker.xhb.active(), Some(0), "{mode:?}: LB alone");
        tracker.update_at(&key(KeyCode::BTN_TR, 1), at(1010));
        assert_eq!(tracker.xhb.active(), Some(2), "{mode:?}: the chord wins");
        assert_eq!(
            tracker.update_at(&key(KeyCode::BTN_SOUTH, 1), at(1020)),
            keyboard(KeyCode::KEY_C, true)
        );
        tracker.update_at(&key(KeyCode::BTN_SOUTH, 0), at(1030));
        tracker.update_at(&key(KeyCode::BTN_TR, 0), at(1040));
        assert_eq!(tracker.xhb.active(), Some(0), "{mode:?}: back to LB");
        tracker.update_at(&key(KeyCode::BTN_TL, 0), at(1050));
        assert_eq!(
            tracker.xhb.active(),
            None,
            "{mode:?}: a chord never latches"
        );
    }
}
