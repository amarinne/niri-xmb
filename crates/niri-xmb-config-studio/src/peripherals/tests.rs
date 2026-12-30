//! Focused headless Config Studio tests for Tartarus Pro & Logitech B100
//! foot pedal under `Controller › Buttons`, including selection latency checks.

use super::{ButtonsDevice, MonitorSnapshot};
use crate::controller::ControllerTab;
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
        app.model["gamepad"]["enabled"] = serde_json::json!(true);
        app.section = Section::Controller;
        app.controller_tab = ControllerTab::Bindings;
        app.peripherals.device = ButtonsDevice::TartarusPro;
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
        app.model["gamepad"]["enabled"] = serde_json::json!(true);
        app.section = Section::Controller;
        app.controller_tab = ControllerTab::Bindings;
        app.peripherals.device = ButtonsDevice::FootPedal;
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
        app.model["gamepad"]["enabled"] = serde_json::json!(true);
        app.section = Section::Controller;
        app.controller_tab = ControllerTab::Bindings;
        app.peripherals.device = ButtonsDevice::TartarusPro;
        app.peripherals.seed_fixture(
            factory_defaults_map(),
            BTreeMap::new(),
            PedalConfig::default(),
            MonitorSnapshot::default(),
            false,
        );
        narrow.step();
        narrow.state_mut().peripherals.device = ButtonsDevice::FootPedal;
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
        app.model["gamepad"]["enabled"] = serde_json::json!(true);
        app.section = Section::Controller;
        app.controller_tab = ControllerTab::Bindings;
        app.peripherals.device = ButtonsDevice::TartarusPro;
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
}
