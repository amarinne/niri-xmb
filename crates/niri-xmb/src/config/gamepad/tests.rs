use super::*;
use crate::config::Config;
use crate::config::tests::{load_source, load_source_with_notes};
use evdev::{AbsoluteAxisCode, KeyCode};
use std::collections::HashSet;

#[test]
fn scroll_only_and_shoulder_set_only_configs_are_valid_navi_input() {
    for scroll in [false, true] {
        let mut config = GamepadConfig {
            enabled: true,
            ..Default::default()
        };
        config.buttons.clear();
        config.navi.bindings.clear();
        config.navi.layers.clear();
        config.navi.pointer.enabled = false;
        config.navi.pointer.scroll_enabled = scroll;
        if !scroll {
            config.navi.xhb.l.insert("BTN_SOUTH".into(), "key.a".into());
        }
        assert!(
            config.validate_all().is_empty(),
            "{:?}",
            config.validate_all()
        );
    }
}

#[test]
fn migration_uses_the_largest_hold_axis_threshold_and_notes_dropped_ones() {
    let (config, notes) = load_source_with_notes(
        r#"
            [gamepad]
            enabled = true
            preset = "none"
            [gamepad.navi.bindings]
            [gamepad.navi.layers.left]
            hold_axes = [{ axis = "ABS_Z", threshold = 0.2 }]
            [gamepad.navi.layers.right]
            hold_axes = [{ axis = "ABS_RZ", threshold = 0.6 }]
            "#,
        None,
    )
    .unwrap();
    assert_eq!(config.gamepad.navi.pointer.trigger_threshold, 0.6);
    assert_eq!(config.gamepad.navi.layers["left"].hold, ["ABS_Z"]);
    assert_eq!(config.gamepad.navi.layers["right"].hold, ["ABS_RZ"]);
    assert_eq!(
        notes,
        [
            "gamepad.navi.layers.left.hold_axes threshold 20% was dropped; the shared hold threshold is 60%"
        ]
    );
}

#[test]
fn migration_merges_layers_with_equal_holds() {
    let (config, notes) = load_source_with_notes(
        r#"
            [gamepad]
            enabled = true
            preset = "none"
            [gamepad.navi.bindings]
            [gamepad.navi.layers.alpha]
            hold = ["BTN_TL"]
            [gamepad.navi.layers.alpha.bindings]
            BTN_DPAD_LEFT = "niri.focus-window-prev"
            [gamepad.navi.layers.beta]
            hold = ["BTN_TL"]
            [gamepad.navi.layers.beta.bindings]
            BTN_DPAD_LEFT = "niri.focus-workspace-prev"
            BTN_DPAD_UP = "niri.focus-window-next"
            "#,
        None,
    )
    .unwrap();
    assert!(!config.gamepad.navi.layers.contains_key("beta"));
    let alpha = &config.gamepad.navi.layers["alpha"];
    assert_eq!(
        alpha.bindings.get("BTN_DPAD_LEFT"),
        Some(&"niri.focus-window-prev".to_string())
    );
    assert_eq!(
        alpha.bindings.get("BTN_DPAD_UP"),
        Some(&"niri.focus-window-next".to_string())
    );
    assert_eq!(
        notes,
        [
            "gamepad.navi.layers.beta.bindings.BTN_DPAD_LEFT dropped: alpha holds the same inputs and already binds it"
        ]
    );
}

#[test]
fn owner_gamepad_fixture_migrates_to_popup_only_actions() {
    let source = include_str!("../../../tests/fixtures/owner-gamepad.toml");
    let (mut config, notes) = load_source_with_notes(source, None).unwrap();
    assert_eq!(
        notes,
        [
            "Trigger hold threshold set to 50% (the monitor layer's value; the old 10% had no effect).",
            "Start: Super no longer reaches the open popup",
            "Y: desktop key.enter was replaced by xmb.open; open is not a popup action",
        ]
    );

    assert_eq!(config.gamepad.buttons, default_xmb_bindings());
    assert_eq!(
        config.gamepad.buttons.get("BTN_NORTH"),
        Some(&GamepadAction::Confirm)
    );
    assert_eq!(
        config.gamepad.buttons.get("BTN_SELECT"),
        Some(&GamepadAction::Close)
    );
    assert_eq!(config.gamepad.navi.bindings, default_navi_bindings());
    assert_eq!(
        config.gamepad.navi.bindings.get("BTN_NORTH"),
        Some(&"xmb.open".to_string())
    );

    let monitor = &config.gamepad.navi.layers["monitor"];
    assert_eq!(monitor.hold, ["ABS_Z", "ABS_RZ"]);
    assert!(monitor.hold_axes.is_empty());
    assert_eq!(config.gamepad.navi.pointer.trigger_threshold, 0.5);

    let before = toml::to_string_pretty(&config).unwrap();
    assert!(config.migrate().is_empty());
    assert_eq!(before, toml::to_string_pretty(&config).unwrap());
}
#[test]
fn gamepad_is_enabled_by_default() {
    let config = Config::default();
    assert!(config.gamepad.enabled);
    assert_eq!(config.gamepad.preset, GamepadPreset::None);
    assert!(config.gamepad.devices.is_empty());
    assert_eq!(config.gamepad.buttons, default_xmb_bindings());
    assert!(!config.gamepad.buttons.is_empty());
    assert!(config.gamepad.open_combo.is_empty());
    assert_eq!(config.gamepad.mode.default, GamepadMode::Game);
    assert!(config.gamepad.navi.pointer.enabled);
    assert_eq!(config.gamepad.navi.pointer.accel.decel_floor, 0.05);
    assert_eq!(config.gamepad.navi.pointer.accel.boost_cap, 3.0);
    assert_eq!(config.gamepad.navi.pointer.scroll_accel.boost_cap, 3.0);
    assert!(config.gamepad.navi.bindings.contains_key("BTN_SOUTH"));
    assert_eq!(
        config.gamepad.navi.bindings.get("BTN_SELECT"),
        Some(&"key.esc".to_string())
    );
    assert!(config.gamepad.navi.layers.contains_key("workspace"));
    config.validate().unwrap();
}

#[test]
fn pointer_source_defaults_to_auto() {
    let pointer = GamepadPointerConfig::default();
    assert_eq!(pointer.source, PointerSource::Auto);
    assert_eq!(pointer.scroll_source, PointerSource::Auto);
    assert_eq!(pointer.scroll_curve, 3.0);

    let parsed = toml::from_str::<Config>("[gamepad.navi.pointer]\nenabled = true\n").unwrap();
    assert_eq!(parsed.gamepad.navi.pointer.source, PointerSource::Auto);
    assert_eq!(
        parsed.gamepad.navi.pointer.scroll_source,
        PointerSource::Auto
    );
    assert_eq!(parsed.gamepad.navi.pointer.scroll_curve, 3.0);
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
fn gamepad_bindings_validate_and_parse() {
    let config = load_source(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            devices = ["/dev/input/by-id/usb-test-event-joystick"]
            [gamepad.buttons]
            BTN_SOUTH = "confirm"
            "0x221" = "down"
            "0x131" = "close"
            "#,
        None,
    )
    .unwrap();

    assert!(config.gamepad.enabled);
    assert_eq!(config.gamepad.preset, GamepadPreset::Auto);
    assert_eq!(
        config.gamepad.buttons.get("BTN_SOUTH"),
        Some(&GamepadAction::Confirm)
    );
    assert_eq!(
        config.gamepad.buttons.get("0x221"),
        Some(&GamepadAction::Down)
    );
    assert_eq!(
        config.gamepad.buttons.get("0x131"),
        Some(&GamepadAction::Close)
    );
    assert_eq!(gamepad_button_code("BTN_SOUTH").unwrap(), 0x130);
    assert_eq!(gamepad_button_code("0x221").unwrap(), 0x221);
}

#[test]
fn gamepad_rejects_empty_bindings_when_enabled_without_any_input() {
    let error = load_source(
        r#"
            [gamepad]
            enabled = true
            rescue_combo = false
            devices = ["/dev/input/event0"]
            [gamepad.buttons]
            [gamepad.navi]
            pointer = { enabled = false, scroll_enabled = false }
            bindings = {}
            layers = {}
            [gamepad.navi.studio.bindings]
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("navi input"), "{error:#}");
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
    assert!(config.gamepad.navi.layers.contains_key("workspace"));
}

#[test]
fn gamepad_presets_fill_empty_tables_during_migration() {
    for (name, preset) in [
        ("auto", GamepadPreset::Auto),
        ("xbox", GamepadPreset::Xbox),
        ("ds4", GamepadPreset::Ds4),
        ("flydigi", GamepadPreset::Flydigi),
    ] {
        let config = load_source(
            &format!(
                r#"
                    [gamepad]
                    enabled = true
                    preset = "{name}"
                    devices = ["/dev/input/event0"]
                    [gamepad.buttons]
                    "#
            ),
            None,
        )
        .unwrap();
        assert_eq!(config.gamepad.preset, preset);
        assert_eq!(
            config.gamepad.buttons.len(),
            preset_xmb_entries(preset).len(),
            "{name}"
        );
    }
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
            [gamepad.navi.layers.workspace]
            hold = ["BTN_TL"]
            [gamepad.navi.layers.workspace.bindings]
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
fn gamepad_navi_keyboard_actions_parse() {
    assert_eq!(
        parse_navi_action("key.esc").unwrap(),
        NaviAction::Key(KeyCode::KEY_ESC.0)
    );
    assert_eq!(
        parse_navi_action("keyboard.enter").unwrap(),
        NaviAction::Key(KeyCode::KEY_ENTER.0)
    );
    assert_eq!(
        parse_navi_action("key.leftctrl").unwrap(),
        NaviAction::Key(KeyCode::KEY_LEFTCTRL.0)
    );
}

#[test]
fn gamepad_navi_rejects_unknown_actions_and_layers() {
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
            [gamepad.navi.layers.workspace.bindings]
            BTN_DPAD_LEFT = "niri.focus-workspace-prev"
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("hold"), "{error:#}");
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
    assert_eq!(pointer.scroll_trigger_deadzone, pointer.trigger_deadzone);
    assert_eq!(pointer.scroll_trigger_full_pull, pointer.trigger_full_pull);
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
                    scroll_trigger_full_pull = {full_pull}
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
        assert_eq!(
            config.gamepad.navi.pointer.scroll_trigger_full_pull,
            full_pull
        );
        assert_eq!(config.gamepad.navi.pointer.scroll_trigger_curve, curve);
    }

    for (field, value) in [
        ("trigger_full_pull", "0.49"),
        ("trigger_full_pull", "0.18"),
        ("trigger_full_pull", "1.01"),
        ("scroll_trigger_deadzone", "-0.01"),
        ("scroll_trigger_deadzone", "0.91"),
        ("scroll_trigger_full_pull", "0.49"),
        ("scroll_trigger_full_pull", "0.18"),
        ("scroll_trigger_full_pull", "1.01"),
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
fn gamepad_hold_layers_use_one_bounded_list() {
    let cases = [
        (
            r#"
                [gamepad.navi.layers.empty]
                hold = []
                "#,
            "gamepad.navi.layers.empty.hold must name at least one button or trigger",
        ),
        (
            r#"
                [gamepad.navi.layers.three]
                hold = ["BTN_TL", "BTN_TR", "ABS_Z"]
                "#,
            "gamepad.navi.layers.three.hold supports at most two inputs",
        ),
        (
            r#"
                [gamepad.navi.layers.dupe]
                hold = ["BTN_TL", "BTN_TL"]
                "#,
            "gamepad.navi.layers.dupe.hold contains duplicate input",
        ),
        (
            r#"
                [gamepad.navi.layers.badaxis]
                hold = ["ABS_Y"]
                "#,
            "gamepad.navi.layers.badaxis.hold.ABS_Y: only ABS_Z and ABS_RZ can be held",
        ),
        (
            r#"
                [gamepad.navi.layers.one]
                hold = ["BTN_TL"]
                [gamepad.navi.layers.two]
                hold = ["BTN_TL"]
                "#,
            "gamepad.navi.layers.one and gamepad.navi.layers.two hold the same inputs",
        ),
    ];
    for (layers, expected) in cases {
        let config: Config = toml::from_str(&format!("[gamepad]\n{layers}")).unwrap();
        let errors = config.validate_all().join("\n");
        assert!(errors.contains(expected), "{errors}");
    }
}

#[test]
fn gamepad_rejects_open_in_the_popup_table() {
    let config: Config = toml::from_str(
        r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.buttons]
            BTN_NORTH = "open"
            "#,
    )
    .unwrap();
    let errors = config.validate_all().join("\n");
    assert!(
            errors.contains(
                "gamepad.buttons.BTN_NORTH: \"open\" works only on the desktop; bind xmb.open in gamepad.navi.bindings"
            ),
            "{errors}"
        );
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
            [gamepad.buttons]
            BTN_SOUTH = "confirm"
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("absolute"), "{error:#}");
}

#[test]
fn gamepad_rejects_unknown_buttons() {
    let error = load_source(
        r#"
            [gamepad]
            enabled = true
            devices = ["/dev/input/event0"]
            [gamepad.buttons]
            NOT_A_BUTTON = "confirm"
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("NOT_A_BUTTON"), "{error:#}");
}

#[test]
fn gamepad_rejects_unknown_actions() {
    let error = toml::from_str::<Config>(
        r#"
            [gamepad.buttons]
            BTN_SOUTH = "jump"
            "#,
    )
    .unwrap_err();
    assert!(format!("{error}").contains("jump"), "{error}");
}

#[test]
fn gamepad_rejects_duplicate_button_codes() {
    let error = load_source(
        r#"
            [gamepad]
            enabled = true
            devices = ["/dev/input/event0"]
            [gamepad.buttons]
            BTN_SOUTH = "confirm"
            "0x130" = "close"
            "#,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("duplicate code"), "{error:#}");
}

#[test]
fn controller_studio_enabled_compatibility_matrix() {
    for (text, enabled) in [
        ("", true),
        ("[gamepad]", true),
        ("[gamepad]\nenabled = true", true),
        ("[gamepad]\nenabled = false", false),
    ] {
        let config: Config = toml::from_str(text).unwrap();
        assert_eq!(config.gamepad.enabled, enabled, "{text}");
        assert_eq!(config.gamepad.mode.default, GamepadMode::Game);
        assert!(config.gamepad.devices.is_empty());
    }
}

#[test]
fn studio_table_absence_empty_and_base_edits_are_independent_without_migration() {
    let absent: Config = toml::from_str("[gamepad.navi.bindings]\nBTN_SOUTH = 'key.f8'").unwrap();
    assert_eq!(
        absent.gamepad.navi.studio.bindings["BTN_SOUTH"],
        "key.enter"
    );
    let mut empty: Config = toml::from_str("[gamepad.navi.studio.bindings]").unwrap();
    assert!(empty.gamepad.navi.studio.bindings.is_empty());
    assert_eq!(empty.gamepad.navi.bindings["BTN_SOUTH"], "pointer.left");
    let before = empty.gamepad.navi.bindings.clone();
    empty
        .gamepad
        .navi
        .studio
        .bindings
        .insert("BTN_SOUTH".into(), "key.f8".into());
    empty.migrate();
    assert_eq!(empty.gamepad.navi.bindings, before);
    assert_eq!(empty.gamepad.navi.studio.bindings["BTN_SOUTH"], "key.f8");
    let roundtrip: Config = toml::from_str(&toml::to_string(&empty).unwrap()).unwrap();
    assert_eq!(roundtrip.gamepad.navi.studio, empty.gamepad.navi.studio);
}

#[test]
fn studio_effective_merges_studio_entries_over_base() {
    // Absent table: serde fills the built-ins, so the merge is total.
    let absent: Config = toml::from_str("[gamepad.navi.bindings]\nBTN_SOUTH = 'key.f8'").unwrap();
    let effective = absent.gamepad.navi.studio_effective_bindings();
    assert_eq!(effective["BTN_SOUTH"], "key.enter");
    assert_eq!(effective["BTN_NORTH"], "key.f9");
    // Explicit studio entries win; the rest inherit Base.
    let mut sparse: Config = toml::from_str("[gamepad.navi.studio.bindings]").unwrap();
    sparse
        .gamepad
        .navi
        .studio
        .bindings
        .insert("BTN_SOUTH".into(), "key.space".into());
    let effective = sparse.gamepad.navi.studio_effective_bindings();
    assert_eq!(effective["BTN_SOUTH"], "key.space");
    assert_eq!(
        effective["BTN_EAST"],
        sparse.gamepad.navi.bindings["BTN_EAST"]
    );
    // Codes bound in neither map stay out of the merge.
    assert!(!effective.contains_key("BTN_TL2"));
}

#[test]
fn studio_and_rescue_are_valid_standalone_input_sources() {
    for (rescue, studio) in [
        (true, ""),
        (false, ""),
        (true, "[gamepad.navi.studio.bindings]"),
    ] {
        load_source(&format!("[gamepad]\nrescue_combo = {rescue}\nbuttons = {{}}\n[gamepad.navi]\nbindings = {{}}\nlayers = {{}}\npointer = {{ enabled = false, scroll_enabled = false }}\n{studio}"), None).unwrap();
    }
}

#[test]
fn hints_and_rescue_defaults_round_trip_without_touching_user_bindings() {
    for hints in ["auto", "xbox", "playstation", "nintendo"] {
        let config: Config = toml::from_str(&format!("[gamepad]\nhints = '{hints}'\nrescue_combo = false\n[gamepad.navi.bindings]\nBTN_SOUTH = 'key.f8'")).unwrap();
        let json = serde_json::to_value(&config).unwrap();
        assert_eq!(json["gamepad"]["hints"], hints);
        assert!(!config.gamepad.rescue_combo);
        assert_eq!(config.gamepad.navi.bindings["BTN_SOUTH"], "key.f8");
        assert!(!toml::to_string(&config).unwrap().contains("hints_resolved"));
    }
    assert!(GamepadConfig::default().rescue_combo);
}
