//! S6 journeys: every section reached and edited with pad verbs only,
//! through `section > page > group > field > editor`. Each journey starts in
//! pointer mode on the default page and selects its section and page by
//! verbs too.

use super::*;
use crate::focus::{FieldKind, ItemGroup, NavNode, NodeKind, page_id, section_id};
use crate::tree::CRUMB;

/// Pad verbs to `section`, confirm into it, then to `page` and into it.
fn open_by_verbs(harness: &mut Harness<StudioApp>, section: Section, page: Option<usize>) {
    let index = section.index();
    goto(harness, section_id(index));
    press_verb(harness, Verb::Confirm);
    assert_eq!(
        harness.state().section,
        section,
        "confirm selects the section"
    );
    if let Some(page) = page {
        goto(harness, page_id(index, page));
        press_verb(harness, Verb::Confirm);
        assert_eq!(harness.state().current_page(), Some(page));
    }
}

/// The registered field labelled `label`.
fn field(harness: &Harness<StudioApp>, label: &str) -> egui::Id {
    node_labelled(harness, label, |node| {
        matches!(node.kind, NodeKind::Field(_))
    })
}

fn crumb(parts: &[&str]) -> String {
    parts.join(CRUMB)
}

fn current(harness: &Harness<StudioApp>) -> NavNode {
    harness.state().focus.current().cloned().expect("a ring")
}

fn fresh(name: &str) -> Harness<'static, StudioApp> {
    let config = journey_config(name);
    require_harness([1440.0, 920.0], config)
}

fn fresh_gamepad(name: &str) -> Harness<'static, StudioApp> {
    let mut harness = fresh(name);
    let app = harness.state_mut();
    app.model["gamepad"]["enabled"] = serde_json::json!(true);
    app.loaded["gamepad"]["enabled"] = serde_json::json!(true);
    app.history_cursor["gamepad"]["enabled"] = serde_json::json!(true);
    app.synced_model["gamepad"]["enabled"] = serde_json::json!(true);
    harness.step();
    harness
}

/// Buttons: the drawing's A callout opens its dock as the editor; a dock
/// action assigns it; close returns to the callout.
#[test]
fn tree_buttons_assigns_through_the_dock() {
    let mut harness = fresh_gamepad("nav_tree_buttons");
    open_by_verbs(&mut harness, Section::Controller, Some(0));
    let south = harness
        .state()
        .buttons
        .callout_rects
        .iter()
        .position(|(code, _)| code == "BTN_SOUTH")
        .expect("the A callout");
    goto(&mut harness, ItemGroup::Callouts.item_id(south));
    assert!(harness.state().breadcrumb().starts_with(&crumb(&[
        "Controller",
        "Buttons",
        "Drawing"
    ])));
    press_verb(&mut harness, Verb::Confirm);
    assert!(
        harness.state().buttons.dock.is_some(),
        "confirm opens the dock"
    );
    let pick = node_labelled(&harness, "pointer.right", |node| {
        matches!(node.kind, NodeKind::Item(ItemGroup::Dock, _))
    });
    goto(&mut harness, pick);
    assert_eq!(
        harness.state().breadcrumb(),
        crumb(&["Controller", "Buttons", "Dock", "pointer.right"])
    );
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(
        journey_value(&harness, "gamepad.navi.bindings.BTN_SOUTH"),
        serde_json::json!("pointer.right")
    );
    press_verb(&mut harness, Verb::Close);
    assert!(harness.state().buttons.dock.is_none());
    assert_eq!(
        harness.state().focus.current_item(),
        Some((ItemGroup::Callouts, south))
    );
}

/// Analog: the Speed number in the Pointer card. Pad confirm opens the step
/// editor: right steps once, up ten times; close restores, confirm keeps.
#[test]
fn tree_analog_steps_a_number_in_its_editor() {
    let mut harness = fresh_gamepad("nav_tree_analog");
    open_by_verbs(&mut harness, Section::Controller, Some(1));
    let speed = field(&harness, "Speed");
    goto(&mut harness, speed);
    assert_eq!(current(&harness).field_kind(), Some(FieldKind::Number));
    assert_eq!(
        harness.state().breadcrumb(),
        crumb(&["Controller", "Analog", "Analog", "Pointer", "Speed"])
    );
    let before = journey_value(&harness, "gamepad.navi.pointer.speed");
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(harness.state().hint_state().0, "Edit");
    press_verb(&mut harness, Verb::Right);
    assert_ne!(
        journey_value(&harness, "gamepad.navi.pointer.speed"),
        before
    );
    press_verb(&mut harness, Verb::Close);
    assert_eq!(
        journey_value(&harness, "gamepad.navi.pointer.speed"),
        before,
        "close cancels and restores the value"
    );
    press_verb(&mut harness, Verb::Confirm);
    press_verb(&mut harness, Verb::Up);
    let stepped = journey_value(&harness, "gamepad.navi.pointer.speed");
    press_verb(&mut harness, Verb::Confirm);
    assert!(harness.state().field_edit.is_none());
    assert_eq!(
        journey_value(&harness, "gamepad.navi.pointer.speed"),
        stepped
    );
    assert!(
        stepped.as_f64().unwrap() > before.as_f64().unwrap(),
        "up steps ten times up: {before} -> {stepped}"
    );
}

/// Diagnostics is read-only: verbs reach its live card and scroll to it.
#[test]
fn tree_diagnostics_reaches_the_live_card() {
    let mut harness = fresh_gamepad("nav_tree_diagnostics");
    open_by_verbs(&mut harness, Section::Controller, Some(2));
    let card = node_labelled(&harness, "Diagnostics", |node| {
        matches!(node.kind, NodeKind::Group { .. })
    });
    goto(&mut harness, card);
    assert_eq!(
        harness.state().breadcrumb(),
        crumb(&["Controller", "Diagnostics", "Diagnostics"])
    );
    assert_eq!(harness.state().hint_state().0, "Groups");
}

/// Device: the Preset combo through its list popover.
#[test]
fn tree_device_picks_from_a_list() {
    let mut harness = fresh_gamepad("nav_tree_device");
    open_by_verbs(&mut harness, Section::Controller, Some(3));
    let preset = field(&harness, "Preset");
    goto(&mut harness, preset);
    assert_eq!(current(&harness).field_kind(), Some(FieldKind::Choice));
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(harness.state().hint_state().0, "List");
    press_verb(&mut harness, Verb::Down);
    press_verb(&mut harness, Verb::Down);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(
        journey_value(&harness, "gamepad.preset"),
        serde_json::json!("xbox")
    );
}

/// FlyDigi: the profile name through the on-screen keyboard.
#[test]
fn tree_flydigi_types_a_name_on_screen() {
    let mut harness = open_flydigi(crate::flydigi::fixture::FixtureState::Idle);
    harness.state_mut().section = Section::Controller;
    harness.step();
    open_by_verbs(&mut harness, Section::FlyDigi, None);
    let before = harness
        .state()
        .flydigi
        .config
        .as_ref()
        .unwrap()
        .name
        .clone();
    goto_stop(&mut harness, 10);
    assert_eq!(current(&harness).field_kind(), Some(FieldKind::Text));
    press_verb(&mut harness, Verb::Confirm);
    assert!(
        harness.state().osk.is_some(),
        "pad confirm opens the keyboard"
    );
    press_verb(&mut harness, Verb::Confirm);
    press_verb(&mut harness, Verb::Close);
    assert_eq!(
        harness.state().flydigi.config.as_ref().unwrap().name,
        format!("{before}q")
    );
}

/// Popup: one edit on every tab, switching tabs with next and previous.
#[test]
fn tree_popup_edits_every_tab() {
    let mut harness = fresh("nav_tree_popup");
    open_by_verbs(&mut harness, Section::Popup, Some(0));

    // Panel & Placements: the Outputs segment.
    let before = journey_value(&harness, "popup.outputs");
    goto_stop(&mut harness, 1);
    press_verb(&mut harness, Verb::Confirm);
    assert_ne!(journey_value(&harness, "popup.outputs"), before);

    // Behavior: next keeps the depth; a toggle flips in place.
    press_verb(&mut harness, Verb::Next);
    assert_eq!(harness.state().popup_tab, PopupTab::BehaviorPeekAnimation);
    let outside = journey_value(&harness, "behavior.close_on_outside_click");
    let toggle = field(&harness, "Outside Click");
    goto(&mut harness, toggle);
    assert_eq!(current(&harness).field_kind(), Some(FieldKind::Toggle));
    press_verb(&mut harness, Verb::Confirm);
    assert_ne!(
        journey_value(&harness, "behavior.close_on_outside_click"),
        outside
    );

    // Theme & Colors: the colour editor on the first colour field.
    press_verb(&mut harness, Verb::Next);
    assert_eq!(harness.state().popup_tab, PopupTab::Theme);
    let (stop, path) = harness
        .state()
        .colour_stops
        .first()
        .cloned()
        .expect("colour");
    let colour = journey_value(&harness, &path);
    goto_stop(&mut harness, stop);
    press_verb(&mut harness, Verb::Confirm);
    assert!(harness.state().colour_edit.is_some());
    press_verb(&mut harness, Verb::Right);
    press_verb(&mut harness, Verb::Close);
    assert_ne!(journey_value(&harness, &path), colour);

    // Inputs: the confirm-button switch picks Circle.
    press_verb(&mut harness, Verb::Next);
    assert_eq!(harness.state().popup_tab, PopupTab::Inputs);
    goto_stop(&mut harness, 2);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(
        journey_value(&harness, "gamepad.popup_confirm_button"),
        serde_json::json!("circle")
    );
    // Previous wraps back through the tabs.
    press_verb(&mut harness, Verb::Previous);
    assert_eq!(harness.state().popup_tab, PopupTab::Theme);

    // Bars: top-level section reached by verbs; Enabled flips.
    open_by_verbs(&mut harness, Section::Bars, None);
    let bars = journey_value(&harness, "bars_enabled");
    let enabled = field(&harness, "Enabled");
    goto(&mut harness, enabled);
    press_verb(&mut harness, Verb::Confirm);
    assert_ne!(journey_value(&harness, "bars_enabled"), bars);
}

/// Keyboard: the key filter through the on-screen keyboard.
#[test]
fn tree_keyboard_filters_on_screen() {
    let mut harness = fresh("nav_tree_keyboard");
    open_by_verbs(&mut harness, Section::Keyboard, None);
    goto_stop(&mut harness, 0);
    assert!(
        harness
            .state()
            .breadcrumb()
            .starts_with(&crumb(&["Keyboard", "Search and Filter"]))
    );
    press_verb(&mut harness, Verb::Confirm);
    assert!(harness.state().osk.is_some());
    press_verb(&mut harness, Verb::Confirm);
    press_verb(&mut harness, Verb::Close);
    assert_eq!(harness.state().keymap_search, "q");
}

/// The chrome bars sit past the page: down past the last group reaches the
/// actions, and Undo there reverts an edit.
#[test]
fn tree_actions_bar_undoes_an_edit() {
    let mut harness = fresh_gamepad("nav_tree_actions");
    open_by_verbs(&mut harness, Section::Controller, Some(3));
    let enabled = field(&harness, "Studio Navigation");
    goto(&mut harness, enabled);
    let before = journey_value(&harness, "gamepad.studio_navigation");
    press_verb(&mut harness, Verb::Confirm);
    assert_ne!(journey_value(&harness, "gamepad.studio_navigation"), before);
    let undo = harness.state().content_focus[harness.state().content_focus.len() - 7].0;
    goto(&mut harness, undo);
    assert!(harness.state().breadcrumb().contains("Actions"));
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(journey_value(&harness, "gamepad.studio_navigation"), before);
}

/// Runtime twin of the `studio-field-activation` rule: on every page, each
/// field that confirm clicks senses a click, and every other field has a
/// kind with its own editor.
#[test]
fn every_registered_field_has_a_non_pointer_activation() {
    let mut harness = open_flydigi(crate::flydigi::fixture::FixtureState::Idle);
    harness.state_mut().model["gamepad"]["enabled"] = serde_json::json!(true);
    harness.state_mut().peripherals.seed_fixture(
        niri_xmb::peripherals::model::factory_defaults_map(),
        std::collections::BTreeMap::new(),
        niri_xmb::peripherals::model::PedalConfig::default(),
        crate::peripherals::MonitorSnapshot::default(),
        false,
    );
    let mut pages: Vec<(Section, Option<usize>)> = (0..PopupTab::ALL.len())
        .map(|page| (Section::Popup, Some(page)))
        .collect();
    pages.push((Section::Bars, None));
    pages.push((Section::Keyboard, None));
    pages.extend((0..ControllerTab::ALL.len()).map(|page| (Section::Controller, Some(page))));
    pages.push((Section::FlyDigi, None));
    pages.extend(
        (0..crate::peripherals::TartarusTab::ALL.len()).map(|page| (Section::Tartarus, Some(page))),
    );
    let mut checked = 0;
    for (section, page) in pages {
        {
            let app = harness.state_mut();
            app.section = section;
            match (section, page) {
                (Section::Controller, Some(page)) => app.controller_tab = ControllerTab::ALL[page],
                (Section::Popup, Some(page)) => app.popup_tab = PopupTab::ALL[page],
                (Section::Tartarus, Some(page)) => {
                    app.peripherals.tab = crate::peripherals::TartarusTab::ALL[page];
                }
                _ => {}
            }
        }
        harness.step();
        harness.step();
        for node in harness.state().focus.nodes() {
            let Some(kind) = node.field_kind() else {
                continue;
            };
            if matches!(kind, FieldKind::Action | FieldKind::Toggle) {
                let response = harness.ctx.read_response(node.id);
                assert!(
                    response.is_some_and(|response| response.sense.senses_click()),
                    "{section:?} {page:?}: field {:?} {:?} at {:?} senses no click",
                    node.label,
                    node.id,
                    node.rect
                );
            }
            checked += 1;
        }
    }
    assert!(
        checked > 300,
        "the walk covered the pages: {checked} fields"
    );
}
