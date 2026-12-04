//! S7a controller-first curve point journeys.
use super::*;
use crate::focus::{FieldKind, NodeKind, page_id, section_id};

pub(super) fn open(harness: &mut Harness<StudioApp>, section: Section, page: Option<usize>) {
    if section == Section::Controller {
        let app = harness.state_mut();
        app.model["gamepad"]["enabled"] = serde_json::json!(true);
        app.loaded["gamepad"]["enabled"] = serde_json::json!(true);
        app.history_cursor["gamepad"]["enabled"] = serde_json::json!(true);
        app.synced_model["gamepad"]["enabled"] = serde_json::json!(true);
        harness.step();
    }
    goto(harness, section_id(section.index()));
    press_verb(harness, Verb::Confirm);
    if let Some(page) = page {
        goto(harness, page_id(section.index(), page));
        press_verb(harness, Verb::Confirm);
    }
}

pub(super) fn field(harness: &Harness<StudioApp>, label: &str) -> egui::Id {
    node_labelled(harness, label, |node| {
        matches!(node.kind, NodeKind::Field(_))
    })
}

fn run(harness: &mut Harness<StudioApp>, label: &str) {
    let id = field(harness, label);
    goto(harness, id);
    press_verb(harness, Verb::Confirm);
}

#[test]
fn analog_points_add_edit_cancel_and_delete_by_verbs() {
    let mut harness = require_harness([1440.0, 1100.0], journey_config("s7a_analog"));
    open(&mut harness, Section::Controller, Some(1));
    let path = "gamepad.navi.pointer.trigger_points";
    assert_eq!(journey_value(&harness, path), serde_json::json!([]));
    run(&mut harness, "+ Point");
    assert_eq!(journey_value(&harness, path).as_array().unwrap().len(), 1);
    for (label, key) in [("Pull", "pull"), ("Output", "output")] {
        let before = journey_value(&harness, path)[0][key].as_f64().unwrap();
        run(&mut harness, label);
        assert_eq!(
            harness.state().focus.current().unwrap().field_kind(),
            Some(FieldKind::Number)
        );
        press_verb(&mut harness, Verb::Right);
        press_verb(&mut harness, Verb::Confirm);
        assert!(journey_value(&harness, path)[0][key].as_f64().unwrap() > before);
    }
    assert!(
        harness.state().field_errors.is_empty(),
        "valid seed and edits: {:?}",
        harness.state().field_errors
    );
    run(&mut harness, "Delete Point");
    // Safe initial choice: confirm cancels.
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(journey_value(&harness, path).as_array().unwrap().len(), 1);
    run(&mut harness, "Delete Point");
    press_verb(&mut harness, Verb::Close);
    assert_eq!(journey_value(&harness, path).as_array().unwrap().len(), 1);
    run(&mut harness, "Delete Point");
    press_verb(&mut harness, Verb::Right);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(journey_value(&harness, path), serde_json::json!([]));
    // Minimum is zero. No delete field remains.
    assert!(
        !harness
            .state()
            .focus
            .nodes()
            .iter()
            .any(|node| node.label == "Delete Point" && matches!(node.kind, NodeKind::Field(_)))
    );
    for label in ["Trigger Deadzone", "Full Pull", "Trigger Curve"] {
        run(&mut harness, label);
        press_verb(&mut harness, Verb::Right);
        press_verb(&mut harness, Verb::Close);
    }
}

#[test]
fn analog_selector_reaches_every_point_and_adds_valid_points() {
    let mut harness = require_harness([1440.0, 1100.0], journey_config("s7a_selector"));
    open(&mut harness, Section::Controller, Some(1));
    run(&mut harness, "+ Point");
    // Stepping the Point selector must never mutate the config by adding a point.
    run(&mut harness, "Point");
    press_verb(&mut harness, Verb::Right);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(
        journey_value(&harness, "gamepad.navi.pointer.trigger_points")
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Explicit "+ Point" button adds the second point.
    run(&mut harness, "+ Point");
    assert_eq!(
        journey_value(&harness, "gamepad.navi.pointer.trigger_points")
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(harness.state().field_errors.is_empty());
    run(&mut harness, "Point");
    press_verb(&mut harness, Verb::Left);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(harness.state().selected_point.unwrap().1, 0);
}

fn curve_field(harness: &Harness<StudioApp>, curve: &str, label: &str) -> egui::Id {
    harness
        .state()
        .focus
        .nodes()
        .iter()
        .find(|node| {
            node.label == label
                && matches!(node.kind, NodeKind::Field(_))
                && harness.state().focus.chain(node.id).iter().any(|id| {
                    harness
                        .state()
                        .focus
                        .node(*id)
                        .is_some_and(|parent| parent.label == curve)
                })
        })
        .unwrap_or_else(|| panic!("{curve}: {label}"))
        .id
}

fn curve_run(harness: &mut Harness<StudioApp>, curve: &str, label: &str) {
    goto_with(harness, |harness| curve_field(harness, curve, label));
    press_verb(harness, Verb::Confirm);
}

#[test]
fn analog_both_curves_reach_edit_and_delete_all_five_points() {
    let mut harness = require_harness([1440.0, 1100.0], journey_config("s7a_all_points"));
    open(&mut harness, Section::Controller, Some(1));
    goto_stop(&mut harness, 2); // Sync, before any curve fields.
    press_verb(&mut harness, Verb::Confirm);
    for (curve, path) in [
        ("Pointer Curve", "gamepad.navi.pointer.trigger_points"),
        ("Scroll Curve", "gamepad.navi.pointer.scroll_trigger_points"),
    ] {
        for _ in 0..5 {
            curve_run(&mut harness, curve, "+ Point");
        }
        assert_eq!(journey_value(&harness, path).as_array().unwrap().len(), 5);
        curve_run(&mut harness, curve, "+ Point");
        assert_eq!(
            journey_value(&harness, path).as_array().unwrap().len(),
            5,
            "daemon maximum"
        );
        // Five left steps reach every point, including wrap past + Point.
        for _ in 0..6 {
            curve_run(&mut harness, curve, "Point");
            press_verb(&mut harness, Verb::Left);
            press_verb(&mut harness, Verb::Confirm);
            for label in ["Pull", "Output"] {
                curve_run(&mut harness, curve, label);
                press_verb(&mut harness, Verb::Right);
                press_verb(&mut harness, Verb::Confirm);
            }
            assert!(
                harness.state().field_errors.is_empty(),
                "{:?}",
                harness.state().field_errors
            );
        }
        for count in (0..5).rev() {
            curve_run(&mut harness, curve, "Delete Point");
            assert_eq!(harness.state().focus.current().unwrap().label, "Keep Point");
            press_verb(&mut harness, Verb::Right);
            press_verb(&mut harness, Verb::Confirm);
            assert_eq!(
                journey_value(&harness, path).as_array().unwrap().len(),
                count
            );
        }
    }
}

#[test]
fn analog_number_editor_survives_input_banner_relayout() {
    let mut harness = require_harness([1440.0, 1100.0], journey_config("s7a_banner"));
    open(&mut harness, Section::Controller, Some(1));
    run(&mut harness, "+ Point");
    run(&mut harness, "Pull");
    let before = journey_value(&harness, "gamepad.navi.pointer.trigger_points")[0]["pull"]
        .as_f64()
        .unwrap();
    // The delayed reconnect banner inserts widgets before the scroll area.
    {
        let mut live = harness.state().live.lock().unwrap();
        live.stream_alive = false;
        live.reconnects = 3;
        live.consecutive_reconnects = 3;
    }
    for _ in 0..5 {
        harness.step();
    }
    assert_eq!(harness.state().focus.current().unwrap().label, "Pull");
    press_verb(&mut harness, Verb::Right);
    press_verb(&mut harness, Verb::Confirm);
    assert!(
        journey_value(&harness, "gamepad.navi.pointer.trigger_points")[0]["pull"]
            .as_f64()
            .unwrap()
            > before
    );
    let node = harness.state().focus.current().unwrap();
    let scroll = harness.state().content_scroll_id.unwrap();
    let visible = harness.ctx.data_mut(|data| {
        data.get_temp::<egui::Rect>(scroll.with("viewport"))
            .unwrap()
    });
    assert!(
        visible.contains_rect(node.rect),
        "focused number must scroll into view: {:?}",
        node.rect
    );
}

#[test]
fn analog_page_keeps_input_assignments_read_only() {
    let mut harness = require_harness([1440.0, 1100.0], journey_config("s7a_readonly"));
    open(&mut harness, Section::Controller, Some(1));
    let forbidden = [
        "Decel Input",
        "Accel Input",
        "Pointer Source",
        "Scroll Source",
        "Edit on Buttons",
    ];
    for node in harness.state().focus.nodes() {
        if matches!(node.kind, NodeKind::Field(_)) {
            assert!(
                !forbidden.contains(&node.label.as_str()),
                "Analog must keep input assignments read-only without redirect buttons; found field {:?}",
                node.label
            );
        }
    }
}

#[test]
fn analog_hides_pointer_and_scroll_options_while_disabled() {
    let mut harness = require_harness([1440.0, 1100.0], journey_config("s7a_collapse"));
    open(&mut harness, Section::Controller, Some(1));
    let has_field = |h: &Harness<StudioApp>, label: &str| {
        h.state()
            .focus
            .nodes()
            .iter()
            .any(|node| matches!(node.kind, NodeKind::Field(_)) && node.label == label)
    };
    assert!(
        has_field(&harness, "Max Step"),
        "enabled pointer shows tuning"
    );
    assert!(
        has_field(&harness, "Invert X"),
        "enabled pointer shows invert"
    );

    harness.state_mut().model["gamepad"]["navi"]["pointer"]["enabled"] = serde_json::json!(false);
    harness.state_mut().model["gamepad"]["navi"]["pointer"]["scroll_enabled"] =
        serde_json::json!(false);
    harness.step();
    harness.step();

    for hidden in ["Speed", "Max Step", "Invert X", "Invert Y"] {
        assert!(
            !has_field(&harness, hidden),
            "UX-R-013: disabled pointer and scroll cards must hide `{hidden}`"
        );
    }

    harness.state_mut().model["gamepad"]["navi"]["pointer"]["enabled"] = serde_json::json!(true);
    harness.step();
    harness.step();
    assert!(
        has_field(&harness, "Max Step"),
        "UX-R-013: re-enabling pointer expands its tuning controls"
    );
}

#[test]
fn studio_test_harness_never_spawns_live_daemon_thread() {
    let harness = require_harness([1440.0, 920.0], journey_config("s7a_no_live"));
    assert!(
        harness.state().live_thread.is_none(),
        "test builds must not connect to the live user daemon socket"
    );
}
