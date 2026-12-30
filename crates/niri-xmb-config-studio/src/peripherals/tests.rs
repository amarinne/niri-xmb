//! Focused headless Config Studio tests for the dedicated `Tartarus`
//! section (`Tartarus Pro` and `Foot Pedal`), including selection latency checks.

use super::{MonitorSnapshot, TartarusTab};
use crate::{Section, StudioApp};
use egui_kittest::Harness;
use niri_xmb::peripherals::model::{
    PedalConfig, TARTARUS_CONTROLS, factory_defaults_map, parse_binding,
};
use niri_xmb::peripherals::worker::RemapStatus;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

fn studio_harness(size: [f32; 2]) -> Option<Harness<'static, StudioApp>> {
    let niri = crate::journey::daemon_binary();
    if !niri.is_file() {
        return None;
    }
    let config = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../config/niri-xmb.toml.example"
    ));
    Some(
        Harness::builder()
            .with_size(size)
            .build_eframe(|cc| StudioApp::new(cc, config, niri)),
    )
}

#[test]
fn tartarus_selection_and_edit_responsiveness_stays_off_device_enumeration() {
    let Some(mut harness) = studio_harness([1440.0, 920.0]) else {
        return;
    };
    {
        let app = harness.state_mut();
        app.section = Section::Tartarus;
        app.peripherals.tab = TartarusTab::TartarusPro;
        let mut overrides = BTreeMap::new();
        overrides.insert("20".into(), "ENTER".into());
        app.peripherals.seed_fixture(
            factory_defaults_map(),
            overrides,
            PedalConfig::default(),
            MonitorSnapshot {
                tartarus_connected: true,
                tartarus_remap: RemapStatus {
                    active: true,
                    pid: Some(1234),
                    owner: Some("niri-xmb".into()),
                    overrides: 1,
                    ..RemapStatus::default()
                },
                ..MonitorSnapshot::default()
            },
            false,
        );
    }
    // Warm up texture + first layout frame.
    harness.step();
    harness.step();

    // Measure average frame + control selection time across all 28 controls.
    let start = Instant::now();
    for c in &TARTARUS_CONTROLS {
        harness.state_mut().peripherals.select_control(c.name);
        harness.step();
    }
    let total_ms = start.elapsed().as_secs_f64() * 1000.0;
    let avg_ms = total_ms / TARTARUS_CONTROLS.len() as f64;
    eprintln!(
        "Tartarus 28-control selection latency: total={total_ms:.2} ms, avg={avg_ms:.2} ms/control"
    );
    assert!(
        avg_ms < 50.0,
        "Tartarus control selection + egui frame averaged {avg_ms:.2} ms (expected < 50 ms; zero I/O on interaction path)"
    );

    // Edit, disable, reset one, and reset all in fixture mode.
    harness
        .state_mut()
        .peripherals
        .apply_tartarus_override("08", Some("Ctrl+Shift+T"));
    assert_eq!(
        harness.state().peripherals.tartarus_effective("08"),
        "LEFTCTRL + LEFTSHIFT + T"
    );
    harness
        .state_mut()
        .peripherals
        .apply_tartarus_override("11", Some("disable"));
    assert_eq!(harness.state().peripherals.tartarus_effective("11"), "NONE");
    harness
        .state_mut()
        .peripherals
        .apply_tartarus_override("08", None);
    assert_eq!(harness.state().peripherals.tartarus_effective("08"), "W");
    // Key 20 Enter override stays preserved until reset_all.
    assert_eq!(
        harness.state().peripherals.tartarus_effective("20"),
        "ENTER"
    );
    harness.state_mut().peripherals.reset_all_tartarus();
    assert_eq!(
        harness.state().peripherals.tartarus_effective("20"),
        "SPACE"
    );
}

#[test]
fn foot_pedal_page_renders_and_updates_mic_and_custom_bindings() {
    let Some(mut harness) = studio_harness([1440.0, 920.0]) else {
        return;
    };
    {
        let app = harness.state_mut();
        app.section = Section::Tartarus;
        app.peripherals.tab = TartarusTab::FootPedal;
        app.peripherals.seed_fixture(
            factory_defaults_map(),
            BTreeMap::new(),
            PedalConfig::default(),
            MonitorSnapshot {
                pedal_connected: false,
                ..MonitorSnapshot::default()
            },
            false,
        );
    }
    harness.step();
    harness.step();

    assert_eq!(
        harness.state().peripherals.pedal.effective("pedal_1"),
        "MIC PTT"
    );
    harness
        .state_mut()
        .peripherals
        .apply_pedal_binding("pedal_2", "mic.mute-toggle");
    assert_eq!(
        harness.state().peripherals.pedal.effective("pedal_2"),
        "MIC MUTE"
    );
    harness
        .state_mut()
        .peripherals
        .apply_pedal_binding("pedal_3", "Ctrl+Shift+M");
    assert_eq!(
        harness.state().peripherals.pedal.effective("pedal_3"),
        parse_binding("Ctrl+Shift+M").unwrap().canonical
    );
    harness.step();

    // Narrow 900x600 size also renders cleanly without panic or overflow.
    if let Some(mut narrow) = studio_harness([900.0, 600.0]) {
        let app = narrow.state_mut();
        app.section = Section::Tartarus;
        app.peripherals.tab = TartarusTab::TartarusPro;
        app.peripherals.seed_fixture(
            factory_defaults_map(),
            BTreeMap::new(),
            PedalConfig::default(),
            MonitorSnapshot::default(),
            false,
        );
        narrow.step();
        narrow.state_mut().peripherals.tab = TartarusTab::FootPedal;
        narrow.step();
    }
}

#[test]
fn record_and_scan_consume_escape_without_opening_menu_and_errors_target_input() {
    let Some(mut harness) = studio_harness([1440.0, 920.0]) else {
        return;
    };
    {
        let app = harness.state_mut();
        app.section = Section::Tartarus;
        app.peripherals.tab = TartarusTab::TartarusPro;
        app.peripherals.seed_fixture(
            factory_defaults_map(),
            BTreeMap::new(),
            PedalConfig::default(),
            MonitorSnapshot {
                tartarus_connected: true,
                ..MonitorSnapshot::default()
            },
            false,
        );
        app.peripherals.tartarus_recording = true;
    }
    harness.step();
    harness.key_press(eframe::egui::Key::Escape);
    harness.step();
    assert!(!harness.state().peripherals.tartarus_recording);
    assert!(
        !harness.state().show_menu,
        "Esc during Record must cancel recording without opening the main menu"
    );

    // Invalid binding error populates only input feedback, never action feedback.
    harness
        .state_mut()
        .peripherals
        .apply_tartarus_override("08", Some("NOT_A_KEY_XYZ"));
    assert!(
        !harness
            .state()
            .peripherals
            .tartarus_input_feedback
            .is_empty()
    );
    assert!(
        harness
            .state()
            .peripherals
            .tartarus_action_feedback
            .is_none()
    );

    // Ctrl+Z and Ctrl+S during Record must be captured as bindings rather than
    // stolen by Studio's global Undo / Save shortcuts.
    harness.state_mut().peripherals.select_control("08");
    harness.state_mut().peripherals.tartarus_recording = true;
    harness.step();
    harness.key_press_modifiers(eframe::egui::Modifiers::CTRL, eframe::egui::Key::Z);
    harness.step();
    assert!(!harness.state().peripherals.tartarus_recording);
    assert_eq!(
        harness.state().peripherals.tartarus_effective("08"),
        "LEFTCTRL + Z"
    );

    harness.state_mut().peripherals.select_control("09");
    harness.state_mut().peripherals.tartarus_recording = true;
    harness.step();
    harness.key_press_modifiers(eframe::egui::Modifiers::CTRL, eframe::egui::Key::S);
    harness.step();
    assert!(!harness.state().peripherals.tartarus_recording);
    assert_eq!(
        harness.state().peripherals.tartarus_effective("09"),
        "LEFTCTRL + S"
    );

    // Ctrl+- and Ctrl+0 during Record must be captured as bindings rather than
    // stolen by Studio's global zoom shortcuts.
    let zoom_before = harness.state().user_zoom;
    harness.state_mut().peripherals.select_control("10");
    harness.state_mut().peripherals.tartarus_recording = true;
    harness.step();
    harness.key_press_modifiers(eframe::egui::Modifiers::CTRL, eframe::egui::Key::Minus);
    harness.step();
    assert!(!harness.state().peripherals.tartarus_recording);
    assert_eq!(
        harness.state().peripherals.tartarus_effective("10"),
        "LEFTCTRL + MINUS"
    );
    assert!((harness.state().user_zoom - zoom_before).abs() < f32::EPSILON);

    harness.state_mut().peripherals.select_control("11");
    harness.state_mut().peripherals.tartarus_recording = true;
    harness.step();
    harness.key_press_modifiers(eframe::egui::Modifiers::CTRL, eframe::egui::Key::Num0);
    harness.step();
    assert!(!harness.state().peripherals.tartarus_recording);
    assert_eq!(
        harness.state().peripherals.tartarus_effective("11"),
        "LEFTCTRL + 0"
    );
    assert!((harness.state().user_zoom - zoom_before).abs() < f32::EPSILON);

    // Switching sidebar sections cancels active recording and active scan, and
    // restores global Ctrl+Z handling on the new section.
    harness.state_mut().peripherals.tartarus_recording = true;
    harness.state_mut().peripherals.scan_active_control = Some("01".into());
    harness.state_mut().select_section(Section::Popup);
    assert!(!harness.state().peripherals.is_recording());
    assert!(harness.state().peripherals.scan_active_control.is_none());
    assert!(!harness.state().peripherals_recording());
    harness.state_mut().select_section(Section::Tartarus);

    // Switching tabs cancels any active recording cleanly.
    harness.state_mut().peripherals.tartarus_recording = true;
    harness
        .state_mut()
        .peripherals
        .set_tab(TartarusTab::FootPedal);
    assert!(!harness.state().peripherals.tartarus_recording);
}
