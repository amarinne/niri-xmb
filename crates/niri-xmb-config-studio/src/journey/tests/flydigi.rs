//! S7b journeys: the FlyDigi page by pad verbs only. Its cards are Groups;
//! mapping rows, macros and macro steps are list Groups with "+ Add" and a
//! confirmed Delete; curves pick a sample; the selected LED unit is edited
//! by numbers, and close in a step editor restores the lighting too.
//!
//! Group ids are keyed and stable. Field ids are egui auto-ids that can
//! shift while the page settles, so every target is re-resolved each step.

use super::*;
use crate::focus::{FieldKind, NavNode, NodeKind, section_id};
use crate::sections::list;
use niri_xmb::flydigi::config::KeyTarget;

/// The fixture page, reached from the Controller section by verbs.
fn open_by_verbs() -> Harness<'static, StudioApp> {
    let mut harness = open_flydigi(FixtureState::Idle);
    harness.state_mut().section = Section::Controller;
    harness.step();
    goto(&mut harness, section_id(Section::FlyDigi.index()));
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(harness.state().section, Section::FlyDigi);
    harness
}

fn config<'a>(harness: &'a Harness<StudioApp>) -> &'a niri_xmb::flydigi::config::ControllerConfig {
    harness
        .state()
        .flydigi
        .config
        .as_ref()
        .expect("a loaded slot")
}

fn card(harness: &Harness<StudioApp>, title: &str) -> egui::Id {
    node_labelled(harness, title, |node| {
        matches!(node.kind, NodeKind::Group { .. })
    })
}

/// The fields of `parent` in reading order.
fn fields(harness: &Harness<StudioApp>, parent: egui::Id) -> Vec<NavNode> {
    harness
        .state()
        .focus
        .children(parent)
        .into_iter()
        .filter(|node| matches!(node.kind, NodeKind::Field(_)))
        .cloned()
        .collect()
}

/// The field `pick` chooses among the fields of `parent`, this frame.
fn field_of(
    harness: &Harness<StudioApp>,
    parent: egui::Id,
    pick: fn(&[NavNode]) -> Option<&NavNode>,
) -> egui::Id {
    let fields = fields(harness, parent);
    pick(&fields).map_or(parent, |node| node.id)
}

/// Verbs to the field `pick` chooses among the fields of `parent`.
fn goto_field(
    harness: &mut Harness<StudioApp>,
    parent: egui::Id,
    pick: fn(&[NavNode]) -> Option<&NavNode>,
) {
    crate::journey::goto_with(harness, |harness| field_of(harness, parent, pick));
}

/// A row's Delete: its first field named Delete.
fn header_delete(fields: &[NavNode]) -> Option<&NavNode> {
    fields.iter().find(|node| node.label == "Delete")
}

fn ring(harness: &Harness<StudioApp>) -> egui::Id {
    harness.state().focus.current_id().expect("a ring")
}

/// Confirm on Delete opens the dialog on Cancel; close cancels and returns
/// the ring to Delete; right and confirm delete.
fn delete_by_verbs(harness: &mut Harness<StudioApp>, key: &str) {
    let row = list::row_id(key);
    goto_field(harness, row, header_delete);
    press_verb(harness, Verb::Confirm);
    assert!(
        list::delete_open(&harness.ctx, key),
        "Delete opens a dialog"
    );
    assert_eq!(
        harness
            .state()
            .focus
            .current()
            .map(|node| node.label.clone()),
        Some("Cancel".to_string()),
        "the dialog opens on Cancel"
    );
    press_verb(harness, Verb::Close);
    assert!(!list::delete_open(&harness.ctx, key), "close cancels");
    assert_eq!(
        ring(harness),
        field_of(harness, row, header_delete),
        "the ring returns to Delete"
    );
    press_verb(harness, Verb::Confirm);
    assert!(list::delete_open(&harness.ctx, key));
    press_verb(harness, Verb::Right);
    press_verb(harness, Verb::Confirm);
    assert!(!list::delete_open(&harness.ctx, key));
}

/// The nine collapsible cards are Groups of the page.
#[test]
fn flydigi_cards_are_groups() {
    let harness = open_by_verbs();
    let root = harness.state().content_root_id();
    for title in [
        "Slot Profile",
        "Key Mapping",
        "Stick Curve",
        "Trigger Response",
        "Motion Sensing",
        "Vibration",
        "Macros",
        "Lighting",
        "Backups",
    ] {
        let id = card(&harness, title);
        assert_eq!(
            harness.state().focus.node(id).and_then(|node| node.parent),
            Some(root),
            "{title} is a page Group"
        );
    }
}

/// Mapping: "+ Add" lists the next unchanged face button as a row Group
/// with the ring on it; its target is picked from the list, the Turbo chip
/// toggles, and Delete maps the key back to itself.
#[test]
fn flydigi_mapping_row_add_edit_delete_by_verbs() {
    let mut harness = open_by_verbs();
    let key = *crate::flydigi::labels::KEY_GROUPS[0]
        .keys
        .iter()
        .find(|index| {
            let key = &config(&harness).keys[**index];
            key.target == KeyTarget::Identity && key.turbo == 0
        })
        .expect("an unchanged face button");
    let mapping = card(&harness, "Key Mapping");
    // After the header toggle, the first field is the face column's "+ Add".
    goto_field(&mut harness, mapping, |fields| fields.get(1));
    press_verb(&mut harness, Verb::Confirm);
    harness.step();
    let row_key = format!("flydigi.key.{key}");
    let row = list::row_id(&row_key);
    assert_eq!(ring(&harness), row, "the added row takes the ring");

    // The target list picks a mapping.
    goto_field(&mut harness, row, |fields| fields.first());
    assert_eq!(
        harness
            .state()
            .focus
            .current()
            .and_then(NavNode::field_kind),
        Some(FieldKind::Choice)
    );
    press_verb(&mut harness, Verb::Confirm);
    press_verb(&mut harness, Verb::Down);
    press_verb(&mut harness, Verb::Confirm);
    assert_ne!(config(&harness).keys[key].target, KeyTarget::Identity);

    // The Turbo chip toggles in place.
    goto_field(&mut harness, row, |fields| fields.get(1));
    press_verb(&mut harness, Verb::Confirm);
    assert!(
        config(&harness).keys[key].turbo > 0,
        "confirm toggles Turbo"
    );

    delete_by_verbs(&mut harness, &row_key);
    let mapped = &config(&harness).keys[key];
    assert_eq!(mapped.target, KeyTarget::Identity);
    assert_eq!(mapped.turbo, 0);
    harness.step();
    assert!(
        harness.state().focus.node(row).is_none(),
        "the unmapped key leaves the list"
    );
}

/// Macros: "+ Add macro" and "+ Add step" seed valid rows that take the
/// ring; the step and then the macro delete through their dialogs.
#[test]
fn flydigi_macro_and_step_add_delete_by_verbs() {
    let mut harness = open_by_verbs();
    assert!(config(&harness).macros.is_empty());
    let macros = card(&harness, "Macros");
    goto_field(&mut harness, macros, |fields| fields.first());
    press_verb(&mut harness, Verb::Confirm);
    harness.step();
    assert_eq!(config(&harness).macros.len(), 1);
    let macro_row = list::row_id("flydigi.macro.0");
    assert_eq!(ring(&harness), macro_row);
    assert!(config(&harness).to_bytes().is_ok(), "the seed encodes");

    goto_field(&mut harness, macro_row, |fields| fields.last());
    press_verb(&mut harness, Verb::Confirm);
    harness.step();
    assert_eq!(config(&harness).macros[0].steps.len(), 2);
    let step_key = "flydigi.macro.0.step.1";
    let step_row = list::row_id(step_key);
    assert_eq!(ring(&harness), step_row);
    assert_eq!(
        harness
            .state()
            .focus
            .node(step_row)
            .and_then(|node| node.parent),
        Some(macro_row),
        "steps are Groups of their macro"
    );

    delete_by_verbs(&mut harness, step_key);
    assert_eq!(config(&harness).macros[0].steps.len(), 1);
    delete_by_verbs(&mut harness, "flydigi.macro.0");
    assert!(config(&harness).macros.is_empty());
}

/// Curves: the sample picker selects the second sample and the Output
/// number steps it by one.
#[test]
fn flydigi_curve_sample_steps_by_verbs() {
    let mut harness = open_by_verbs();
    let before = config(&harness).sticks.left.points;
    let left = list::row_id("flydigi.stick-curve-0");
    assert_eq!(
        fields(&harness, left)
            .iter()
            .map(|node| node.label.as_str())
            .collect::<Vec<_>>(),
        ["Sample", "Output"]
    );
    goto_field(&mut harness, left, |fields| fields.first());
    press_verb(&mut harness, Verb::Confirm);
    press_verb(&mut harness, Verb::Right);
    press_verb(&mut harness, Verb::Confirm);
    goto_field(&mut harness, left, |fields| fields.get(1));
    assert_eq!(
        harness
            .state()
            .focus
            .current()
            .and_then(NavNode::field_kind),
        Some(FieldKind::Number)
    );
    press_verb(&mut harness, Verb::Confirm);
    press_verb(&mut harness, Verb::Left);
    press_verb(&mut harness, Verb::Confirm);
    let after = config(&harness).sticks.left.points;
    assert_eq!(after[0], before[0]);
    assert_eq!(after[1], before[1].saturating_sub(1), "sample 2 stepped");
}

/// Lighting: confirm on a swatch selects its unit; the Red number steps in
/// its editor, and close restores the lighting from before editing.
#[test]
fn flydigi_led_edit_cancels_by_verbs() {
    let mut harness = open_by_verbs();
    goto_field(&mut harness, list::row_id("flydigi.led.1"), |fields| {
        fields.get(3)
    });
    press_verb(&mut harness, Verb::Confirm);
    // The editor sits above the grid: it shows the new unit one frame on.
    harness.step();
    let editor = list::row_id("flydigi.led.selected");
    assert_eq!(
        harness
            .state()
            .focus
            .node(editor)
            .map(|node| node.label.clone()),
        Some("Group 02, Unit 04".to_string()),
        "confirm on a swatch selects its unit"
    );
    let led = |harness: &Harness<StudioApp>| harness.state().flydigi.led().cloned();
    let before = led(&harness);
    goto_field(&mut harness, editor, |fields| {
        fields.iter().find(|node| node.label == "Red")
    });
    press_verb(&mut harness, Verb::Confirm);
    assert!(
        harness.state().field_edit.is_some(),
        "the step editor opens"
    );
    press_verb(&mut harness, Verb::Up);
    let stepped = led(&harness);
    assert_ne!(
        stepped.as_ref().map(|led| led.groups[1].units[3].r),
        before.as_ref().map(|led| led.groups[1].units[3].r),
        "up steps the red byte"
    );
    press_verb(&mut harness, Verb::Close);
    assert!(harness.state().field_edit.is_none());
    assert_eq!(led(&harness), before, "close restores the lighting");
}

/// Basic LED: the Lighting card starts with Mode, Period, Brightness and the
/// two colours; stepping Mode edits the profile and close restores it.
#[test]
fn flydigi_basic_led_steps_and_cancels_by_verbs() {
    let mut harness = open_by_verbs();
    let lighting = card(&harness, "Lighting");
    let labels: Vec<String> = fields(&harness, lighting)
        .iter()
        .map(|node| node.label.clone())
        .filter(|label| !label.is_empty())
        .collect();
    assert!(
        labels.starts_with(&[
            "Mode".to_string(),
            "Period".to_string(),
            "Brightness".to_string(),
            "Colour 0".to_string(),
            "Colour 1".to_string(),
        ]),
        "basic block fields: {labels:?}"
    );
    let before = config(&harness).led.clone();
    goto_field(&mut harness, lighting, |fields| {
        fields.iter().find(|node| node.label == "Mode")
    });
    press_verb(&mut harness, Verb::Confirm);
    assert!(
        harness.state().field_edit.is_some(),
        "the step editor opens"
    );
    press_verb(&mut harness, Verb::Up);
    assert_eq!(config(&harness).led.mode, before.mode + 10);
    press_verb(&mut harness, Verb::Close);
    assert_eq!(
        config(&harness).led,
        before,
        "close restores the basic block"
    );
}

/// The slot toolbar's Profile File box and file verbs are reachable by pad
/// verbs: confirm on the box opens the keyboard, and Export Slot writes the
/// editor's profile; Import Slot reads it back as an unsaved edit.
#[test]
fn flydigi_profile_file_import_export_by_verbs() {
    let mut harness = open_by_verbs();
    let path = std::env::temp_dir().join(format!(
        "niri-xmb-flydigi-journey-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    harness
        .state_mut()
        .flydigi
        .set_profile_path(path.display().to_string());
    harness.step();

    goto_with(&mut harness, |harness| {
        node_labelled(harness, "Profile File", |node| {
            matches!(node.kind, NodeKind::Field(FieldKind::Text))
        })
    });
    press_verb(&mut harness, Verb::Confirm);
    assert!(
        harness.state().osk.is_some(),
        "confirm on the path box opens the on-screen keyboard"
    );
    press_verb(&mut harness, Verb::Close);
    assert!(harness.state().osk.is_none());

    goto_with(&mut harness, |harness| {
        node_labelled(harness, "Export Slot", |node| {
            matches!(node.kind, NodeKind::Field(_))
        })
    });
    press_verb(&mut harness, Verb::Confirm);
    harness.step();
    assert!(path.is_file(), "Export Slot writes the profile file");
    let exported = config(&harness).name.clone();

    harness.state_mut().flydigi.config.as_mut().unwrap().name = "Journey Changed".to_string();
    goto_with(&mut harness, |harness| {
        node_labelled(harness, "Import Slot", |node| {
            matches!(node.kind, NodeKind::Field(_))
        })
    });
    press_verb(&mut harness, Verb::Confirm);
    harness.step();
    assert_eq!(
        config(&harness).name,
        exported,
        "Import Slot replaces the editor from the file"
    );
    assert!(
        harness.state().flydigi.dirty(),
        "import stays an unsaved edit until Save Slot"
    );
    let _ = std::fs::remove_file(&path);
}

/// A banner above the page (here the error banner; the daemon-down input
/// banner behaves the same) must not change page ids: the ring and a
/// pending Delete keep pointing at the same widgets.
#[test]
fn banner_above_the_page_keeps_page_ids() {
    let mut harness = open_by_verbs();
    let macros = card(&harness, "Macros");
    goto_field(&mut harness, macros, |fields| fields.first());
    let before = ring(&harness);
    harness.state_mut().error = "banner".to_string();
    harness.step();
    harness.step();
    assert_eq!(
        field_of(&harness, macros, |fields| fields.first()),
        before,
        "the field keeps its id under a new banner"
    );
    assert_eq!(ring(&harness), before, "the ring stays on it");
}

/// Switch Controller is reachable by pad verbs when a different controller
/// answers; dirty edits require inline confirmation (Keep Current / Discard & Switch).
#[test]
fn flydigi_switch_controller_confirms_dirty_edits_by_verbs() {
    let mut harness = open_by_verbs();
    harness.state_mut().flydigi.config.as_mut().unwrap().name = "Unsaved".to_string();
    harness.state_mut().flydigi.set_different_controller(true);
    harness.step();
    harness.step();

    goto_with(&mut harness, |harness| {
        node_labelled(harness, "Switch Controller", |node| {
            matches!(node.kind, NodeKind::Field(_))
        })
    });
    press_verb(&mut harness, Verb::Confirm);
    harness.step();
    assert!(
        harness.state().flydigi.pending_switch(),
        "dirty edits open the switch confirmation row"
    );

    goto_with(&mut harness, |harness| {
        node_labelled(harness, "Keep Current", |node| {
            matches!(node.kind, NodeKind::Field(_))
        })
    });
    press_verb(&mut harness, Verb::Confirm);
    harness.step();
    assert!(!harness.state().flydigi.pending_switch());
    assert_eq!(
        config(&harness).name,
        "Unsaved",
        "Keep Current preserves edits"
    );

    goto_with(&mut harness, |harness| {
        node_labelled(harness, "Switch Controller", |node| {
            matches!(node.kind, NodeKind::Field(_))
        })
    });
    press_verb(&mut harness, Verb::Confirm);
    harness.step();
    goto_with(&mut harness, |harness| {
        node_labelled(harness, "Discard & Switch", |node| {
            matches!(node.kind, NodeKind::Field(_))
        })
    });
    press_verb(&mut harness, Verb::Confirm);
    // Let the fixture worker complete the switch load.
    for _ in 0..50 {
        harness.step();
        if harness.state().flydigi.config.is_some() && !harness.state().flydigi.dirty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!harness.state().flydigi.pending_switch());
    assert!(!harness.state().flydigi.dirty());
    assert_ne!(config(&harness).name, "Unsaved");
}
