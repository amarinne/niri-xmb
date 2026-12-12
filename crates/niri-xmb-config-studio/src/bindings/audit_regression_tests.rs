//! Regression tests for W6 audit fixes covering bindings, controller hotspots,
//! activators, combo identity, and anchored overlays (A5-01, A5-03, A5-12,
//! A5-15, A5-18).

use super::*;
use crate::controller::ControllerTab;
use crate::verbs::{Verb, VerbSource};

fn build_test_harness() -> egui_kittest::Harness<'static, StudioApp> {
    let config = std::path::PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../config/niri-xmb.toml.example"
    ));
    let mut harness = egui_kittest::Harness::builder()
        .with_size([1200.0, 900.0])
        .build_eframe(|cc| StudioApp::new(cc, config, crate::journey::daemon_binary()));
    harness.step();
    harness
}

#[test]
fn dock_focus_items_excludes_header_chrome_and_activate_rejects_invalid_actions() {
    let mut rects = PageRects::default();
    let sample = Rect::from_min_size(Pos2::ZERO, Vec2::splat(20.0));
    rects.picks = vec![
        ("dock:title".to_string(), sample),
        ("dock:search".to_string(), sample),
        ("dock:nothing".to_string(), sample),
        ("dock:default".to_string(), sample),
        ("dock:reset".to_string(), sample),
        ("dock:close".to_string(), sample),
        ("dock:pointer.scroll-up".to_string(), sample),
    ];
    let items: Vec<&str> = dock_focus_items(&rects)
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert_eq!(items, vec!["nothing", "default", "pointer.scroll-up"]);

    let mut harness = build_test_harness();
    let app = harness.state_mut();
    let before = app.model["gamepad"]["navi"]["bindings"]["BTN_SOUTH"].clone();
    app.buttons.open_dock_code("BTN_SOUTH", Situation::Desktop);
    app.buttons.dock_items = vec![("title".to_string(), sample)];
    app.activate_dock_item(0);
    assert_eq!(
        app.model["gamepad"]["navi"]["bindings"]["BTN_SOUTH"], before,
        "invalid dock action key must never overwrite bindings"
    );
}

#[test]
fn trigger_hotspots_carry_codes_across_templates_and_switch_triggers_respond() {
    for (template, left, right) in [
        (Template::Xbox, "LT", "RT"),
        (Template::Ds4, "L2", "R2"),
        (Template::Switch, "ZL", "ZR"),
    ] {
        let lt = template
            .hotspots()
            .iter()
            .find(|h| h.control == left)
            .unwrap_or_else(|| panic!("{template:?} missing {left}"));
        let rt = template
            .hotspots()
            .iter()
            .find(|h| h.control == right)
            .unwrap_or_else(|| panic!("{template:?} missing {right}"));
        assert_eq!(lt.code, Some("BTN_TL2"));
        assert_eq!(rt.code, Some("BTN_TR2"));

        let mut live = GamepadLiveView::default();
        live.axes.insert("ABS_Z".to_string(), 0.5);
        assert!(lt.is_pressed(&live));
        assert!(!rt.is_pressed(&live));
    }

    // Selected Xbox LT / Switch ZL resolves to BTN_TL2 for dock opening.
    let mut harness = build_test_harness();
    let app = harness.state_mut();
    app.template = Template::Xbox;
    app.selected = "LT";
    assert_eq!(app.selected_code(), Some("BTN_TL2"));
    app.template = Template::Switch;
    app.selected = "ZL";
    assert_eq!(app.selected_code(), Some("BTN_TL2"));
    app.selected = "ZR";
    assert_eq!(app.selected_code(), Some("BTN_TR2"));
}

#[test]
fn modset_trigger_axis_locks_drawing_callout_while_preserving_global_button_reservation() {
    let mut model = template_model().clone();
    // Add a single-trigger modset at index 2 with activator ["ABS_Z"].
    model["gamepad"]["navi"]["modset"]
        .as_array_mut()
        .unwrap()
        .push(json!({"activator": ["ABS_Z"], "bindings": {}}));
    assert!(
        set_modifier(&model, 2, "BTN_TL2"),
        "LT callout must be locked on its own trigger-axis modset"
    );
    assert!(
        !set_modifier(&model, 2, "BTN_TR2"),
        "RT callout must not be locked on an ABS_Z-only modset"
    );
    // Editing or swapping BTN_TL2 inside modset 2 must be blocked.
    apply_picker_choice(
        &mut model,
        &Situation::Set(2),
        "BTN_TL2",
        PickerChoice::Action("key.f1".to_string()),
    );
    assert!(
        current_action(&model, &Situation::Set(2), "BTN_TL2").is_none(),
        "modset 2 must not write a binding onto its own trigger activator"
    );
    assert!(!swap_bindings(
        &mut model,
        &Situation::Set(2),
        "BTN_TL2",
        "BTN_SOUTH"
    ));

    // UX_SPEC.md global button activator reservation must remain intact:
    // RB (BTN_TR, activator of modset 1) is still reserved on modset 0.
    assert!(
        set_modifier(&model, 0, "BTN_TR"),
        "global button activator reservation must survive"
    );
    // Runtime evdev distinction: ABS_Z on modset 2 does not reserve BTN_TL2 on modset 0.
    assert!(
        !set_modifier(&model, 0, "BTN_TL2"),
        "trigger axis ABS_Z on modset 2 must not globally lock BTN_TL2 on modset 0"
    );
}

#[test]
fn close_dock_clears_combo_draft_and_combo_diff_uses_evdev_identity() {
    let mut state = PageState::default();
    state.open_dock_combo("open");
    state.combo_draft = Some(ComboDraft {
        kind: ComboKind::Open,
        first: "BTN_SOUTH".to_string(),
        second: "BTN_EAST".to_string(),
    });
    state.close_dock();
    assert!(
        state.combo_draft.is_none(),
        "closing dock must clear combo_draft"
    );

    // Alias duplicate detection (0x130 / 304 == BTN_SOUTH).
    let other = BTreeSet::from(["BTN_MODE".to_string(), "BTN_START".to_string()]);
    assert!(combo_draft_error("0x130", "BTN_SOUTH", &other).is_some());
    assert!(combo_draft_error("304", "BTN_SOUTH", &other).is_some());

    // Alias collision with the other combo (0x13a == BTN_SELECT, BTN_START).
    let other_hex = BTreeSet::from(["0x13a".to_string(), "BTN_START".to_string()]);
    assert!(combo_draft_error("BTN_SELECT", "BTN_START", &other_hex).is_some());

    // seed_combo skips pairs matching alias representations in the other combo.
    let mut model = template_model().clone();
    set_json_path(
        &mut model,
        "gamepad.open_combo",
        json!(["0x13a", "BTN_START"]),
    );
    let seeded = seed_combo(ComboKind::Toggle, &model).expect("seed");
    assert_ne!(
        button_identity_set(&seeded),
        button_identity_set(["BTN_SELECT", "BTN_START"])
    );

    // default_changes must not report false diffs for evdev button aliases.
    let mut aliased = template_model().clone();
    let default_south = aliased["gamepad"]["navi"]["bindings"]["BTN_SOUTH"].clone();
    aliased["gamepad"]["navi"]["bindings"]
        .as_object_mut()
        .unwrap()
        .remove("BTN_SOUTH");
    aliased["gamepad"]["navi"]["bindings"]
        .as_object_mut()
        .unwrap()
        .insert("0x130".to_string(), default_south);
    set_json_path(
        &mut aliased,
        "gamepad.mode.toggle",
        json!(["0x13c", "BTN_START"]),
    );
    let changes = default_changes(Template::Xbox, &aliased);
    assert!(
        changes.is_empty(),
        "evdev aliases with identical actions must not appear as diffs: {changes:?}"
    );
}

#[test]
fn stick_menu_and_trash_overlay_support_verb_close_tab_reset_focus_and_edge_flip() {
    let mut harness = build_test_harness();
    let ctx = egui::Context::default();
    let app = harness.state_mut();
    app.section = crate::Section::Controller;
    app.controller_tab = ControllerTab::Bindings;
    app.nav_frame.browse = true;

    // 1. Verb::Close dismisses trash_overlay and stick_menu (keyboard or pad).
    let anchor = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(80.0, 24.0));
    app.buttons.open_trash("BTN_SOUTH", anchor);
    app.buttons.overlay_epoch = Some(app.ui_epoch);
    app.apply_verb(&ctx, Verb::Close, VerbSource::Pad);
    assert!(app.buttons.trash_overlay.is_none());

    app.buttons.stick_menu = Some(true);
    app.buttons.overlay_epoch = Some(app.ui_epoch);
    app.apply_verb(&ctx, Verb::Close, VerbSource::Pad);
    assert!(app.buttons.stick_menu.is_none());

    // 2. Switching controller tabs clears both overlays.
    app.buttons.stick_menu = Some(true);
    app.buttons.open_trash("BTN_SOUTH", anchor);
    app.select_controller_tab(ControllerTab::Analog);
    assert!(app.buttons.stick_menu.is_none());
    assert!(app.buttons.trash_overlay.is_none());

    // 3. stick_menu_overlay registers Pointer and Scroll chips in content_focus.
    app.select_controller_tab(ControllerTab::Bindings);
    app.buttons.callout_rects.push((
        sources::STICK_LEFT.to_string(),
        Rect::from_min_size(Pos2::new(20.0, 60.0), Vec2::new(120.0, 24.0)),
    ));
    app.buttons.stick_menu = Some(true);
    app.buttons.overlay_epoch = Some(app.ui_epoch);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        crate::focus::begin_marks(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            app.content_focus.clear();
            app.stick_menu_overlay(ui);
        });
        let _ = crate::focus::take_marks(ctx);
    });
    assert!(
        app.content_focus.len() >= 2,
        "stick_menu chips must be registered in content_focus"
    );

    // 4. callout_trash_overlay flips left of anchor when anchor sits near right screen edge.
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0));
    let right_anchor = Rect::from_min_size(Pos2::new(320.0, 80.0), Vec2::new(75.0, 24.0));
    app.buttons
        .callout_rects
        .push(("BTN_EAST".to_string(), right_anchor));
    app.buttons.open_trash("BTN_EAST", right_anchor);
    app.buttons.overlay_epoch = Some(app.ui_epoch);
    let input = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            app.callout_trash_overlay(ui);
        });
    });
    let trash_rect = app.buttons.trash_rect.expect("trash rect");
    assert!(
        trash_rect.right() <= screen.right(),
        "trash overlay clipped past right edge: {trash_rect:?} vs {screen:?}"
    );
    assert!(
        trash_rect.right() <= right_anchor.left(),
        "trash overlay should flip to left of anchor near right edge: {trash_rect:?}"
    );
}
