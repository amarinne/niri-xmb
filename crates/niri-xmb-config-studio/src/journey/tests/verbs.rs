//! S1 journeys: the studio driven only by the popup's eight verbs, as pad
//! frames from the daemon, plus keyboard verbs from the saved config.

use super::*;
use crate::journey::press_verb;
use crate::verbs::Verb;

/// Walk to a region item with verbs only: next cycles regions, right walks
/// the items with wraparound.
fn verb_goto(harness: &mut Harness<StudioApp>, region: FocusRegion, index: usize, bound: usize) {
    for _ in 0..10 {
        if harness
            .state()
            .focus
            .current()
            .is_some_and(|position| position.0 == region)
        {
            break;
        }
        press_verb(harness, Verb::Next);
    }
    for _ in 0..bound {
        if harness.state().focus.current() == Some(FocusPosition(region, index)) {
            return;
        }
        press_verb(harness, Verb::Right);
    }
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(region, index)),
        "verbs reach {region:?} item {index}"
    );
}

/// Pad verbs only: next and previous walk the regions, a direction moves
/// inside one, confirm then confirm flips a toggle, and close walks back
/// out: the field, the engine, then the main menu, which close dismisses.
#[test]
fn pad_verbs_walk_regions_and_flip_a_toggle() {
    let config = journey_config("pad_verbs");
    let mut harness = require_harness([1440.0, 920.0], config);
    open_controller_tab(&mut harness, ControllerTab::Device);
    harness.state().live.lock().expect("live").status = serde_json::json!({
        "gamepad": {"connected": [{"path": "/dev/input/event7", "name": "Test Pad"}]}
    });
    harness.step();
    harness.step();

    press_verb(&mut harness, Verb::Next);
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::NavRail, 0))
    );
    press_verb(&mut harness, Verb::Down);
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::NavRail, 1))
    );
    press_verb(&mut harness, Verb::Up);
    press_verb(&mut harness, Verb::Next);
    press_verb(&mut harness, Verb::Next);
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Content, 0)),
        "the third next reaches the first Device field"
    );
    press_verb(&mut harness, Verb::Previous);
    assert_eq!(
        harness.state().focus.current().map(|position| position.0),
        Some(FocusRegion::ControllerTabs)
    );
    press_verb(&mut harness, Verb::Next);

    // Content stop 0 is the Enabled checkbox: confirm hands it focus, the
    // next confirm acts on it like Enter.
    let before = journey_value(&harness, "gamepad.enabled");
    press_verb(&mut harness, Verb::Confirm);
    assert!(
        native_focused(&harness),
        "confirm hands focus to the toggle"
    );
    assert_native_stop(&harness, 0);
    assert!(harness.state().osk.is_none());
    press_verb(&mut harness, Verb::Confirm);
    assert_ne!(
        journey_value(&harness, "gamepad.enabled"),
        before,
        "confirm flips the toggle"
    );

    press_verb(&mut harness, Verb::Close);
    assert!(!native_focused(&harness), "close leaves the field");
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Content, 0)),
        "the engine resumes where editing started"
    );
    press_verb(&mut harness, Verb::Close);
    assert!(
        !harness.state().focus.is_active(),
        "close leaves keyboard mode"
    );
    assert!(!harness.state().show_menu);
    press_verb(&mut harness, Verb::Close);
    assert!(
        harness.state().show_menu,
        "close from the void opens the menu"
    );
    press_verb(&mut harness, Verb::Close);
    assert!(!harness.state().show_menu, "close again dismisses the menu");
}

/// Pad confirm opens the right tool: the colour editor on a colour stop
/// and the on-screen keyboard on a free-text stop, never native editing.
#[test]
fn pad_confirm_opens_the_colour_editor_and_the_keyboard() {
    let mut harness = open_popup(PopupTab::Theme);
    let (stop, _) = harness
        .state()
        .colour_stops
        .first()
        .cloned()
        .expect("the theme tab has colour fields");
    verb_goto(&mut harness, FocusRegion::Content, stop, 80);
    press_verb(&mut harness, Verb::Confirm);
    assert!(
        harness.state().colour_edit.is_some(),
        "colour stop opens the editor"
    );
    assert!(!native_focused(&harness));
    press_verb(&mut harness, Verb::Close);
    assert!(harness.state().colour_edit.is_none());

    let mut harness = open_keyboard();
    verb_goto(&mut harness, FocusRegion::Content, 0, 20);
    press_verb(&mut harness, Verb::Confirm);
    assert!(
        harness.state().osk.is_some(),
        "text stop opens the keyboard"
    );
    assert!(!native_focused(&harness));
    assert_eq!(harness.state().hint_state().0, "Keyboard");
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(harness.state().keymap_search, "q", "confirm types the key");
    press_verb(&mut harness, Verb::Close);
    assert!(harness.state().osk.is_none());

    // The keyboard's own confirm key keeps native editing for typing.
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert!(native_focused(&harness), "Enter starts native editing");
    assert!(harness.state().osk.is_none());
}

/// Pad verbs for an unfocused studio window drop instead of replaying later.
#[test]
fn pad_verbs_need_a_focused_window() {
    let mut harness = open_keyboard();
    let viewport = harness.input().viewport_id;
    let set_focus = |harness: &mut Harness<StudioApp>, focused: bool| {
        harness
            .input_mut()
            .viewports
            .entry(viewport)
            .or_default()
            .focused = Some(focused);
    };
    set_focus(&mut harness, false);
    press_verb(&mut harness, Verb::Next);
    assert!(!harness.state().focus.is_active());
    set_focus(&mut harness, true);
    harness.step();
    assert!(
        !harness.state().focus.is_active(),
        "the dropped verb never replays"
    );
    press_verb(&mut harness, Verb::Next);
    assert!(harness.state().focus.is_active());
}

/// A saved non-default key drives its verb, a still-listed arrow keeps
/// working, unsaved edits change nothing, and typing keeps the letter.
#[test]
fn saved_keys_drive_verbs_and_typing_keeps_letters() {
    let config = journey_config("saved_keys");
    let text = std::fs::read_to_string(&config).expect("journey config");
    let text = text.replacen(
        r#"up = { keys = ["Up"],"#,
        r#"up = { keys = ["w", "Up"],"#,
        1,
    );
    assert!(
        text.contains(r#"keys = ["w", "Up"]"#),
        "example popup table"
    );
    std::fs::write(&config, text).expect("write journey config");
    let mut harness = require_harness([1440.0, 920.0], config);
    harness.state_mut().section = Section::Keyboard;
    harness.step();
    harness.step();

    harness.key_press(egui::Key::Tab);
    harness.step();
    harness.key_press(egui::Key::ArrowDown);
    harness.step();
    harness.key_press(egui::Key::ArrowDown);
    harness.step();
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::NavRail, 2))
    );
    harness.key_press(egui::Key::W);
    harness.step();
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::NavRail, 1)),
        "the saved w key moves up"
    );
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::W);
    harness.step();
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::NavRail, 0)),
        "letters ignore Shift like the daemon"
    );
    harness.key_press(egui::Key::ArrowDown);
    harness.step();
    harness.key_press(egui::Key::ArrowUp);
    harness.step();
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::NavRail, 0)),
        "the arrow stays listed"
    );
    assert_eq!(harness.state().hint_state().1[0].0, "W/Down/Left/Right");

    // An unsaved edit that drops w does not change navigation.
    harness.state_mut().model["gamepad"]["popup"]["up"]["keys"] = serde_json::json!(["Up"]);
    harness.step();
    harness.key_press(egui::Key::ArrowDown);
    harness.step();
    harness.key_press(egui::Key::W);
    harness.step();
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::NavRail, 0)),
        "navigation follows the saved config"
    );

    // While the filter box owns the keys, w types and never moves focus.
    for _ in 0..4 {
        if harness.state().focus.current() == Some(FocusPosition(FocusRegion::Content, 0)) {
            break;
        }
        harness.key_press(egui::Key::Tab);
        harness.step();
    }
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Content, 0))
    );
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert!(native_focused(&harness));
    harness.key_press(egui::Key::W);
    type_text(&mut harness, "w");
    assert_eq!(harness.state().keymap_search, "w");
    assert!(native_focused(&harness), "typing w keeps the field");
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Content, 0))
    );
}
