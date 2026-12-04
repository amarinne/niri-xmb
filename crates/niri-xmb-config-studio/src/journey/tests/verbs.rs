//! S1 journeys: the studio driven only by the popup's eight verbs, as pad
//! frames from the daemon, plus keyboard verbs from the saved config.

use super::*;
use crate::verbs::Verb;

/// The rail section the ring sits on, if it is on the rail.
fn rail(harness: &Harness<StudioApp>) -> Option<usize> {
    match harness.state().focus.current()?.kind {
        crate::focus::NodeKind::Section(index) => Some(index),
        _ => None,
    }
}

/// Pad verbs only: the first verb shows the ring on the rail, confirm
/// enters one level at a time, confirm flips a toggle in place, and close
/// walks back out one level at a time to the rail, where it opens the
/// main menu, which close dismisses.
#[test]
fn pad_verbs_walk_levels_and_flip_a_toggle() {
    let config = journey_config("pad_verbs");
    let mut harness = require_harness([1440.0, 920.0], config);
    open_controller_tab(&mut harness, ControllerTab::Device);
    harness.state().live.lock().expect("live").status = serde_json::json!({
        "gamepad": {"connected": [{"path": "/dev/input/event7", "name": "Test Pad"}]}
    });
    harness.step();
    harness.step();

    let controller_idx = Section::Controller.index();
    press_verb(&mut harness, Verb::Down);
    assert_eq!(
        rail(&harness),
        Some(controller_idx),
        "the first verb shows the ring"
    );
    press_verb(&mut harness, Verb::Down);
    assert_eq!(rail(&harness), Some(Section::FlyDigi.index()));
    press_verb(&mut harness, Verb::Up);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(harness.state().breadcrumb(), "Controller \u{203a} Device");
    // Confirm enters one level per press: the page's first card; the ring
    // then walks to the Studio Navigation checkbox.
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(
        harness.state().hint_state().0,
        "Groups",
        "confirm on a page enters its first card"
    );
    let nav_toggle = analog::field(&harness, "Studio Navigation");
    goto(&mut harness, nav_toggle);
    let nav_stop = focused_stop(&harness).expect("Studio Navigation is a content stop");

    // Studio Navigation checkbox: one confirm flips it in place.
    let before = journey_value(&harness, "gamepad.studio_navigation");
    press_verb(&mut harness, Verb::Confirm);
    assert_ne!(
        journey_value(&harness, "gamepad.studio_navigation"),
        before,
        "confirm flips the toggle"
    );
    assert!(!native_focused(&harness));
    assert!(harness.state().osk.is_none());
    assert_eq!(focused_stop(&harness), Some(nav_stop));

    // Close goes out one level per press, back to the rail.
    for _ in 0..harness.state().focus.path().len() {
        if rail(&harness).is_some() {
            break;
        }
        press_verb(&mut harness, Verb::Close);
        assert!(!harness.state().show_menu, "close leaves one level");
    }
    assert_eq!(rail(&harness), Some(controller_idx));
    press_verb(&mut harness, Verb::Close);
    assert!(
        harness.state().show_menu,
        "close at the rail opens the menu"
    );
    press_verb(&mut harness, Verb::Close);
    assert!(!harness.state().show_menu, "close again dismisses the menu");
    assert_eq!(rail(&harness), Some(controller_idx));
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
    goto_stop(&mut harness, stop);
    press_verb(&mut harness, Verb::Confirm);
    assert!(
        harness.state().colour_edit.is_some(),
        "colour stop opens the editor"
    );
    assert!(!native_focused(&harness));
    press_verb(&mut harness, Verb::Close);
    assert!(harness.state().colour_edit.is_none());

    let mut harness = open_keyboard();
    goto_stop(&mut harness, 0);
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
    press_verb(&mut harness, Verb::Down);
    assert!(!harness.state().focus.is_active());
    set_focus(&mut harness, true);
    harness.step();
    assert!(
        !harness.state().focus.is_active(),
        "the dropped verb never replays"
    );
    press_verb(&mut harness, Verb::Down);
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

    // Keyboard is rail index 2 (Panel=0, Bars=1, Keyboard=2).
    key(&mut harness, egui::Key::ArrowDown);
    assert_eq!(rail(&harness), Some(2));
    key(&mut harness, egui::Key::W);
    assert_eq!(rail(&harness), Some(1), "the saved w key moves up");
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::W);
    harness.step();
    assert_eq!(
        rail(&harness),
        Some(0),
        "letters ignore Shift like the daemon"
    );
    key(&mut harness, egui::Key::ArrowDown);
    key(&mut harness, egui::Key::ArrowUp);
    assert_eq!(rail(&harness), Some(0), "the arrow stays listed");
    assert_eq!(harness.state().hint_state().1[0].0, "W/Down/Left/Right");

    // An unsaved edit that drops w does not change navigation.
    harness.state_mut().model["gamepad"]["popup"]["up"]["keys"] = serde_json::json!(["Up"]);
    harness.step();
    key(&mut harness, egui::Key::ArrowDown);
    key(&mut harness, egui::Key::W);
    assert_eq!(
        rail(&harness),
        Some(0),
        "navigation follows the saved config"
    );

    // While the filter box owns the keys, w types and never moves focus.
    goto_stop(&mut harness, 0);
    key(&mut harness, egui::Key::Enter);
    assert!(native_focused(&harness));
    harness.key_press(egui::Key::W);
    type_text(&mut harness, "w");
    assert_eq!(harness.state().keymap_search, "w");
    assert!(native_focused(&harness), "typing w keeps the field");
    assert_eq!(focused_stop(&harness), Some(0));
}

/// Disabling `gamepad.studio_navigation` drops pad verbs so pages never jump
/// while testing controller detection, while keyboard navigation keeps working.
#[test]
fn disabled_studio_navigation_ignores_pad_verbs_but_keeps_keyboard() {
    let config = journey_config("studio_nav_off");
    let text = std::fs::read_to_string(&config).expect("journey config");
    let text = text.replacen("studio_navigation = true", "studio_navigation = false", 1);
    assert!(text.contains("studio_navigation = false"));
    std::fs::write(&config, text).expect("write journey config");
    let mut harness = require_harness([1440.0, 920.0], config);
    open_controller_tab(&mut harness, ControllerTab::Diagnostics);
    harness.step();

    press_verb(&mut harness, Verb::Next);
    press_verb(&mut harness, Verb::Previous);
    press_verb(&mut harness, Verb::Down);
    assert_eq!(harness.state().controller_tab, ControllerTab::Diagnostics);
    assert!(!harness.state().focus.is_active());

    // An unsaved draft flip to true must not override the saved false setting.
    harness.state_mut().model["gamepad"]["studio_navigation"] = serde_json::json!(true);
    harness.step();
    press_verb(&mut harness, Verb::Next);
    press_verb(&mut harness, Verb::Down);
    assert_eq!(harness.state().controller_tab, ControllerTab::Diagnostics);
    assert!(!harness.state().focus.is_active());

    // Keyboard verbs remain active so the user can still navigate without a pad.
    key(&mut harness, egui::Key::ArrowDown);
    assert!(harness.state().focus.is_active());
}
