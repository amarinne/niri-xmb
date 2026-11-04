//! Modset CRUD uses recorded Content stops and the real save boundary.
use super::*;
use crate::bindings::page_rects;

fn input_stop(harness: &Harness<StudioApp>, name: &str) -> usize {
    if name == "name" {
        return harness.state().text_stops.iter().find_map(|(stop, target)| {
            matches!(target, crate::osk::OskTarget::Model(path) if path.ends_with(".name") && path.starts_with("gamepad.navi.modset.")).then_some(*stop)
        }).expect("name is a text Content stop");
    }
    let rect = page_rects(&harness.ctx)
        .picks
        .into_iter()
        .find(|(key, _)| key == &format!("modset:{name}"))
        .expect("modset control is drawn")
        .1;
    harness
        .state()
        .content_focus
        .iter()
        .position(|(_, drawn)| *drawn == rect)
        .expect("modset control is a Content stop")
}

fn replace(harness: &mut Harness<StudioApp>, name: &str, text: &str) {
    let stop = input_stop(harness, name);
    engine_goto(harness, FocusRegion::Content, stop, 80);
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_native_stop(harness, stop);
    for _ in 0..40 {
        harness.key_press(egui::Key::Backspace);
        harness.step();
    }
    if name == "activator" {
        for character in text.chars() {
            type_text(harness, &character.to_string());
        }
    } else {
        type_text(harness, text);
    }
    harness.key_press(egui::Key::Escape);
    harness.step();
    harness.step();
}

#[test]
fn modset_add_edit_validate_save_reload_delete_keys_only() {
    let config = journey_config("modset_crud");
    let mut harness = require_harness([1440., 1060.], config.clone());
    open_controller_tab(&mut harness, ControllerTab::Bindings);
    let before = journey_value(&harness, "gamepad.navi.modset")
        .as_array()
        .unwrap()
        .len();
    engine_goto(&mut harness, FocusRegion::Situations, before + 3, 20);
    harness.key_press(egui::Key::Enter);
    harness.step();
    harness.step();
    assert_eq!(harness.state().buttons.situation, Situation::Set(before));
    assert!(
        harness.state().field_errors.is_empty(),
        "Add seeds a valid entry"
    );
    replace(&mut harness, "name", "Custom navigation");
    replace(&mut harness, "activator", "ABS_X");
    assert!(
        harness
            .state()
            .field_error(&format!("gamepad.navi.modset.{before}.activator"))
            .is_some()
    );
    let original = std::fs::read_to_string(&config).unwrap();
    harness.state_mut().save(false);
    assert!(!harness.state().save_in_flight);
    assert_eq!(std::fs::read_to_string(&config).unwrap(), original);
    replace(
        &mut harness,
        "activator",
        "BTN_TRIGGER_HAPPY1, ABS_Z, BTN_TRIGGER_HAPPY2",
    );
    assert!(
        harness.state().field_errors.is_empty(),
        "{:?}",
        harness.state().field_errors
    );
    // The real save worker patches only the disposable journey config.
    harness.state_mut().save(false);
    poll_frames(&mut harness, 400, |harness| !harness.state().save_in_flight);
    assert!(
        harness.state().error.is_empty(),
        "{}",
        harness.state().error
    );
    harness.state_mut().load();
    harness.step();
    assert_eq!(
        journey_value(&harness, &format!("gamepad.navi.modset.{before}.name")),
        serde_json::json!("Custom navigation")
    );
    assert_eq!(
        journey_value(&harness, &format!("gamepad.navi.modset.{before}.activator")),
        serde_json::json!(["BTN_TRIGGER_HAPPY1", "ABS_Z", "BTN_TRIGGER_HAPPY2"])
    );
    engine_goto(&mut harness, FocusRegion::Situations, before + 2, 20);
    harness.key_press(egui::Key::Enter);
    harness.step();
    let delete = input_stop(&harness, "delete");
    engine_goto(&mut harness, FocusRegion::Content, delete, 80);
    harness.key_press(egui::Key::Enter);
    harness.step();
    harness.key_press(egui::Key::Space);
    harness.step();
    assert_eq!(
        journey_value(&harness, "gamepad.navi.modset")
            .as_array()
            .unwrap()
            .len(),
        before
    );
    assert_eq!(harness.state().buttons.situation, Situation::Desktop);
}
