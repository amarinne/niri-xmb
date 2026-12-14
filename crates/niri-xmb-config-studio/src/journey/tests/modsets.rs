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
    edit_stop(harness, stop);
    for _ in 0..40 {
        harness.key_press(egui::Key::Backspace);
        harness.step();
    }
    type_text(harness, text);
    harness.key_press(egui::Key::Escape);
    harness.step();
    harness.step();
}

// Pad verbs reach the control; one confirm runs it, through the actual
// daemon verb frame boundary.
fn activate(harness: &mut Harness<StudioApp>, name: &str) {
    let stop = input_stop(harness, name);
    goto_stop(harness, stop);
    press_verb(harness, Verb::Confirm);
}

/// Pad verbs open `code`'s dock and confirm the dock item `item`.
fn bind_from_dock(harness: &mut Harness<StudioApp>, code: &str, item: &str) {
    let index = harness
        .state()
        .buttons
        .callout_rects
        .iter()
        .position(|(drawn, _)| drawn == code)
        .expect("callout is drawn");
    engine_goto(harness, Region::Callouts, index, 60);
    press_verb(harness, Verb::Confirm);
    assert!(harness.state().buttons.dock.is_some(), "{code} dock opens");
    let pick = node_labelled(harness, item, |node| {
        matches!(
            node.kind,
            crate::focus::NodeKind::Item(crate::focus::ItemGroup::Dock, _)
        )
    });
    goto(harness, pick);
    press_verb(harness, Verb::Confirm);
    press_verb(harness, Verb::Close);
}

#[test]
fn modset_add_edit_validate_save_reload_delete_keys_only() {
    let config = journey_config("modset_crud");
    let text = std::fs::read_to_string(&config).expect("read modset config");
    let text = text.replacen("[gamepad]\nenabled = false", "[gamepad]\nenabled = true", 1);
    assert!(text.contains("[gamepad]\nenabled = true"));
    std::fs::write(&config, text).expect("enable gamepad in modset config");
    let mut harness = require_harness([1440., 1060.], config.clone());
    open_controller_tab(&mut harness, ControllerTab::Bindings);
    let before = journey_value(&harness, "gamepad.navi.modset")
        .as_array()
        .unwrap()
        .len();
    // A modset is a picker item: bind New Modset to R3 from its dock.
    bind_from_dock(&mut harness, "BTN_THUMBR", "modset.new");
    assert_eq!(
        journey_value(&harness, &format!("gamepad.navi.modset.{before}.activator")),
        serde_json::json!(["BTN_THUMBR"])
    );
    assert!(
        harness.state().field_errors.is_empty(),
        "binding New Modset creates a valid entry"
    );
    engine_goto(&mut harness, Region::Situations, before + 1, 20);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(harness.state().buttons.situation, Situation::Set(before));
    replace(&mut harness, "name", "Custom navigation");
    // Binding the modset's own item to another button moves it there.
    bind_from_dock(&mut harness, "BTN_THUMBL", &format!("modset.{before}"));
    let expected = serde_json::json!(["BTN_THUMBL"]);
    assert_eq!(
        journey_value(&harness, &format!("gamepad.navi.modset.{before}.activator")),
        expected
    );
    assert!(
        harness.state().field_errors.is_empty(),
        "{:?}",
        harness.state().field_errors
    );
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
        expected
    );
    if harness.state().buttons.situation != Situation::Set(before) {
        engine_goto(&mut harness, Region::Situations, before + 1, 20);
        press_verb(&mut harness, Verb::Confirm);
    }
    // Delete opens a confirmation; Cancel preserves the saved layer.
    activate(&mut harness, "delete");
    assert_eq!(
        journey_value(&harness, "gamepad.navi.modset")
            .as_array()
            .unwrap()
            .len(),
        before + 1
    );
    activate(&mut harness, "cancel");
    assert_eq!(
        journey_value(&harness, "gamepad.navi.modset")
            .as_array()
            .unwrap()
            .len(),
        before + 1
    );
    activate(&mut harness, "delete");
    activate(&mut harness, "confirm-delete");
    assert_eq!(
        journey_value(&harness, "gamepad.navi.modset")
            .as_array()
            .unwrap()
            .len(),
        before
    );
    assert_eq!(harness.state().buttons.situation, Situation::Desktop);
}

#[test]
fn modset_chips_toggle_base_and_callout_confirm_targets_layer() {
    let config = journey_config("modset_layer_dock");
    let mut harness = require_harness([1440., 1060.], config);
    open_controller_tab(&mut harness, ControllerTab::Bindings);
    let base = page_rects(&harness.ctx).callouts;
    engine_goto(&mut harness, Region::Situations, 1, 20);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(harness.state().buttons.situation, Situation::Set(0));
    let layer = page_rects(&harness.ctx).callouts;
    for code in ["BTN_TL2", "BTN_TR2", "BTN_DPAD_UP", "BTN_SOUTH"] {
        let find = |rows: &Vec<(String, egui::Rect)>| {
            rows.iter().find(|(name, _)| name == code).unwrap().1
        };
        assert_eq!(find(&base), find(&layer), "same layout for {code}");
    }
    let index = harness
        .state()
        .buttons
        .callout_rects
        .iter()
        .position(|(code, _)| code == "BTN_SOUTH")
        .unwrap();
    engine_goto(&mut harness, Region::Callouts, index, 30);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(
        harness.state().buttons.dock_target(),
        Some(&DockTarget::Button {
            code: "BTN_SOUTH".into(),
            situation: Situation::Set(0)
        })
    );
    press_verb(&mut harness, Verb::Close);
    // A second confirm keeps the layer; Base has its own chip.
    engine_goto(&mut harness, Region::Situations, 1, 20);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(harness.state().buttons.situation, Situation::Set(0));
    engine_goto(&mut harness, Region::Situations, 0, 20);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(harness.state().buttons.situation, Situation::Desktop);
}
