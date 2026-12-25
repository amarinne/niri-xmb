//! Pointer stability, verb reveal, and validation geometry regressions.
use super::*;
use crate::bindings::{ButtonsPanel, Situation, page_rects};
use crate::focus::NodeKind;
use crate::layout_scale::CANONICAL_SIZES;

const BASELINE: [f32; 2] = CANONICAL_SIZES[0];
const MINIMUM: [f32; 2] = CANONICAL_SIZES[3];

fn offset(harness: &Harness<StudioApp>) -> f32 {
    egui::scroll_area::State::load(&harness.ctx, harness.state().content_scroll_id.unwrap())
        .unwrap()
        .offset
        .y
}

fn viewport(harness: &Harness<StudioApp>) -> egui::Rect {
    harness.ctx.data(|data| {
        data.get_temp(harness.state().content_scroll_id.unwrap().with("viewport"))
            .unwrap()
    })
}

fn pointer(harness: &mut Harness<StudioApp>, pos: egui::Pos2, click: bool) {
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(pos));
    harness.step();
    if click {
        for pressed in [true, false] {
            harness.input_mut().events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            harness.step();
        }
    }
    for _ in 0..4 {
        harness.step();
    }
}

fn place_in_view(harness: &mut Harness<StudioApp>, rect: egui::Rect) {
    let id = harness.state().content_scroll_id.unwrap();
    let mut state = egui::scroll_area::State::load(&harness.ctx, id).unwrap();
    state.offset.y = (offset(harness) + rect.bottom() - viewport(harness).bottom() + 36.0)
        .clamp(0.0, harness.state().content_scroll_max);
    state.store(&harness.ctx, id);
    harness.step();
    harness.step();
}

#[test]
fn buttons_toolbar_toggles_are_exclusive_and_keep_toolbar_and_drawing_still() {
    let mut harness = require_harness(BASELINE, journey_config("layout_panels"));
    open_controller_tab(&mut harness, ControllerTab::Bindings);
    harness.state_mut().buttons.situation = Situation::Set(0);
    harness.step();
    harness.step();
    let before = page_rects(&harness.ctx);
    let toolbar = before.toolbar.expect("toolbar rect");
    let drawing = before.drawing.expect("drawing rect");
    for key in ["modset:settings", "modset:press-together", "display"] {
        assert!(
            before.picks.iter().any(|(name, _)| name == key),
            "toolbar toggle {key} is drawn"
        );
    }
    assert_eq!(harness.state().buttons.panel, None, "no panel by default");

    let click = |harness: &mut Harness<StudioApp>, key: &str| {
        let rect = page_rects(&harness.ctx)
            .picks
            .into_iter()
            .find(|(name, _)| name == key)
            .unwrap_or_else(|| panic!("{key} is drawn"))
            .1;
        pointer(harness, rect.center(), true);
        let rects = page_rects(&harness.ctx);
        assert_eq!(rects.toolbar, Some(toolbar), "{key}: toolbar stays put");
        assert_eq!(rects.drawing, Some(drawing), "{key}: drawing stays put");
    };

    let settings_open = |harness: &Harness<StudioApp>| {
        harness
            .state()
            .focus
            .nodes()
            .iter()
            .any(|node| node.label == "Enable Modsets")
    };
    click(&mut harness, "modset:settings");
    assert_eq!(
        harness.state().buttons.panel,
        Some(ButtonsPanel::LayerSettings)
    );
    assert!(settings_open(&harness), "Modset settings content is open");

    click(&mut harness, "modset:press-together");
    assert_eq!(
        harness.state().buttons.panel,
        Some(ButtonsPanel::PressTogether)
    );
    assert!(
        !settings_open(&harness),
        "opening one panel closes the other"
    );
    assert!(
        page_rects(&harness.ctx)
            .picks
            .iter()
            .any(|(name, _)| name == "combo:threshold"),
        "Press together content is open"
    );

    click(&mut harness, "display");
    assert_eq!(harness.state().buttons.panel, Some(ButtonsPanel::Display));
    assert!(
        !page_rects(&harness.ctx)
            .picks
            .iter()
            .any(|(name, _)| name == "combo:threshold"),
        "Display replaces Press together"
    );
    assert!(
        page_rects(&harness.ctx)
            .picks
            .iter()
            .any(|(name, _)| name == "display:layout"),
        "Display content is open"
    );

    click(&mut harness, "display");
    assert_eq!(harness.state().buttons.panel, None, "toggle closes it");
}

#[test]
fn buttons_control_band_is_adjacent_and_panels_open_inside_the_full_width_dock() {
    let mut harness = require_harness(BASELINE, journey_config("layout_dock_panels"));
    open_controller_tab(&mut harness, ControllerTab::Bindings);
    harness.state_mut().buttons.situation = Situation::Set(0);
    harness.step();
    harness.step();

    let closed = page_rects(&harness.ctx);
    let toolbar = closed.toolbar.expect("toolbar rect");
    let drawing = closed.drawing.expect("drawing rect");
    let dock_before = closed.dock.expect("dock rect");
    assert!(
        toolbar.bottom() <= drawing.top() + 1.0,
        "control band sits directly above the full-width stage: {toolbar:?} vs {drawing:?}"
    );
    assert!(
        (dock_before.width() - drawing.width()).abs() <= 4.0 && dock_before.width() > 1400.0,
        "stage and dock span the full content width: {drawing:?} vs {dock_before:?}"
    );
    let pick = |rects: &crate::bindings::PageRects, key: &str| {
        rects
            .picks
            .iter()
            .find(|(name, _)| name == key)
            .unwrap_or_else(|| panic!("{key} is drawn"))
            .1
    };
    let layer_chip = pick(&closed, "layer:1");
    let settings_btn = pick(&closed, "modset:settings");
    assert!(
        (settings_btn.center().y - layer_chip.center().y).abs() <= 4.0,
        "layer chips and panel toggles share one row on baseline: {layer_chip:?} vs {settings_btn:?}"
    );
    assert!(
        settings_btn.left() - layer_chip.right() < 160.0,
        "Modset Settings stays adjacent to the modset chips: {layer_chip:?} vs {settings_btn:?}"
    );

    pointer(&mut harness, settings_btn.center(), true);
    let open = page_rects(&harness.ctx);
    let panel = open.panel.expect("Modset Settings panel opens");
    assert_eq!(
        panel, dock_before,
        "utility panels render inside the reserved dock instead of a separate region"
    );
    assert_eq!(open.toolbar, Some(toolbar), "toolbar stays put");
    assert_eq!(open.drawing, Some(drawing), "drawing stays put");
    assert_eq!(
        open.dock,
        Some(dock_before),
        "opening a panel never pushes or shifts the bottom dock"
    );
}

#[test]
fn verbs_reach_each_toolbar_toggle_and_the_open_panel() {
    let mut harness = require_harness(BASELINE, journey_config("layout_panel_verbs"));
    open_controller_tab(&mut harness, ControllerTab::Bindings);
    harness.state_mut().buttons.situation = Situation::Set(0);
    harness.step();

    buttons_activate(&mut harness, "modset:settings");
    assert_eq!(
        harness.state().buttons.panel,
        Some(ButtonsPanel::LayerSettings)
    );
    let enable = node_labelled(&harness, "Enable Modsets", |node| {
        matches!(node.kind, NodeKind::Field(_))
    });
    goto(&mut harness, enable);
    assert_eq!(
        harness.state().focus.current().map(|node| node.id),
        Some(enable)
    );

    buttons_activate(&mut harness, "modset:press-together");
    assert_eq!(
        harness.state().buttons.panel,
        Some(ButtonsPanel::PressTogether)
    );
    let threshold = node_labelled(&harness, "Trigger Threshold", |node| {
        matches!(node.kind, NodeKind::Field(_))
    });
    goto(&mut harness, threshold);
    assert_eq!(
        harness.state().focus.current().map(|node| node.id),
        Some(threshold)
    );

    buttons_activate(&mut harness, "display");
    assert_eq!(harness.state().buttons.panel, Some(ButtonsPanel::Display));
    let layout = node_labelled(&harness, "Button Glyphs", |node| {
        matches!(node.kind, NodeKind::Field(_))
    });
    goto(&mut harness, layout);
    assert_eq!(
        harness.state().focus.current().map(|node| node.id),
        Some(layout)
    );
}

#[test]
fn pointer_callout_dock_key_and_layer_do_not_scroll_the_page() {
    let mut harness = require_harness(MINIMUM, journey_config("layout_pointer"));
    open_controller_tab(&mut harness, ControllerTab::Bindings);
    let callout = page_rects(&harness.ctx)
        .callouts
        .into_iter()
        .find(|(code, _)| code == "BTN_START")
        .unwrap()
        .1;
    place_in_view(&mut harness, callout);
    let callout = page_rects(&harness.ctx)
        .callouts
        .into_iter()
        .find(|(code, _)| code == "BTN_START")
        .unwrap()
        .1;
    let before = offset(&harness);
    pointer(&mut harness, callout.center(), false);
    assert_eq!(offset(&harness), before, "hover keeps the viewport");
    pointer(&mut harness, callout.center(), true);
    assert!(
        harness.state().buttons.dock.is_some(),
        "click opens the dock"
    );
    assert_eq!(
        offset(&harness),
        before,
        "opening a dock below the fold stays put"
    );

    let key = page_rects(&harness.ctx)
        .picks
        .into_iter()
        .find(|(key, _)| key == "dock:key.a")
        .unwrap()
        .1;
    place_in_view(&mut harness, key);
    let key = page_rects(&harness.ctx)
        .picks
        .into_iter()
        .find(|(key, _)| key == "dock:key.a")
        .unwrap()
        .1;
    let before = offset(&harness);
    pointer(&mut harness, key.center(), true);
    assert_eq!(
        offset(&harness),
        before,
        "dock key click keeps the viewport"
    );

    let layer = page_rects(&harness.ctx)
        .picks
        .into_iter()
        .find(|(key, _)| key == "layer:1")
        .unwrap()
        .1;
    place_in_view(&mut harness, layer);
    let layer = page_rects(&harness.ctx)
        .picks
        .into_iter()
        .find(|(key, _)| key == "layer:1")
        .unwrap()
        .1;
    let before = offset(&harness);
    pointer(&mut harness, layer.center(), true);
    assert_eq!(offset(&harness), before, "layer click keeps the viewport");
}

#[test]
fn verb_to_offscreen_field_reveals_it_and_visible_moves_stay_put() {
    let mut harness = require_harness(MINIMUM, journey_config("layout_verb"));
    open_controller_tab(&mut harness, ControllerTab::Device);
    let target = harness
        .state()
        .focus
        .nodes()
        .iter()
        .filter(|node| matches!(node.kind, NodeKind::Field(_)))
        .filter(|node| {
            !harness.state().focus.chain(node.id).iter().any(|id| {
                harness
                    .state()
                    .focus
                    .node(*id)
                    .is_some_and(|n| matches!(n.kind, NodeKind::Chrome(_)))
            })
        })
        .max_by(|a, b| a.rect.bottom().total_cmp(&b.rect.bottom()))
        .unwrap()
        .id;
    assert!(!viewport(&harness).contains_rect(harness.state().focus.node(target).unwrap().rect));
    goto(&mut harness, target);
    harness.step();
    harness.step();
    assert!(offset(&harness) > 0.0);
    assert!(viewport(&harness).contains_rect(harness.state().focus.node(target).unwrap().rect));
    let before = offset(&harness);
    press_verb(&mut harness, Verb::Right);
    assert_eq!(
        offset(&harness),
        before,
        "a visible or blocked focus move stays put"
    );
}

#[test]
fn modset_daemon_warning_and_page_banners_preserve_every_control_rect() {
    let mut harness = require_harness(BASELINE, journey_config("layout_warning"));
    open_controller_tab(&mut harness, ControllerTab::Bindings);
    harness.state_mut().buttons.situation = Situation::Set(0);
    harness.step();
    // The toolbar toggle opens the Layer settings panel.
    if let Some((_, rect)) = page_rects(&harness.ctx)
        .picks
        .iter()
        .find(|(key, _)| key == "modset:settings")
    {
        let rect = *rect;
        pointer(&mut harness, rect.center(), true);
    }
    assert!(
        page_rects(&harness.ctx)
            .picks
            .iter()
            .any(|(name, _)| name == "modset:delete"),
        "layer settings are open"
    );
    // Editing a binding on an activator uses the daemon's exact validation message.
    crate::model::set_json_path(
        &mut harness.state_mut().model,
        "gamepad.navi.modset.0.bindings.BTN_TL",
        serde_json::json!("key.enter"),
    );
    harness.step();
    harness.step();
    assert!(
        harness
            .state()
            .field_errors
            .iter()
            .any(|error| error.message.contains("a mod button only holds its modset")),
        "{:?}",
        harness.state().field_errors
    );
    let warned = page_rects(&harness.ctx);
    let warned_native = harness.state().content_focus.clone();
    // Same model without the message: the warning alone must not move anything.
    let errors = std::mem::take(&mut harness.state_mut().field_errors);
    harness.step();
    harness.step();
    assert!(
        harness.state().field_errors.is_empty(),
        "the comparison frame carries no warning"
    );
    let controls = page_rects(&harness.ctx);
    assert_eq!(
        controls.picks, warned.picks,
        "every recorded control keeps its rect"
    );
    assert_eq!(controls.dock, warned.dock);
    assert_eq!(controls.callouts, warned.callouts);
    for (id, rect) in warned_native {
        let after = harness
            .state()
            .content_focus
            .iter()
            .find(|(next, _)| *next == id)
            .unwrap_or_else(|| panic!("native control {id:?} remains registered"))
            .1;
        assert_eq!(rect, after, "native control {id:?} stays put");
    }
    harness.state_mut().field_errors = errors;
    let before = harness.state().content_focus.clone();
    harness.state_mut().error = "Test save failure".into();
    harness.state().live.lock().unwrap().stream_alive = true;
    harness.state().live.lock().unwrap().status = serde_json::json!({"gamepad":{"enabled": false}});
    harness.step();
    harness.step();
    for (id, rect) in before {
        let after = harness
            .state()
            .content_focus
            .iter()
            .find(|(next, _)| *next == id)
            .unwrap()
            .1;
        assert_eq!(rect, after, "page banners keep control {id:?} in place");
    }
    assert!(
        harness.state_mut().inline_error().is_some(),
        "Save remains blocked"
    );
}

#[test]
fn dock_keyboard_uses_square_keys_and_fits_at_both_owner_widths() {
    for (size, name) in CANONICAL_SIZES
        .into_iter()
        .zip(["baseline", "wide", "narrow", "minimum"])
    {
        let width = size[0];
        let mut harness = require_harness(size, journey_config(&format!("layout_keys_{name}")));
        open_controller_tab(&mut harness, ControllerTab::Bindings);
        harness
            .state_mut()
            .buttons
            .open_dock_code("BTN_SOUTH", Situation::Desktop);
        harness.step();
        harness.step();
        let rects = page_rects(&harness.ctx);
        let dock = rects.dock.unwrap();
        let board = rects
            .picks
            .iter()
            .find(|(key, _)| key == "keyboard-board")
            .unwrap()
            .1;
        assert!(board.left() >= dock.left() && board.right() <= dock.right());
        let key = rects
            .picks
            .iter()
            .find(|(key, _)| key == "dock:key.a")
            .unwrap()
            .1;
        assert!((key.width() - key.height()).abs() < 0.1, "{width}: {key:?}");
    }
}

#[test]
fn pointer_on_partially_visible_text_field_does_not_reveal_its_cursor() {
    // A short window is the point of this test: the field must be cut off.
    let mut harness = require_harness([BASELINE[0], 520.0], journey_config("layout_pointer_text"));
    open_controller_tab(&mut harness, ControllerTab::Bindings);
    harness.state_mut().buttons.situation = Situation::Set(0);
    let settings = page_rects(&harness.ctx)
        .picks
        .into_iter()
        .find(|(key, _)| key == "modset:settings")
        .unwrap()
        .1;
    place_in_view(&mut harness, settings);
    let settings = page_rects(&harness.ctx)
        .picks
        .into_iter()
        .find(|(key, _)| key == "modset:settings")
        .unwrap()
        .1;
    pointer(&mut harness, settings.center(), true);
    // The modset Name box sits near the page top: cut it at the viewport's
    // top edge.
    let id = analog::field(&harness, "Name");
    let rect = harness.state().focus.node(id).unwrap().rect;
    let scroll = harness.state().content_scroll_id.unwrap();
    let mut state = egui::scroll_area::State::load(&harness.ctx, scroll).unwrap();
    state.offset.y = (offset(&harness) + rect.center().y - viewport(&harness).top())
        .clamp(0.0, harness.state().content_scroll_max);
    state.store(&harness.ctx, scroll);
    harness.step();
    harness.step();
    let rect = harness.state().focus.node(id).unwrap().rect;
    let visible = rect.intersect(viewport(&harness));
    assert!(visible.height() > 0.0 && visible.height() < rect.height());
    let before = offset(&harness);
    pointer(&mut harness, visible.center(), true);
    assert_eq!(
        offset(&harness),
        before,
        "native cursor scrolling cannot move a pointer click"
    );
}

#[test]
fn pointer_actions_keep_buttons_theme_and_flydigi_viewports_at_both_widths() {
    for (size, name) in CANONICAL_SIZES
        .into_iter()
        .zip(["baseline", "wide", "narrow", "minimum"])
    {
        let width = size[0];
        let mut harness = require_harness(size, journey_config(&format!("layout_pages_{name}")));
        open_controller_tab(&mut harness, ControllerTab::Bindings);
        let callout = page_rects(&harness.ctx)
            .callouts
            .into_iter()
            .find(|(code, _)| code == "BTN_START")
            .unwrap()
            .1;
        let before = offset(&harness);
        pointer(&mut harness, callout.center(), true);
        assert!(
            harness.state().buttons.dock.is_some(),
            "{width}: the drawing click opens the dock"
        );
        assert_eq!(offset(&harness), before, "{width}: drawing click");

        harness.state_mut().section = Section::Popup;
        harness.state_mut().popup_tab = PopupTab::Theme;
        harness.step();
        harness.step();
        let id = analog::field(&harness, "Indicator");
        let index = harness
            .state()
            .content_focus
            .iter()
            .position(|(field, _)| *field == id)
            .unwrap();
        let id = harness.state().content_focus[index + 2].0;
        let rect = harness.state().focus.node(id).unwrap().rect;
        place_in_view(&mut harness, rect);
        let rect = harness.state().focus.node(id).unwrap().rect;
        let before = offset(&harness);
        pointer(&mut harness, rect.center(), true);
        assert_eq!(
            journey_value(&harness, "style.urgent_indicator"),
            serde_json::json!("glow"),
            "pointer activates the segmented choice"
        );
        assert_eq!(
            offset(&harness),
            before,
            "{width}: Popup Theme choice click"
        );
        egui::Popup::close_all(&harness.ctx);

        harness.state_mut().section = Section::FlyDigi;
        harness.state_mut().flydigi = crate::flydigi::Page::fixture(FixtureOptions {
            state: FixtureState::Dirty,
            slot: 0,
            focus: Some("all".into()),
        });
        harness.step();
        harness.step();
        let save = harness.state().content_focus[2].1;
        place_in_view(&mut harness, save);
        let save = harness.state().content_focus[2].1;
        let before = offset(&harness);
        let fields_before = harness.state().content_focus.len();
        pointer(&mut harness, save.center(), true);
        assert_eq!(
            harness.state().content_focus.len(),
            fields_before + 2,
            "click adds the Confirm write and Cancel controls"
        );
        assert_eq!(
            offset(&harness),
            before,
            "{width}: FlyDigi action and confirmation"
        );
    }
}

#[test]
fn flydigi_status_card_keeps_cards_below_stationary_across_disconnect() {
    for size in [BASELINE, [1440.0, 920.0]] {
        for hot_save in [false, true] {
            let mut harness = require_harness(
                size,
                journey_config(&format!(
                    "layout_flydigi_{}_{}",
                    size[0] as u32,
                    if hot_save { "hot" } else { "manual" }
                )),
            );
            harness.state_mut().section = Section::FlyDigi;
            harness.state_mut().hot_save = hot_save;

            let load_state = |harness: &mut Harness<StudioApp>, state: FixtureState| {
                harness.state_mut().flydigi = crate::flydigi::Page::fixture(FixtureOptions {
                    state,
                    slot: 0,
                    focus: Some("none".into()),
                });
                harness.step();
                harness.step();
            };

            load_state(&mut harness, FixtureState::Idle);
            // Idle has 3 status buttons (Refresh, Read Slot, Save Slot),
            // followed by Slot 1 at stop 3.
            let idle_slot_bar = harness.state().content_focus[3].1;
            let idle_profile_card = harness
                .state()
                .focus
                .nodes()
                .iter()
                .find(|node| node.label == "Slot Profile")
                .expect("Slot Profile card is drawn")
                .rect;

            load_state(&mut harness, FixtureState::Dirty);
            // Dirty adds Discard Edits at stop 3, so Slot 1 sits at stop 4.
            let dirty_slot_bar = harness.state().content_focus[4].1;
            let dirty_profile_card = harness
                .state()
                .focus
                .nodes()
                .iter()
                .find(|node| node.label == "Slot Profile")
                .expect("Slot Profile card is drawn")
                .rect;
            assert_eq!(dirty_slot_bar.top(), idle_slot_bar.top());
            assert_eq!(dirty_profile_card.top(), idle_profile_card.top());

            for disconnected in [
                FixtureState::Lost,
                FixtureState::SaveLost,
                FixtureState::ReadCut,
                FixtureState::SaveCut,
            ] {
                load_state(&mut harness, disconnected);
                let slot_bar_after = harness.state().content_focus[4].1;
                let profile_card_after = harness
                    .state()
                    .focus
                    .nodes()
                    .iter()
                    .find(|node| node.label == "Slot Profile")
                    .expect("Slot Profile card stays drawn")
                    .rect;
                assert_eq!(
                    slot_bar_after.top(),
                    idle_slot_bar.top(),
                    "size={size:?} hot_save={hot_save} {disconnected:?}: slot bar must stay put when connection is lost"
                );
                assert_eq!(
                    profile_card_after.top(),
                    idle_profile_card.top(),
                    "size={size:?} hot_save={hot_save} {disconnected:?}: cards below status card must stay put when connection is lost"
                );
            }

            // Disconnected without a loaded slot has 3 status buttons -> Slot 1 at stop 3.
            load_state(&mut harness, FixtureState::Disconnected);
            let disconnected_slot_bar = harness.state().content_focus[3].1;
            assert_eq!(
                disconnected_slot_bar.top(),
                idle_slot_bar.top(),
                "size={size:?} hot_save={hot_save}: slot bar must stay put between Idle and Disconnected"
            );
        }
    }
}
