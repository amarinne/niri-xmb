//! POP-1: edit both popup inputs, reject invalid values, and restore defaults.
use super::*;
use crate::bindings::page_rects;

fn popup_stop(harness: &Harness<StudioApp>, name: &str) -> usize {
    let rect = page_rects(&harness.ctx)
        .picks
        .into_iter()
        .find(|(key, _)| key == name)
        .expect("popup input is drawn")
        .1;
    harness
        .state()
        .content_focus
        .iter()
        .position(|(_, drawn)| *drawn == rect)
        .expect("popup input is a Content stop")
}

fn replace_popup_text(harness: &mut Harness<StudioApp>, name: &str, text: &str) {
    let stop = popup_stop(harness, name);
    engine_goto(harness, FocusRegion::Content, stop, 80);
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_native_stop(harness, stop);
    for _ in 0..35 {
        harness.key_press(egui::Key::Backspace);
        harness.step();
    }
    type_text(harness, text);
    harness.key_press(egui::Key::Escape);
    harness.step();
    harness.step();
}

#[test]
fn popup_verbs_both_inputs_validation_and_default_keys_only() {
    let mut harness = open_bindings();
    engine_goto(&mut harness, FocusRegion::Situations, 1, 12);
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_eq!(harness.state().buttons.situation, Situation::Popup);
    for verb in niri_xmb::config::PopupVerb::ALL {
        for field in ["key", "buttons", "default"] {
            popup_stop(&harness, &format!("popup:{}:{field}", verb.name()));
        }
    }
    replace_popup_text(&mut harness, "popup:up:key", "w");
    assert_eq!(
        journey_value(&harness, "gamepad.popup.up.key"),
        serde_json::json!("w")
    );
    replace_popup_text(
        &mut harness,
        "popup:up:buttons",
        "BTN_TRIGGER_HAPPY1, 0x2f0",
    );
    assert_eq!(
        journey_value(&harness, "gamepad.popup.up.buttons"),
        serde_json::json!(["BTN_TRIGGER_HAPPY1", "0x2f0"])
    );
    assert!(harness.state().field_errors.is_empty());
    let saved = journey_value(&harness, "gamepad.navi");

    replace_popup_text(&mut harness, "popup:up:key", "not_a_keysym");
    assert!(
        harness
            .state()
            .field_error("gamepad.popup.up.key")
            .unwrap()
            .contains("unknown popup key")
    );
    let before = std::fs::read_to_string(&harness.state().config_path).unwrap();
    // The real Save boundary refuses invalid input before spawning any worker.
    harness.state_mut().save(false);
    assert!(!harness.state().save_in_flight);
    assert_eq!(
        std::fs::read_to_string(&harness.state().config_path).unwrap(),
        before
    );

    let stop = popup_stop(&harness, "popup:up:default");
    engine_goto(&mut harness, FocusRegion::Content, stop, 80);
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_native_stop(&harness, stop);
    harness.key_press(egui::Key::Enter);
    harness.step();
    harness.step();
    assert_eq!(
        journey_value(&harness, "gamepad.popup.up"),
        serde_json::json!({"key":"Up", "buttons":["BTN_DPAD_UP"]})
    );
    assert!(harness.state().field_errors.is_empty());
    assert_eq!(journey_value(&harness, "gamepad.navi"), saved);
}

#[test]
fn popup_verb_controls_fit_a_compact_window() {
    let config = journey_config("popup_verbs_compact");
    let mut harness = require_harness([900.0, 800.0], config);
    open_controller_tab(&mut harness, ControllerTab::Bindings);
    engine_goto(&mut harness, FocusRegion::Situations, 1, 12);
    harness.key_press(egui::Key::Enter);
    harness.step();
    let screen = harness.ctx.screen_rect();
    let controls = page_rects(&harness.ctx)
        .picks
        .into_iter()
        .filter(|(name, _)| name.starts_with("popup:"))
        .collect::<Vec<_>>();
    assert_eq!(controls.len(), 24);
    for (name, rect) in controls {
        assert!(
            screen.contains_rect(rect),
            "{name} is outside the viewport: {rect:?}"
        );
    }
}
