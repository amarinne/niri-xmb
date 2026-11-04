//! POP-2: edit both popup inputs, reject invalid values, and restore defaults.
use super::*;
use crate::bindings::page_rects;
use niri_xmb::config::{GamepadConfig, PopupVerb, popup_button_map};

fn popup_action(harness: &Harness<StudioApp>, code: u16) -> PopupVerb {
    let config: GamepadConfig =
        serde_json::from_value(harness.state().model["gamepad"].clone()).unwrap();
    popup_button_map(&config.popup, config.popup_confirm_button).unwrap()[&code]
}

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
    let mut harness = open_popup(PopupTab::PanelPlacements);
    engine_goto(&mut harness, FocusRegion::Content, 5, 80);
    harness.key_press(egui::Key::Enter);
    harness.step();
    harness.key_press(egui::Key::Space);
    harness.step();
    assert_eq!(harness.state().popup_tab, PopupTab::Inputs);
    assert_eq!(harness.state().content_focus.len(), 41);
    harness.key_press(egui::Key::Escape);
    harness.step();
    for verb in niri_xmb::config::PopupVerb::ALL {
        for field in ["keys", "buttons", "default"] {
            popup_stop(&harness, &format!("popup:{}:{field}", verb.name()));
        }
    }
    replace_popup_text(&mut harness, "popup:up:keys", "Up,A");
    assert_eq!(
        journey_value(&harness, "gamepad.popup.up.keys"),
        serde_json::json!(["Up", "A"])
    );
    assert!(harness.state().field_errors.is_empty());
    replace_popup_text(&mut harness, "popup:up:keys", "Up, w");
    assert_eq!(
        journey_value(&harness, "gamepad.popup.up.keys"),
        serde_json::json!(["Up", "w"])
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
    let patch = harness.state_mut().patch().clone();
    let changes = crate::changes::change_rows(&harness.state().loaded, &patch, "config.toml");
    assert!(
        changes
            .iter()
            .any(|change| change.path == "gamepad.popup.up.keys" && change.after.contains("w"))
    );
    let saved = journey_value(&harness, "gamepad.navi");

    replace_popup_text(&mut harness, "popup:up:keys", "Up, not_a_keysym");
    assert!(
        harness
            .state()
            .field_error("gamepad.popup.up.keys")
            .unwrap()
            .contains("unknown popup key \"not_a_keysym\"")
    );
    assert!(
        harness.state().error.is_empty(),
        "field error is not repeated in the banner"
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
        serde_json::json!({"keys":["Up"], "buttons":["BTN_DPAD_UP"]})
    );
    assert!(harness.state().field_errors.is_empty());
    assert_eq!(journey_value(&harness, "gamepad.navi"), saved);
}

#[test]
fn popup_verb_controls_fit_a_compact_window() {
    let config = journey_config("popup_verbs_compact");
    let mut harness = require_harness([900.0, 800.0], config);
    harness.state_mut().section = Section::Popup;
    harness.state_mut().popup_tab = PopupTab::Inputs;
    harness.step();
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

#[test]
fn popup_inputs_osk_keeps_list_model_keys_only() {
    let mut harness = open_popup(PopupTab::Inputs);
    let stop = popup_stop(&harness, "popup:up:keys");
    engine_goto(&mut harness, FocusRegion::Content, stop, 80);
    harness.key_press(egui::Key::F9);
    harness.step();
    assert!(harness.state().osk.is_some());
    // From q, reach the comma on the last character row.
    for _ in 0..2 {
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
    }
    for _ in 0..9 {
        harness.key_press(egui::Key::ArrowRight);
        harness.step();
    }
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_eq!(
        journey_value(&harness, "gamepad.popup.up.keys"),
        serde_json::json!(["Up", ""])
    );
    assert!(
        harness
            .state()
            .field_error("gamepad.popup.up.keys")
            .is_some()
    );
    // Return to the second character row and select w.
    for _ in 0..2 {
        harness.key_press(egui::Key::ArrowUp);
        harness.step();
    }
    for _ in 0..8 {
        harness.key_press(egui::Key::ArrowLeft);
        harness.step();
    }
    harness.key_press(egui::Key::Enter);
    harness.step();
    harness.key_press(egui::Key::Escape);
    harness.step();
    assert_eq!(
        journey_value(&harness, "gamepad.popup.up.keys"),
        serde_json::json!(["Up", "w"])
    );
    assert!(harness.state().field_errors.is_empty());

    let stop = popup_stop(&harness, "popup:up:buttons");
    engine_goto(&mut harness, FocusRegion::Content, stop, 80);
    harness.key_press(egui::Key::F9);
    harness.step();
    assert!(harness.state().osk.is_some());
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_eq!(
        journey_value(&harness, "gamepad.popup.up.buttons"),
        serde_json::json!(["BTN_DPAD_UPq"])
    );
    assert!(
        harness
            .state()
            .field_error("gamepad.popup.up.buttons")
            .is_some()
    );
}

#[test]
fn popup_confirm_button_toggle_and_revert_keys_only() {
    let mut harness = open_popup(PopupTab::Inputs);
    assert_eq!(
        journey_value(&harness, "gamepad.popup_confirm_button"),
        serde_json::json!("cross")
    );
    engine_goto(&mut harness, FocusRegion::Content, 7, 80);
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_native_stop(&harness, 7);
    harness.key_press(egui::Key::Space);
    harness.step();
    assert_eq!(
        journey_value(&harness, "gamepad.popup_confirm_button"),
        serde_json::json!("circle")
    );
    assert!(harness.state().field_errors.is_empty());
    assert_eq!(popup_action(&harness, 0x131), PopupVerb::Confirm);
    harness.key_press(egui::Key::Escape);
    harness.step();
    // Undo and redo preserve the new setting through the ordinary history boundary.
    press_chrome(&mut harness, 9, 2);
    assert_eq!(
        journey_value(&harness, "gamepad.popup_confirm_button"),
        serde_json::json!("cross")
    );
    press_chrome(&mut harness, 9, 3);
    assert_eq!(
        journey_value(&harness, "gamepad.popup_confirm_button"),
        serde_json::json!("circle")
    );
    // Explicit lists keep their assignments while the toggle stays Circle.
    replace_popup_text(
        &mut harness,
        "popup:confirm:buttons",
        "BTN_NORTH, BTN_SOUTH",
    );
    replace_popup_text(&mut harness, "popup:close:buttons", "BTN_EAST, BTN_SELECT");
    assert!(harness.state().field_errors.is_empty());
    assert_eq!(popup_action(&harness, 0x130), PopupVerb::Confirm);
    assert_eq!(popup_action(&harness, 0x131), PopupVerb::Close);
}
