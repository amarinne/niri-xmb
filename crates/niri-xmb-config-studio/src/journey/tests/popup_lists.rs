//! S7b journeys: Popup list Groups by pad verbs only. A placement and a bar
//! are added through "+ Add", edited inside their row Group, and deleted
//! through the confirmation (close cancels, then Delete confirms).

use super::*;
use crate::focus::{Chrome, FieldKind, NodeKind, page_id, section_id};
use crate::sections::list;

fn fresh(name: &str) -> Harness<'static, StudioApp> {
    require_harness([1440.0, 920.0], journey_config(name))
}

/// Pad verbs to the Popup section and its page `page`.
fn open_popup_page(harness: &mut Harness<StudioApp>, page: usize) {
    let index = Section::Popup.index();
    goto(harness, section_id(index));
    press_verb(harness, Verb::Confirm);
    goto(harness, page_id(index, page));
    press_verb(harness, Verb::Confirm);
    assert_eq!(harness.state().current_page(), Some(page));
}

fn count(harness: &Harness<StudioApp>, path: &str) -> usize {
    get_path(&harness.state().model, path)
        .and_then(serde_json::Value::as_array)
        .map_or(0, Vec::len)
}

fn value(harness: &Harness<StudioApp>, path: &str) -> serde_json::Value {
    get_path(&harness.state().model, path)
        .cloned()
        .unwrap_or(serde_json::Value::Null)
}

/// Inline validation messages for `prefix` and its children.
fn errors(harness: &Harness<StudioApp>, prefix: &str) -> Vec<String> {
    harness
        .state()
        .field_errors
        .iter()
        .filter(|error| error.path == prefix || error.path.starts_with(&format!("{prefix}.")))
        .map(|error| error.message.clone())
        .collect()
}

/// The card Group titled `title`.
fn card(harness: &Harness<StudioApp>, title: &str) -> egui::Id {
    node_labelled(harness, title, |node| {
        matches!(node.kind, NodeKind::Group { .. })
    })
}

/// Children of `parent` in reading order.
fn children(harness: &Harness<StudioApp>, parent: egui::Id) -> Vec<crate::focus::NavNode> {
    harness
        .state()
        .focus
        .children(parent)
        .into_iter()
        .cloned()
        .collect()
}

/// The last field of a list Group: its "+ Add" row.
fn add_row(harness: &Harness<StudioApp>, list: egui::Id) -> egui::Id {
    children(harness, list)
        .into_iter()
        .rev()
        .find(|node| matches!(node.kind, NodeKind::Field(_)))
        .expect("the list ends with + Add")
        .id
}

/// The Delete field of row Group `row`: the first field, in its header.
fn delete_field(harness: &Harness<StudioApp>, row: egui::Id) -> egui::Id {
    children(harness, row)
        .into_iter()
        .find(|node| matches!(node.kind, NodeKind::Field(_)) && node.label == "Delete")
        .expect("the row has a Delete field")
        .id
}

fn ring(harness: &Harness<StudioApp>) -> egui::Id {
    harness.state().focus.current_id().expect("a ring")
}

/// Delete row `key` by verbs: close on the confirmation cancels and returns
/// the ring to Delete; right then confirm deletes.
fn delete_by_verbs(harness: &mut Harness<StudioApp>, key: &str, list_path: &str) {
    let before = count(harness, list_path);
    let delete = delete_field(harness, list::row_id(key));
    goto(harness, delete);
    press_verb(harness, Verb::Confirm);
    assert!(
        list::delete_open(&harness.ctx, key),
        "Delete opens a dialog"
    );
    let cancel = ring(harness);
    assert_eq!(
        harness
            .state()
            .focus
            .node(cancel)
            .map(|node| node.label.clone()),
        Some("Cancel".to_string()),
        "the dialog opens on Cancel"
    );
    assert_eq!(
        harness
            .state()
            .focus
            .node(cancel)
            .and_then(|node| node.parent),
        Some(list::row_id(key)),
        "Cancel sits in the row Group"
    );
    press_verb(harness, Verb::Close);
    assert!(!list::delete_open(&harness.ctx, key), "close cancels");
    assert_eq!(count(harness, list_path), before, "cancel keeps the row");
    assert_eq!(ring(harness), delete, "the ring returns to Delete");

    press_verb(harness, Verb::Confirm);
    assert!(list::delete_open(&harness.ctx, key));
    press_verb(harness, Verb::Right);
    press_verb(harness, Verb::Confirm);
    assert_eq!(count(harness, list_path), before - 1, "Delete removes it");
    assert!(!list::delete_open(&harness.ctx, key));
}

/// Panel: "+ Add placement" seeds a valid row and moves the ring onto it;
/// an X chip edits it inside the row; Delete cancels, then deletes.
#[test]
fn popup_placements_add_edit_delete_by_verbs() {
    let mut harness = fresh("s7b_placements");
    open_popup_page(&mut harness, 0);
    let before = count(&harness, "popup.placements");
    let placements = card(&harness, "Placements");
    let add = add_row(&harness, placements);
    goto(&mut harness, add);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(count(&harness, "popup.placements"), before + 1);
    let key = format!("popup.placements.{before}");
    let row = list::row_id(&key);
    // The new row draws one frame after the click.
    harness.step();
    assert_eq!(ring(&harness), row, "the new row takes the ring");
    let output = value(&harness, &format!("{key}.output"));
    assert!(
        output.as_str().is_some_and(|name| !name.is_empty()),
        "the seed names an output: {output}"
    );
    assert!(
        errors(&harness, &key).is_empty(),
        "the seeded placement is valid"
    );
    assert_eq!(
        harness.state().focus.node(row).and_then(|node| node.parent),
        Some(placements),
        "the row is a Group of the list"
    );

    // Edit: a chip of the X segment, inside the row.
    press_verb(&mut harness, Verb::Confirm);
    let x = format!("{key}.x");
    let was = value(&harness, &x);
    let chips: Vec<_> = children(&harness, row)
        .into_iter()
        .filter(|node| node.label == "X")
        .collect();
    assert_eq!(chips.len(), 3, "left, center, right");
    let other = chips
        .iter()
        .find(|chip| {
            let index = chips.iter().position(|c| c.id == chip.id).unwrap();
            serde_json::json!(["left", "center", "right"][index]) != was
        })
        .expect("an unselected chip")
        .id;
    goto(&mut harness, other);
    assert_eq!(
        harness.state().focus.current().and_then(|n| n.field_kind()),
        Some(FieldKind::Action)
    );
    press_verb(&mut harness, Verb::Confirm);
    assert_ne!(value(&harness, &x), was, "confirm picks the chip");

    delete_by_verbs(&mut harness, &key, "popup.placements");
    assert_eq!(count(&harness, "popup.placements"), before);
}

/// Bars: the same list pattern below the Enabled toggle on the top-level Bars section.
#[test]
fn popup_bars_add_and_delete_by_verbs() {
    let mut harness = fresh("s7b_bars");
    goto(&mut harness, section_id(Section::Bars.index()));
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(harness.state().section, Section::Bars);
    let before = count(&harness, "bars");
    let bars = card(&harness, "Bars");
    let add = add_row(&harness, bars);
    goto(&mut harness, add);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(count(&harness, "bars"), before + 1);
    harness.step();
    let key = format!("bars.{before}");
    assert_eq!(ring(&harness), list::row_id(&key));
    assert!(errors(&harness, &key).is_empty());
    delete_by_verbs(&mut harness, &key, "bars");
}

/// Every field on every Panel tab sits in a Group, and the editors that
/// confirm opens are registered: text boxes open the keyboard, colour boxes
/// the colour editor.
#[test]
fn popup_tabs_group_every_field_and_mark_editors() {
    let mut harness = fresh("s7b_popup_kinds");
    harness.state_mut().model["popup"]["placements"] = serde_json::json!([
        {"output": "HDMI-A-1", "x": "right", "y": "center", "margin": 48.0},
        {"output": "HDMI-A-2", "x": "left", "y": "center", "margin": 48.0},
    ]);
    harness.step();
    open_popup_page(&mut harness, 0);
    for page in 0..crate::PopupTab::ALL.len() {
        if page > 0 {
            press_verb(&mut harness, Verb::Next);
        }
        assert_eq!(harness.state().current_page(), Some(page));
        let root = harness.state().content_root_id();
        let app = harness.state();
        let fields: Vec<_> = app
            .focus
            .nodes()
            .iter()
            .filter(|node| matches!(node.kind, NodeKind::Field(_)))
            .filter(|node| {
                let chain = app.focus.chain(node.id);
                chain.contains(&root)
                    && !chain.contains(&Chrome::Toolbar.id())
                    && !chain.contains(&Chrome::Actions.id())
            })
            .collect();
        assert!(!fields.is_empty());
        for field in &fields {
            assert_ne!(
                field.parent,
                Some(root),
                "page {page}: field {:?} at {:?} is not in a Group",
                field.label,
                field.rect
            );
        }
        let kinds = |kind| {
            fields
                .iter()
                .filter(|node| node.field_kind() == Some(kind))
                .count()
        };
        // Placements: output texts; Theme: colours; Inputs: keys and buttons of the eight verbs.
        match page {
            0 => assert!(kinds(FieldKind::Text) >= 2),
            2 => assert!(kinds(FieldKind::Colour) >= 10),
            3 => assert_eq!(kinds(FieldKind::Text), 16),
            _ => {}
        }
    }
}
