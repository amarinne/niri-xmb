//! Focused unit tests for Tartarus Pro & Logitech B100 foot pedal core.

use super::discovery::{
    BUS_USB, BUS_VIRTUAL, EvdevDeviceInfo, LOGITECH_B100_PID, LOGITECH_VID, RAZER_VID,
    TARTARUS_PRO_PID, filter_b100_pedal_devices, filter_tartarus_pro_devices,
};
use super::engine::{MicOp, OutputEvent, PedalEngine, RemapEngine};
use super::export::export_annotated_png;
use super::model::{
    ActionKind, EV_KEY, EV_REL, MicMode, PEDAL_SWITCHES, PedalConfig, REL_WHEEL, REL_WHEEL_HI_RES,
    REL_X, REL_Y, TARTARUS_CONTROLS, decode_input_event, effective_bindings, factory_defaults_map,
    format_badge_studio, format_readable, format_readable_studio, hit_test_control,
    load_hardware_scan, load_overrides, load_pedal_config, parse_binding, resolve_control_name,
    resolve_pedal_switch, save_hardware_scan, save_overrides, save_pedal_config,
};
use evdev::KeyCode;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "niri-xmb-periph-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn parser_handles_keys_aliases_combos_mouse_scroll_mic_and_disable() {
    assert_eq!(parse_binding("w").unwrap().canonical, "W");
    assert_eq!(parse_binding("KEY_F13").unwrap().canonical, "F13");
    assert_eq!(parse_binding("esc").unwrap().canonical, "ESC");
    assert_eq!(parse_binding("return").unwrap().canonical, "ENTER");
    assert_eq!(parse_binding("vol+").unwrap().canonical, "VOLUMEUP");
    let back = parse_binding("back").unwrap();
    assert_eq!(back.canonical, "BTN SIDE");
    assert_eq!(back.kind, ActionKind::Mouse);

    let combo = parse_binding("t + shift + ctrl").unwrap();
    assert_eq!(combo.kind, ActionKind::Combo);
    assert_eq!(combo.canonical, "LEFTCTRL + LEFTSHIFT + T");
    assert_eq!(
        combo.codes,
        vec![
            KeyCode::KEY_LEFTCTRL.0,
            KeyCode::KEY_LEFTSHIFT.0,
            KeyCode::KEY_T.0
        ]
    );

    let up = parse_binding("Scroll \u{2191}").unwrap();
    assert_eq!(up.kind, ActionKind::Scroll);
    assert_eq!((up.rel_code, up.rel_dir), (REL_WHEEL, 1));
    assert_eq!(
        parse_binding("wheel down").unwrap().canonical,
        "Scroll \u{2193}"
    );

    let off = parse_binding("disable").unwrap();
    assert_eq!(off.kind, ActionKind::None);
    assert_eq!(off.canonical, "NONE");

    let ptt = parse_binding("push-to-talk").unwrap();
    assert_eq!(ptt.kind, ActionKind::Mic(MicMode::PushToTalk));
    assert_eq!(ptt.canonical, "MIC PTT");
    assert_eq!(
        parse_binding("mic.mute-toggle").unwrap().kind,
        ActionKind::Mic(MicMode::ToggleMute)
    );
    assert_eq!(
        parse_binding("mic ptm").unwrap().kind,
        ActionKind::Mic(MicMode::PushToMute)
    );

    for bad in [
        "",
        "   ",
        "NOT_A_KEY_XYZ",
        "Ctrl+Scroll \u{2191}",
        "Ctrl+MIC PTT",
    ] {
        assert!(parse_binding(bad).is_err(), "expected failure for {bad:?}");
    }
}

#[test]
fn all_28_tartarus_controls_resolve_and_hit_test() {
    assert_eq!(TARTARUS_CONTROLS.len(), 28);
    assert_eq!(resolve_control_name("1").unwrap(), "01");
    assert_eq!(resolve_control_name("wheel_up").unwrap(), "Wheel \u{2191}");
    assert_eq!(resolve_control_name("dpad right").unwrap(), "Pad \u{2192}");
    assert_eq!(resolve_control_name("mode").unwrap(), "Thumb");

    for c in &TARTARUS_CONTROLS {
        let hit = hit_test_control(c.x, c.y + c.badge_dy);
        assert_eq!(hit, Some(c.name), "hit_test failed for {}", c.name);
    }

    // Studio formatting never emits the missing right-arrow glyph.
    assert!(!format_readable_studio("RIGHT").contains('\u{2192}'));
    assert!(!format_badge_studio("Scroll \u{2192}", false).contains('\u{2192}'));
    assert_eq!(format_readable("LEFTCTRL + LEFTSHIFT + T"), "Ctrl+Shift+T");
}

#[test]
fn pedal_switch_resolution_covers_all_three_channels() {
    assert_eq!(PEDAL_SWITCHES.len(), 3);
    assert_eq!(resolve_pedal_switch("1").unwrap().id, "pedal_1");
    assert_eq!(resolve_pedal_switch("left").unwrap().id, "pedal_1");
    assert_eq!(resolve_pedal_switch("2").unwrap().id, "pedal_2");
    assert_eq!(resolve_pedal_switch("right").unwrap().id, "pedal_2");
    assert_eq!(resolve_pedal_switch("3").unwrap().id, "pedal_3");
    assert_eq!(resolve_pedal_switch("middle").unwrap().id, "pedal_3");
    assert!(resolve_pedal_switch("4").is_err());
}

fn fake_dev(
    path: &str,
    real_path: &str,
    id: (u16, u16, u16),
    name: &str,
    phys: &str,
    caps: (bool, bool, bool),
) -> EvdevDeviceInfo {
    EvdevDeviceInfo {
        path: path.to_string(),
        real_path: real_path.to_string(),
        bustype: id.0,
        vendor: id.1,
        product: id.2,
        version: 0x111,
        name: name.to_string(),
        phys: phys.to_string(),
        has_key: caps.0,
        has_rel: caps.1,
        has_mouse_buttons: caps.2,
    }
}

#[test]
fn device_isolation_separates_tartarus_b100_and_logitech_wireless_receiver() {
    let devices = vec![
        // Logitech B100 wired foot pedal (046d:c077)
        fake_dev(
            "/dev/input/event1",
            "/dev/input/event1",
            (BUS_USB, LOGITECH_VID, LOGITECH_B100_PID),
            "Logitech USB Optical Mouse",
            "usb-1/input0",
            (true, true, true),
        ),
        // Logitech wireless receiver (046d:c547) & G502 X LS (046d:409f) MUST NEVER match B100 or Tartarus
        fake_dev(
            "/dev/input/event2",
            "/dev/input/event2",
            (BUS_USB, LOGITECH_VID, 0xC547),
            "Logitech USB Receiver",
            "usb-2/input0",
            (true, true, true),
        ),
        fake_dev(
            "/dev/input/event3",
            "/dev/input/event3",
            (BUS_USB, LOGITECH_VID, 0x409F),
            "Logitech G502 X LS",
            "usb-2/input2:1",
            (true, true, true),
        ),
        // Wireless keyboard MUST NEVER match
        fake_dev(
            "/dev/input/event4",
            "/dev/input/event4",
            (BUS_USB, 0x3554, 0xFA09),
            "Compx Keyboard",
            "usb-3/input0",
            (true, false, false),
        ),
        // Virtual uinput sinks MUST NEVER match (no feedback loop)
        fake_dev(
            "/dev/input/event5",
            "/dev/input/event5",
            (BUS_VIRTUAL, 0, 0),
            "niri-xmb Tartarus Pro Keyboard",
            "",
            (true, false, false),
        ),
        fake_dev(
            "/dev/input/event6",
            "/dev/input/event6",
            (BUS_VIRTUAL, 0, 0),
            "niri-xmb Foot Pedal Mouse",
            "",
            (true, true, true),
        ),
        // Tartarus V2 (1532:022b) is a different PID -> must not match Pro (0244)
        fake_dev(
            "/dev/input/event7",
            "/dev/input/event7",
            (BUS_USB, RAZER_VID, 0x022B),
            "Razer Tartarus V2",
            "usb-4/input0",
            (true, false, false),
        ),
        // Tartarus Pro ABS-only node -> skipped
        fake_dev(
            "/dev/input/event8",
            "/dev/input/event8",
            (BUS_USB, RAZER_VID, TARTARUS_PRO_PID),
            "Razer Tartarus Pro",
            "usb-5/input1",
            (false, false, false),
        ),
        // Tartarus Pro valid 3 interfaces + duplicate symlink
        fake_dev(
            "/dev/input/event9",
            "/dev/input/event9",
            (BUS_USB, RAZER_VID, TARTARUS_PRO_PID),
            "Razer Tartarus Pro",
            "usb-5/input0",
            (true, false, false),
        ),
        fake_dev(
            "/dev/input/event10",
            "/dev/input/event10",
            (BUS_USB, RAZER_VID, TARTARUS_PRO_PID),
            "Razer Tartarus Pro Keyboard",
            "usb-5/input1",
            (true, true, false),
        ),
        fake_dev(
            "/dev/input/event11",
            "/dev/input/event11",
            (BUS_USB, RAZER_VID, TARTARUS_PRO_PID),
            "Razer Tartarus Pro",
            "usb-5/input2",
            (true, true, true),
        ),
        fake_dev(
            "/dev/input/by-id/dup",
            "/dev/input/event9",
            (BUS_USB, RAZER_VID, TARTARUS_PRO_PID),
            "Razer Tartarus Pro",
            "usb-5/input0",
            (true, false, false),
        ),
    ];

    let tartarus = filter_tartarus_pro_devices(&devices).unwrap();
    let t_paths: Vec<&str> = tartarus.iter().map(|d| d.real_path.as_str()).collect();
    assert_eq!(
        t_paths,
        vec![
            "/dev/input/event10",
            "/dev/input/event11",
            "/dev/input/event9"
        ]
    );

    let pedals = filter_b100_pedal_devices(&devices).unwrap();
    let p_paths: Vec<&str> = pedals.iter().map(|d| d.real_path.as_str()).collect();
    assert_eq!(p_paths, vec!["/dev/input/event1"]);

    // Multiple physical units must fail safely rather than grabbing both.
    let two_b100 = vec![
        fake_dev(
            "/dev/input/event20",
            "/dev/input/event20",
            (BUS_USB, LOGITECH_VID, LOGITECH_B100_PID),
            "B100 A",
            "usb-0000:0c-1/input0",
            (true, true, true),
        ),
        fake_dev(
            "/dev/input/event21",
            "/dev/input/event21",
            (BUS_USB, LOGITECH_VID, LOGITECH_B100_PID),
            "B100 B",
            "usb-0000:0c-2/input0",
            (true, true, true),
        ),
    ];
    assert!(filter_b100_pedal_devices(&two_b100).is_err());
}

#[test]
fn tartarus_engine_overlapping_combos_wheel_hires_mouse_and_release_all() {
    let scan = factory_defaults_map();
    let mut overrides = BTreeMap::new();
    overrides.insert("01".into(), parse_binding("Ctrl+C").unwrap().canonical);
    overrides.insert("02".into(), parse_binding("Ctrl+V").unwrap().canonical);
    overrides.insert(
        "05".into(),
        parse_binding("Scroll \u{2191}").unwrap().canonical,
    );
    overrides.insert("08".into(), parse_binding("UP").unwrap().canonical);
    overrides.insert("11".into(), parse_binding("NONE").unwrap().canonical);
    overrides.insert("15".into(), parse_binding("BTN_SIDE").unwrap().canonical);
    overrides.insert("20".into(), parse_binding("ENTER").unwrap().canonical);
    overrides.insert(
        "Wheel \u{2191}".into(),
        parse_binding("VOLUMEUP").unwrap().canonical,
    );

    let mut eng = RemapEngine::from_config(&scan, &overrides);

    // Unmapped passthrough (A)
    let ka = KeyCode::KEY_A.0;
    assert_eq!(
        eng.process_event(EV_KEY, ka, 1),
        vec![OutputEvent::key(ka, 1), OutputEvent::syn()]
    );
    assert_eq!(
        eng.process_event(EV_KEY, ka, 0),
        vec![OutputEvent::key(ka, 0), OutputEvent::syn()]
    );

    // Existing owner remap: key 20 Space -> Enter
    let kspace = KeyCode::KEY_SPACE.0;
    let kenter = KeyCode::KEY_ENTER.0;
    assert_eq!(
        eng.process_event(EV_KEY, kspace, 1),
        vec![OutputEvent::key(kenter, 1), OutputEvent::syn()]
    );
    assert_eq!(
        eng.process_event(EV_KEY, kspace, 0),
        vec![OutputEvent::key(kenter, 0), OutputEvent::syn()]
    );

    // Overlapping ref-counted combos: hold 01 (Ctrl+C), then hold 02 (Ctrl+V), release 01, release 02
    let (k1, k2) = (KeyCode::KEY_1.0, KeyCode::KEY_2.0);
    let (ctrl, kc, kv) = (KeyCode::KEY_LEFTCTRL.0, KeyCode::KEY_C.0, KeyCode::KEY_V.0);
    assert_eq!(
        eng.process_event(EV_KEY, k1, 1),
        vec![
            OutputEvent::key(ctrl, 1),
            OutputEvent::key(kc, 1),
            OutputEvent::syn()
        ]
    );
    assert_eq!(
        eng.process_event(EV_KEY, k2, 1),
        vec![OutputEvent::key(kv, 1), OutputEvent::syn()]
    );
    assert_eq!(
        eng.process_event(EV_KEY, k1, 0),
        vec![OutputEvent::key(kc, 0), OutputEvent::syn()]
    );
    assert_eq!(
        eng.process_event(EV_KEY, k2, 0),
        vec![
            OutputEvent::key(kv, 0),
            OutputEvent::key(ctrl, 0),
            OutputEvent::syn()
        ]
    );

    // Mouse button suppresses repeat
    let (kf, side) = (KeyCode::KEY_F.0, KeyCode::BTN_SIDE.0);
    assert_eq!(
        eng.process_event(EV_KEY, kf, 1),
        vec![OutputEvent::key(side, 1), OutputEvent::syn()]
    );
    assert!(eng.process_event(EV_KEY, kf, 2).is_empty());
    assert_eq!(
        eng.process_event(EV_KEY, kf, 0),
        vec![OutputEvent::key(side, 0), OutputEvent::syn()]
    );

    // Wheel up remapped -> swallows hi-res +120 and taps VOLUMEUP; wheel down passes through
    let vol = KeyCode::KEY_VOLUMEUP.0;
    assert!(eng.process_event(EV_REL, REL_WHEEL_HI_RES, 120).is_empty());
    assert_eq!(
        eng.process_event(EV_REL, REL_WHEEL, 1),
        vec![
            OutputEvent::key(vol, 1),
            OutputEvent::syn(),
            OutputEvent::key(vol, 0),
            OutputEvent::syn()
        ]
    );
    assert_eq!(
        eng.process_event(EV_REL, REL_WHEEL_HI_RES, -120),
        vec![OutputEvent::rel(REL_WHEEL_HI_RES, -120), OutputEvent::syn()]
    );

    // Disabled key emits nothing
    assert!(
        eng.process_event(EV_KEY, KeyCode::KEY_CAPSLOCK.0, 1)
            .is_empty()
    );

    // release_all clears held virtual keys cleanly
    eng.process_event(EV_KEY, k1, 1);
    let released = eng.release_all();
    assert!(released.contains(&OutputEvent::key(ctrl, 0)));
    assert!(released.contains(&OutputEvent::key(kc, 0)));
    assert!(eng.release_all().is_empty());
}

#[test]
fn b100_pedal_engine_handles_mic_ptt_toggle_combos_and_swallows_optical_noise() {
    let mut cfg = PedalConfig::default();
    cfg.switches.insert("pedal_1".into(), "MIC PTT".into());
    cfg.switches.insert("pedal_2".into(), "MIC MUTE".into());
    cfg.switches.insert(
        "pedal_3".into(),
        parse_binding("Ctrl+Shift+M").unwrap().canonical,
    );

    let mut eng = PedalEngine::from_config(&cfg);

    // Optical mouse sensor noise on the floor must be completely swallowed.
    assert!(eng.process_event(EV_REL, REL_X, 14).is_empty());
    assert!(eng.process_event(EV_REL, REL_Y, -9).is_empty());
    assert!(eng.process_event(EV_REL, REL_WHEEL, 1).is_empty());

    // Pedal 1 (BTN_LEFT): Push-to-Talk unmutes on press, mutes on release.
    assert_eq!(
        eng.process_event(EV_KEY, KeyCode::BTN_LEFT.0, 1),
        vec![OutputEvent::Mic(MicOp::SetMute(false))]
    );
    assert_eq!(
        eng.process_event(EV_KEY, KeyCode::BTN_LEFT.0, 0),
        vec![OutputEvent::Mic(MicOp::SetMute(true))]
    );

    // Pedal 2 (BTN_RIGHT): Toggle mute on press only.
    assert_eq!(
        eng.process_event(EV_KEY, KeyCode::BTN_RIGHT.0, 1),
        vec![OutputEvent::Mic(MicOp::ToggleMute)]
    );
    assert!(
        eng.process_event(EV_KEY, KeyCode::BTN_RIGHT.0, 0)
            .is_empty()
    );

    // Pedal 3 (BTN_MIDDLE): Combo press & release.
    let p3_down = eng.process_event(EV_KEY, KeyCode::BTN_MIDDLE.0, 1);
    assert_eq!(
        p3_down,
        vec![
            OutputEvent::key(KeyCode::KEY_LEFTCTRL.0, 1),
            OutputEvent::key(KeyCode::KEY_LEFTSHIFT.0, 1),
            OutputEvent::key(KeyCode::KEY_M.0, 1),
            OutputEvent::syn(),
        ]
    );
    // Disconnect/stop while Pedal 1 PTT and Pedal 3 combo are held releases both cleanly!
    eng.process_event(EV_KEY, KeyCode::BTN_LEFT.0, 1);
    let released = eng.release_all();
    assert!(released.contains(&OutputEvent::key(KeyCode::KEY_LEFTCTRL.0, 0)));
    assert!(released.contains(&OutputEvent::key(KeyCode::KEY_M.0, 0)));
    assert!(released.contains(&OutputEvent::Mic(MicOp::SetMute(true))));
    assert!(eng.release_all().is_empty());
}

#[test]
fn storage_preserves_scan_and_exports_annotated_png_with_fallback() {
    let dir = temp_dir("storage");
    let scan_path = dir.join("keys.json");
    let bind_path = dir.join("bindings.json");
    let pedal_path = dir.join("pedal.json");
    let out_png = dir.join("Tartarus-keys.png");

    let defaults = factory_defaults_map();
    save_hardware_scan(&defaults, &scan_path).unwrap();
    let orig_bytes = std::fs::read(&scan_path).unwrap();

    let mut overrides = BTreeMap::new();
    overrides.insert("20".into(), "ENTER".into());
    overrides.insert("Thumb".into(), "LEFTCTRL + LEFTSHIFT + T".into());
    overrides.insert("11".into(), "NONE".into());
    save_overrides(&overrides, &bind_path).unwrap();

    // Hardware scan stays byte-for-byte intact.
    assert_eq!(std::fs::read(&scan_path).unwrap(), orig_bytes);
    let eff = effective_bindings(&load_hardware_scan(&scan_path), &load_overrides(&bind_path));
    assert_eq!(eff.get("20").map(String::as_str), Some("ENTER"));
    assert_eq!(eff.get("08").map(String::as_str), Some("W"));

    // Pedal config persists cleanly.
    let mut pcfg = PedalConfig::default();
    pcfg.switches.insert("pedal_2".into(), "MIC MUTE".into());
    save_pedal_config(&pcfg, &pedal_path).unwrap();
    assert_eq!(load_pedal_config(&pedal_path), pcfg);

    // Export annotated PNG without any third-party photo (original vector fallback).
    export_annotated_png(None, &defaults, &overrides, &out_png).unwrap();
    let meta = std::fs::metadata(&out_png).unwrap();
    assert!(meta.len() > 8000, "exported PNG too small: {}", meta.len());

    // Decode check
    assert_eq!(
        decode_input_event(EV_KEY, KeyCode::KEY_W.0, 1).as_deref(),
        Some("W")
    );
    assert_eq!(decode_input_event(EV_KEY, KeyCode::KEY_W.0, 2), None);
    assert_eq!(
        decode_input_event(EV_REL, REL_WHEEL, -1).as_deref(),
        Some("Scroll \u{2193}")
    );

    let _ = std::fs::remove_dir_all(&dir);
}
