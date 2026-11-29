//! S7a device and read-only diagnostics journeys.
use super::analog::{field, open};
use super::*;
use crate::focus::NodeKind;

#[test]
fn device_list_rows_toggle_multiple_inputs_by_verbs() {
    let mut harness = require_harness([1440.0, 920.0], journey_config("s7a_devices"));
    harness.state().live.lock().unwrap().status = serde_json::json!({"gamepad":{"connected":[
        {"path":"/dev/input/event7", "name":"First pad"},
        {"path":"/dev/input/event8", "name":"Second pad"}
    ]}});
    harness.step();
    open(&mut harness, Section::Controller, Some(3));
    for label in [
        "First pad · /dev/input/event7",
        "Second pad · /dev/input/event8",
    ] {
        let toggle = field(&harness, label);
        goto(&mut harness, toggle);
        press_verb(&mut harness, Verb::Confirm);
    }
    assert_eq!(
        journey_value(&harness, "gamepad.devices"),
        serde_json::json!(["/dev/input/event7", "/dev/input/event8"])
    );
    let toggle = field(&harness, "First pad · /dev/input/event7");
    goto(&mut harness, toggle);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(
        journey_value(&harness, "gamepad.devices"),
        serde_json::json!(["/dev/input/event8"])
    );
    for label in ["Input", "Devices", "Rescue and Defaults"] {
        let id = node_labelled(&harness, label, |node| {
            matches!(node.kind, NodeKind::Group { .. })
        });
        goto(&mut harness, id);
    }
    assert!(
        !harness
            .state()
            .focus
            .nodes()
            .iter()
            .any(|node| node.label == "Button Glyphs"),
        "Device Settings must not duplicate Button Glyphs (owned by Buttons > Display)"
    );
}

#[test]
fn diagnostics_live_state_scrolls_with_direction_verbs() {
    let mut harness = require_harness([900.0, 500.0], journey_config("s7a_diagnostics"));
    harness.state().live.lock().unwrap().status =
        serde_json::json!({"gamepad":{"connected":[{"path":"/dev/input/event7", "name":"Pad"}]}});
    harness.step();
    open(&mut harness, Section::Controller, Some(2));
    let scroll = field(&harness, "Scroll Readout");
    goto(&mut harness, scroll);
    let id = harness.state().content_scroll_id.unwrap();
    let before = egui::scroll_area::State::load(&harness.ctx, id)
        .unwrap()
        .offset
        .y;
    press_verb(&mut harness, Verb::Down);
    let down = egui::scroll_area::State::load(&harness.ctx, id)
        .unwrap()
        .offset
        .y;
    assert!(down > before, "{before} -> {down}");
    press_verb(&mut harness, Verb::Up);
    assert!(
        egui::scroll_area::State::load(&harness.ctx, id)
            .unwrap()
            .offset
            .y
            < down
    );
    press_verb(&mut harness, Verb::Close);
    let discovery = node_labelled(&harness, "Discovery", |node| {
        matches!(node.kind, NodeKind::Group { .. })
    });
    goto(&mut harness, discovery);
    press_verb(&mut harness, Verb::Confirm);
    assert!(matches!(
        harness.state().focus.current().unwrap().kind,
        NodeKind::Field(_)
    ));
}
