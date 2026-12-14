use super::*;
use crate::config::Config;
use crate::config::tests::load_source;
use evdev::{AbsoluteAxisCode, KeyCode};
use std::collections::HashSet;

#[test]
fn scroll_only_and_modset_only_configs_are_valid_navi_input() {
    for scroll in [false, true] {
        let mut config = GamepadConfig {
            enabled: true,
            ..Default::default()
        };
        config.navi.bindings.clear();
        for set in &mut config.navi.modset {
            set.bindings.clear();
        }
        config.navi.pointer.enabled = false;
        config.navi.pointer.scroll_enabled = scroll;
        if !scroll {
            config.navi.modset[0]
                .bindings
                .insert("BTN_SOUTH".into(), "key.a".into());
        }
        assert!(
            config.validate_all().is_empty(),
            "{:?}",
            config.validate_all()
        );
    }
}

#[test]
fn gamepad_is_disabled_by_default() {
    let config = Config::default();
    assert!(!config.gamepad.enabled);
    assert_eq!(config.gamepad.preset, GamepadPreset::None);
    assert!(config.gamepad.devices.is_empty());
    assert_eq!(config.gamepad.popup, default_popup_bindings());
    assert!(!config.gamepad.popup.is_empty());
    assert!(config.gamepad.open_combo.is_empty());
    assert_eq!(config.gamepad.mode.default, GamepadMode::Game);
    assert!(config.gamepad.navi.pointer.enabled);
    assert_eq!(config.gamepad.navi.pointer.accel.decel_floor, 0.09);
    assert_eq!(config.gamepad.navi.pointer.accel.boost_cap, 4.0);
    assert_eq!(config.gamepad.navi.pointer.scroll_accel.boost_cap, 4.0);
    assert!(config.gamepad.navi.bindings.contains_key("BTN_SOUTH"));
    assert_eq!(
        config.gamepad.navi.bindings.get("BTN_SELECT"),
        Some(&"key.esc".to_string())
    );
    assert!(!config.gamepad.navi.modset.is_empty());
    config.validate().unwrap();
}

#[test]
fn pointer_source_defaults_to_auto() {
    let pointer = GamepadPointerConfig::default();
    assert_eq!(pointer.source, PointerSource::Auto);
    assert_eq!(pointer.scroll_source, PointerSource::Auto);
    assert_eq!(pointer.scroll_curve, 1.8);

    let parsed = toml::from_str::<Config>("[gamepad.navi.pointer]\nenabled = true\n").unwrap();
    assert_eq!(parsed.gamepad.navi.pointer.source, PointerSource::Auto);
    assert_eq!(
        parsed.gamepad.navi.pointer.scroll_source,
        PointerSource::Auto
    );
    assert_eq!(parsed.gamepad.navi.pointer.scroll_curve, 1.8);
}

#[test]
fn pointer_source_parses_explicit_values_and_rejects_unknown() {
    let parsed = toml::from_str::<Config>(
        r#"
            [gamepad.navi.pointer]
            source = "dpad"
            scroll_source = "stick"
            "#,
    )
    .unwrap();
    assert_eq!(parsed.gamepad.navi.pointer.source, PointerSource::Dpad);
    assert_eq!(
        parsed.gamepad.navi.pointer.scroll_source,
        PointerSource::Stick
    );
    assert!(toml::from_str::<Config>("[gamepad.navi.pointer]\nsource = \"both\"\n").is_err());
}

#[test]
fn scroll_curve_range_is_validated() {
    let mut config = Config::default();
    assert!(config.validate().is_ok());
    for value in [0.0_f32, 0.01, 5.1, f32::NAN] {
        config.gamepad.navi.pointer.scroll_curve = value;
        assert!(
            config.validate().is_err(),
            "scroll_curve {value} must be rejected"
        );
    }
    for value in [0.05_f32, 1.0, 5.0] {
        config.gamepad.navi.pointer.scroll_curve = value;
        config.validate().unwrap();
    }
}

#[test]
fn gamepad_navi_defaults_allow_enabled_without_xmb_bindings() {
    let config = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "none"
            devices = ["/dev/input/event0"]
            "#,
        None,
    )
    .unwrap();
    assert!(config.gamepad.navi.pointer.enabled);
    assert!(!config.gamepad.navi.modset.is_empty());
}

#[test]
fn gamepad_open_combo_accepts_names_and_numeric_codes() {
    let config = load_source(
        r#"
            [gamepad]
            enabled = true
            devices = ["/dev/input/event0"]
            open_combo = ["BTN_SELECT", "0x13b"]
            "#,
        None,
    )
    .unwrap();

    assert_eq!(
        config.gamepad.open_combo_codes().unwrap(),
        HashSet::from([0x13a, 0x13b])
    );
}

#[test]
fn gamepad_open_combo_requires_two_unique_codes() {
    let error = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            devices = ["/dev/input/event0"]
            open_combo = ["BTN_SELECT"]
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("at least two"), "{error:#}");

    let error = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            devices = ["/dev/input/event0"]
            open_combo = ["BTN_SELECT", "0x13a"]
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("duplicate code"), "{error:#}");
}

#[test]
fn gamepad_navi_config_parses_and_validates() {
    let config = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.mode]
            default = "navi"
            toggle = ["BTN_MODE", "BTN_START"]
            [gamepad.navi.pointer]
            stick = "right"
            deadzone = 0.2
            [gamepad.navi.bindings]
            BTN_SOUTH = "pointer.left"
            [[gamepad.navi.modset]]
            name = "Custom"
            activator = ["BTN_TL"]
            [gamepad.navi.modset.bindings]
            BTN_DPAD_LEFT = "niri.focus-workspace-prev"
            "#,
        None,
    )
    .unwrap();

    assert_eq!(config.gamepad.mode.default, GamepadMode::Navi);
    assert_eq!(
        config.gamepad.navi.pointer.stick,
        GamepadPointerStick::Right
    );
    assert_eq!(
        parse_navi_action("niri.focus-workspace-prev").unwrap(),
        NaviAction::Niri(NaviNiriAction::FocusWorkspacePrev)
    );
    assert_eq!(
        config.gamepad.navi.bindings.get("BTN_SOUTH"),
        Some(&"pointer.left".to_string())
    );
}

#[test]
fn gamepad_navi_key_combos_parse_in_press_order() {
    let NaviAction::Key(chord) = parse_navi_action("key.leftctrl+leftshift+t").unwrap() else {
        panic!("combo parses as a key action");
    };
    assert_eq!(
        chord.codes(),
        [
            KeyCode::KEY_LEFTCTRL.0,
            KeyCode::KEY_LEFTSHIFT.0,
            KeyCode::KEY_T.0
        ]
    );
    assert_eq!(
        parse_navi_action("key.ctrl+w").unwrap(),
        parse_navi_action("key.leftctrl+w").unwrap()
    );
    for bad in [
        "key.leftctrl+",
        "key.+w",
        "key.ctrl+leftctrl",
        "key.ctrl+shift+alt+super+t",
        "key.ctrl+nosuchkey",
    ] {
        assert!(parse_navi_action(bad).is_err(), "{bad}");
    }
}

#[test]
fn gamepad_navi_keyboard_actions_parse() {
    assert_eq!(
        parse_navi_action("key.esc").unwrap(),
        NaviAction::Key(KeyChord::single(KeyCode::KEY_ESC.0))
    );
    assert_eq!(
        parse_navi_action("keyboard.enter").unwrap(),
        NaviAction::Key(KeyChord::single(KeyCode::KEY_ENTER.0))
    );
    assert_eq!(
        parse_navi_action("key.leftctrl").unwrap(),
        NaviAction::Key(KeyChord::single(KeyCode::KEY_LEFTCTRL.0))
    );
    for (action, expected) in [
        ("key.home", KeyCode::KEY_HOME),
        ("key.end", KeyCode::KEY_END),
        ("key.pageup", KeyCode::KEY_PAGEUP),
        ("key.pgup", KeyCode::KEY_PAGEUP),
        ("key.pagedown", KeyCode::KEY_PAGEDOWN),
        ("key.pgdn", KeyCode::KEY_PAGEDOWN),
        ("key.insert", KeyCode::KEY_INSERT),
        ("key.ins", KeyCode::KEY_INSERT),
        ("key.sysrq", KeyCode::KEY_SYSRQ),
        ("key.prtsc", KeyCode::KEY_SYSRQ),
        ("key.scrolllock", KeyCode::KEY_SCROLLLOCK),
        ("key.scrlk", KeyCode::KEY_SCROLLLOCK),
        ("key.pause", KeyCode::KEY_PAUSE),
        ("key.compose", KeyCode::KEY_COMPOSE),
        ("key.capslock", KeyCode::KEY_CAPSLOCK),
        ("key.numlock", KeyCode::KEY_NUMLOCK),
        ("key.kpenter", KeyCode::KEY_KPENTER),
        ("key.kpdot", KeyCode::KEY_KPDOT),
        ("key.kpslash", KeyCode::KEY_KPSLASH),
        ("key.kpasterisk", KeyCode::KEY_KPASTERISK),
    ] {
        assert_eq!(
            parse_navi_action(action).unwrap(),
            NaviAction::Key(KeyChord::single(expected.0)),
            "{action}"
        );
    }
}

#[test]
fn gamepad_navi_toggle_action_replaces_the_old_open_key() {
    assert_eq!(
        parse_navi_action("xmb.toggle").unwrap(),
        NaviAction::XmbToggle
    );
    let error = load_source(
        r#"
            [gamepad.navi.bindings]
            BTN_NORTH = "xmb.open"
            "#,
        None,
    )
    .unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("unknown gamepad navi action"), "{error}");
    assert!(error.contains("xmb.open"), "{error}");
}

#[test]
fn gamepad_navi_rejects_unknown_actions_and_modsets() {
    let error = load_source(
        r#"
            [gamepad.navi.bindings]
            BTN_SOUTH = "jump"
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("jump"), "{error:#}");

    let error = load_source(
        r#"
            [[gamepad.navi.modset]]
            name = "Invalid"
            activator = []
            [gamepad.navi.modset.bindings]
            BTN_DPAD_LEFT = "niri.focus-workspace-prev"
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("activator"), "{error:#}");
}

#[test]
fn gamepad_mode_toggle_is_validated() {
    let error = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.mode]
            toggle = ["BTN_MODE"]
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("at least two"), "{error:#}");

    let error = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            open_combo = ["BTN_SELECT", "BTN_START"]
            [gamepad.mode]
            toggle = ["BTN_SELECT", "BTN_START"]
            "#,
        None,
    )
    .unwrap_err();
    assert!(
        format!("{error:#}").contains("must differ from gamepad.open_combo"),
        "{error:#}"
    );
}

#[test]
fn gamepad_navi_rejects_invalid_pointer_ranges() {
    let error = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer]
            deadzone = 1.5
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("deadzone"), "{error:#}");
}

#[test]
fn gamepad_speed_socd_parses_all_modes() {
    for (name, expected) in [
        ("last", SpeedSocd::Last),
        ("first", SpeedSocd::First),
        ("cancel", SpeedSocd::Cancel),
        ("multiply", SpeedSocd::Multiply),
        ("prio_decel", SpeedSocd::PrioDecel),
        ("prio_accel", SpeedSocd::PrioAccel),
    ] {
        let source = format!(
            r#"
                [gamepad]
                enabled = true
                preset = "auto"
                [gamepad.navi.pointer]
                speed_socd = "{name}"
                "#
        );
        let config = load_source(&source, None).unwrap();
        assert_eq!(config.gamepad.navi.pointer.speed_socd, expected);
    }
    assert_eq!(GamepadPointerConfig::default().speed_socd, SpeedSocd::Last);
}

#[test]
fn gamepad_trigger_points_validate() {
    let config = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer]
            trigger_deadzone = 0.08
            trigger_points = [
              { pull = 0.25, output = 0.12 },
              { pull = 0.50, output = 0.35 },
              { pull = 0.75, output = 0.68 },
            ]
            "#,
        None,
    )
    .unwrap();
    assert_eq!(config.gamepad.navi.pointer.trigger_points.len(), 3);

    for points in [
        r#"trigger_points = [{ pull = 0.25, output = 0.12 }, { pull = 0.30, output = 0.20 }]"#,
        r#"trigger_points = [{ pull = 0.25, output = 0.40 }, { pull = 0.50, output = 0.20 }]"#,
        r#"trigger_points = [{ pull = 0.05, output = 0.10 }]"#,
        r#"trigger_points = [
                { pull = 0.20, output = 0.10 },
                { pull = 0.30, output = 0.20 },
                { pull = 0.40, output = 0.30 },
                { pull = 0.50, output = 0.40 },
                { pull = 0.60, output = 0.50 },
                { pull = 0.70, output = 0.60 },
            ]"#,
    ] {
        let error = load_source(
            &format!(
                r#"
                    [gamepad]
                    enabled = true
                    preset = "auto"
                    [gamepad.navi.pointer]
                    trigger_deadzone = 0.08
                    {points}
                    "#
            ),
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("trigger_points"), "{error:#}");
    }
}

#[test]
fn gamepad_trigger_shape_defaults_match_and_scroll_shape_validates() {
    let pointer = GamepadPointerConfig::default();
    assert_eq!(
        pointer.full_pull, 1.0,
        "UX-R-025: full-pull cap defaults to 1.0"
    );
    assert_eq!(
        pointer.scroll_full_pull, 1.0,
        "UX-R-025: scroll full-pull cap defaults to 1.0"
    );
    assert_eq!(pointer.scroll_trigger_deadzone, pointer.trigger_deadzone);
    assert_eq!(pointer.scroll_full_pull, pointer.full_pull);
    assert_eq!(pointer.scroll_trigger_curve, pointer.trigger_curve);
    assert_eq!(pointer.scroll_trigger_points, pointer.trigger_points);

    for (deadzone, full_pull, curve) in [(0.0, 0.5, 0.05), (0.89, 1.0, 5.0)] {
        let config = load_source(
            &format!(
                r#"
                    [gamepad]
                    enabled = true
                    preset = "auto"
                    [gamepad.navi.pointer]
                    scroll_trigger_deadzone = {deadzone}
                    scroll_full_pull = {full_pull}
                    scroll_trigger_curve = {curve}
                    "#
            ),
            None,
        )
        .unwrap();
        assert_eq!(
            config.gamepad.navi.pointer.scroll_trigger_deadzone,
            deadzone
        );
        assert_eq!(config.gamepad.navi.pointer.scroll_full_pull, full_pull);
        assert_eq!(config.gamepad.navi.pointer.scroll_trigger_curve, curve);
    }

    for (field, value) in [
        ("full_pull", "0.49"),
        ("full_pull", "0.18"),
        ("full_pull", "1.01"),
        ("scroll_trigger_deadzone", "-0.01"),
        ("scroll_trigger_deadzone", "0.91"),
        ("scroll_full_pull", "0.49"),
        ("scroll_full_pull", "0.18"),
        ("scroll_full_pull", "1.01"),
        ("scroll_trigger_curve", "0.04"),
        ("scroll_trigger_curve", "5.01"),
    ] {
        let error = load_source(
            &format!(
                r#"
                    [gamepad]
                    enabled = true
                    preset = "auto"
                    [gamepad.navi.pointer]
                    {field} = {value}
                    "#
            ),
            None,
        )
        .unwrap_err();
        assert!(
            format!("{error:#}").contains(&format!("gamepad.navi.pointer.{field}")),
            "{field}={value}: {error:#}"
        );
    }

    for field in ["trigger_points", "scroll_trigger_points"] {
        for points in [
            r#"[{ pull = 0.25, output = 0.40 }, { pull = 0.50, output = 0.20 }]"#,
            r#"[{ pull = 0.05, output = 0.10 }]"#,
            r#"[{ pull = 0.20, output = 0.10 }, { pull = 0.29, output = 0.20 }]"#,
            r#"[{ pull = 1.0, output = 0.90 }]"#,
        ] {
            let error = load_source(
                &format!(
                    r#"
                        [gamepad]
                        enabled = true
                        preset = "auto"
                        [gamepad.navi.pointer]
                        trigger_deadzone = 0.08
                        scroll_trigger_deadzone = 0.08
                        {field} = {points}
                        "#
                ),
                None,
            )
            .unwrap_err();
            assert!(
                format!("{error:#}").contains(&format!("gamepad.navi.pointer.{field}")),
                "{field}={points}: {error:#}"
            );
        }
    }

    for field in ["trigger_points", "scroll_trigger_points"] {
        let error = load_source(
            &format!(
                r#"
                    [gamepad]
                    enabled = true
                    preset = "auto"
                    [gamepad.navi.pointer]
                    trigger_deadzone = 0.08
                    scroll_trigger_deadzone = 0.08
                    {field} = [
                      {{ pull = 0.20, output = 0.10 }},
                      {{ pull = 0.30, output = 0.20 }},
                      {{ pull = 0.40, output = 0.30 }},
                      {{ pull = 0.50, output = 0.40 }},
                      {{ pull = 0.60, output = 0.50 }},
                      {{ pull = 0.70, output = 0.60 }},
                    ]
                    "#
            ),
            None,
        )
        .unwrap_err();
        assert!(
            format!("{error:#}")
                .contains(&format!("gamepad.navi.pointer.{field} supports at most 5")),
            "{field}: {error:#}"
        );
    }
}

#[test]
fn gamepad_trigger_axes_default_to_left_and_right() {
    let pointer = GamepadPointerConfig::default();
    assert_eq!(pointer.decel_axis, "ABS_Z");
    assert_eq!(pointer.accel_axis, "ABS_RZ");

    let config = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            "#,
        None,
    )
    .unwrap();
    assert_eq!(config.gamepad.navi.pointer.decel_axis, "ABS_Z");
    assert_eq!(config.gamepad.navi.pointer.accel_axis, "ABS_RZ");
}

#[test]
fn gamepad_trigger_axes_accept_a_swap_and_numeric_codes() {
    let config = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer]
            decel_axis = "ABS_RZ"
            accel_axis = "0x2"
            "#,
        None,
    )
    .unwrap();
    assert_eq!(config.gamepad.navi.pointer.decel_axis, "ABS_RZ");
    assert_eq!(config.gamepad.navi.pointer.accel_axis, "0x2");
}

#[test]
fn gamepad_pedal_inputs_accept_buttons_beside_the_triggers() {
    let config = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer]
            decel_axis = "BTN_TL"
            accel_axis = "ABS_RZ"
            "#,
        None,
    )
    .unwrap();
    let pointer = &config.gamepad.navi.pointer;
    assert_eq!(
        pedal_input(&pointer.decel_axis).unwrap(),
        PedalInput::Button(KeyCode::BTN_TL.code())
    );
    assert_eq!(
        pedal_input(&pointer.accel_axis).unwrap(),
        PedalInput::Axis(AbsoluteAxisCode::ABS_RZ.0)
    );
}

#[test]
fn gamepad_pedal_inputs_reject_unknown_duplicate_and_non_trigger_names() {
    for (decel, accel, expected) in [
        ("ABS_W", "ABS_RZ", "unknown gamepad button"),
        ("ABS_RZ", "ABS_RZ", "must name different inputs"),
        ("BTN_SOUTH", "BTN_SOUTH", "must name different inputs"),
        ("ABS_X", "ABS_RZ", "must be a trigger axis"),
    ] {
        let error = load_source(
            &format!(
                r#"
                    [gamepad]
                    enabled = true
                    preset = "auto"
                    [gamepad.navi.pointer]
                    decel_axis = "{decel}"
                    accel_axis = "{accel}"
                    "#
            ),
            None,
        )
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("decel_axis"), "{message}");
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn gamepad_navi_rejects_invalid_accel_settings() {
    let error = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer.accel]
            decel_floor = -0.1
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("decel_floor"), "{error:#}");

    let error = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer.scroll_accel]
            boost_cap = 0.5
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("boost_cap"), "{error:#}");

    let error = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer]
            trigger_curve = 10.0
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("trigger_curve"), "{error:#}");

    let error = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer.accel]
            boost_cap = 100.5
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("boost_cap"), "{error:#}");
}

#[test]
fn gamepad_navi_rejects_out_of_range_brake_floor() {
    for floor in ["-0.1", "1.1"] {
        let error = load_source(
            &format!(
                r#"
                    [gamepad]
                    enabled = true
                    preset = "auto"
                    [gamepad.navi.pointer.scroll_accel]
                    decel_floor = {floor}
                    "#
            ),
            None,
        )
        .unwrap_err();
        assert!(
            format!("{error:#}")
                .contains("gamepad.navi.pointer.scroll_accel.decel_floor must be between 0 and 1"),
            "{floor}: {error:#}"
        );
    }
}

#[test]
fn gamepad_navi_accepts_zero_floor_and_large_gas() {
    let config = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer.accel]
            decel_floor = 0.0
            boost_cap = 100.0
            [gamepad.navi.pointer.scroll_accel]
            decel_floor = 1.0
            boost_cap = 100.0
            "#,
        None,
    )
    .expect("0.0 and 1.0 floors and a 100.0 cap are valid");
    let pointer = &config.gamepad.navi.pointer;
    assert_eq!(pointer.accel.decel_floor, 0.0);
    assert_eq!(pointer.scroll_accel.decel_floor, 1.0);
    assert_eq!(pointer.scroll_accel.boost_cap, 100.0);
}

#[test]
fn gamepad_rejects_unknown_presets() {
    let error = toml::from_str::<Config>(
        r#"
            [gamepad]
            preset = "nope"
            "#,
    )
    .unwrap_err();
    assert!(format!("{error}").contains("nope"), "{error}");
}

#[test]
fn gamepad_rejects_relative_device_paths() {
    let error = load_source(
        r#"
            [gamepad]
            enabled = true
            devices = ["event0"]
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("absolute"), "{error:#}");
}

#[test]
fn controller_studio_enabled_compatibility_matrix() {
    // Missing file defaults to gamepad.enabled = false.
    let missing = std::env::temp_dir().join(format!(
        "niri-xmb-missing-gamepad-{}.toml",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&missing);
    let from_missing = Config::load(&missing).unwrap();
    assert!(!from_missing.gamepad.enabled);

    for (text, enabled) in [
        ("", false),
        ("[gamepad]", false),
        ("[gamepad]\nenabled = true", true),
        ("[gamepad]\nenabled = false", false),
    ] {
        let config: Config = toml::from_str(text).unwrap();
        assert_eq!(config.gamepad.enabled, enabled, "{text}");
        assert_eq!(config.gamepad.mode.default, GamepadMode::Game);
        assert!(config.gamepad.devices.is_empty());

        let loaded = load_source(text, None).unwrap();
        assert_eq!(loaded.gamepad.enabled, enabled, "load_source: {text}");
    }
}

#[test]
fn hints_and_rescue_defaults_round_trip_without_touching_user_bindings() {
    for hints in ["auto", "xbox", "playstation", "nintendo"] {
        let config: Config = toml::from_str(&format!("[gamepad]\nbutton_glyphs = '{hints}'\nrescue_combo = false\n[gamepad.navi.bindings]\nBTN_SOUTH = 'key.f8'")).unwrap();
        let json = serde_json::to_value(&config).unwrap();
        assert_eq!(json["gamepad"]["button_glyphs"], hints);
        assert!(!config.gamepad.rescue_combo);
        assert_eq!(config.gamepad.navi.bindings["BTN_SOUTH"], "key.f8");
        assert!(!toml::to_string(&config).unwrap().contains("hints_resolved"));
    }
    assert!(GamepadConfig::default().rescue_combo);
}

#[test]
fn removed_xhb_settings_are_rejected_as_unknown_fields() {
    for field in ["overlay", "overlay_always"] {
        for enabled in [false, true] {
            let source = format!("[gamepad.navi.xhb]\n{field} = {enabled}\n");
            let error = format!(
                "{:#}",
                Config::from_toml_str(&source, std::path::Path::new(".")).unwrap_err()
            );
            assert!(
                error.contains(&format!("unknown field `{field}`")),
                "{error}"
            );
        }
        let mut value = serde_json::to_value(Config::default()).unwrap();
        value["gamepad"]["navi"]["xhb"][field] = true.into();
        let error = format!(
            "{:#}",
            Config::from_json_value(&value, std::path::Path::new(".")).unwrap_err()
        );
        assert!(
            error.contains(&format!("unknown field `{field}`")),
            "{error}"
        );
    }
}

#[test]
fn removed_studio_table_is_rejected_as_an_unknown_field() {
    for source in [
        "[gamepad.navi.studio]",
        "[gamepad.navi.studio.bindings]\nBTN_SOUTH = 'key.enter'",
    ] {
        let error = format!(
            "{:#}",
            Config::from_toml_str(source, std::path::Path::new(".")).unwrap_err()
        );
        assert!(error.contains("unknown field `studio`"), "{error}");
    }
}

#[test]
fn desktop_sources_can_be_empty_with_or_without_rescue() {
    for rescue in [true, false] {
        load_source(&format!("[gamepad]\nrescue_combo = {rescue}\n[gamepad.navi]\nbindings = {{}}\nmodset = []\npointer = {{ enabled = false, scroll_enabled = false }}"), None).unwrap();
    }
}

#[test]
fn studio_navigation_defaults_true_and_parses_false() {
    assert!(GamepadConfig::default().studio_navigation);
    let default_cfg: Config = toml::from_str("[gamepad]").unwrap();
    assert!(default_cfg.gamepad.studio_navigation);

    let disabled_cfg: Config = toml::from_str("[gamepad]\nstudio_navigation = false").unwrap();
    assert!(!disabled_cfg.gamepad.studio_navigation);
    assert!(
        disabled_cfg.gamepad.default_controls().studio_navigation,
        "rescue defaults restore studio navigation"
    );
}
