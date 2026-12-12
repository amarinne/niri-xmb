use super::diff::{ChangeKind, default_changes, reset_bindings_model, revert_change};
use super::*;
use crate::controller::ControllerTab;
use crate::focus::{ItemGroup, NodeKind};
use crate::journey::{goto, key};
use crate::{Section, StudioApp};
use egui_kittest::Harness;
use niri_xmb::config::Config;

const EXAMPLE_CONFIG: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../config/niri-xmb.toml.example"
);

/// Headless studio over a config file. `None` when the daemon binary is not
/// built, so the caller skips instead of failing.
fn studio_harness(
    size: [f32; 2],
    config: impl AsRef<std::path::Path>,
) -> Option<Harness<'static, StudioApp>> {
    let niri = crate::journey::daemon_binary();
    if !niri.is_file() {
        eprintln!("skipping headless studio test: build target/debug/niri-xmb first");
        return None;
    }
    let mut harness = Harness::builder()
        .with_size(size)
        .build_eframe(|cc| StudioApp::new(cc, config.as_ref().to_path_buf(), niri));
    harness.step();
    Some(harness)
}

fn open_bindings(harness: &mut Harness<StudioApp>) {
    let app = harness.state_mut();
    app.model["gamepad"]["enabled"] = serde_json::json!(true);
    app.loaded["gamepad"]["enabled"] = serde_json::json!(true);
    app.history_cursor["gamepad"]["enabled"] = serde_json::json!(true);
    app.synced_model["gamepad"]["enabled"] = serde_json::json!(true);
    app.section = Section::Controller;
    app.controller_tab = ControllerTab::Bindings;
    app.selected = "";
    app.buttons.close_dock();
    harness.step();
}

fn default_model() -> Value {
    template_model().clone()
}

/// Every action the Desktop picker may offer, assembled from the four real
/// tables so a group can never omit a whole array unnoticed.
fn desktop_picker_actions() -> Vec<&'static str> {
    MOUSE_ACTIONS
        .iter()
        .copied()
        .chain(["xmb.toggle"])
        .chain(DESKTOP_ACTIONS.iter().copied())
        .chain(KEY_ACTIONS.iter().copied())
        .collect()
}

#[test]
fn keyboard_layout_carries_every_key_action_once() {
    let rows = keyboard_rows();
    let mut actions: Vec<&str> = rows.iter().flatten().filter_map(|key| key.action).collect();
    actions.sort_unstable();
    let mut expected: Vec<&str> = KEY_ACTIONS.to_vec();
    expected.sort_unstable();
    assert_eq!(actions, expected);
    // The dock miniature is laid out from the shared ANSI board, so every
    // key action must also exist there. A missing one falls back to an
    // appended cap row and fails here instead of silently leaving the grid.
    let mut layout_actions = layout_key_actions();
    layout_actions.sort_unstable();
    assert_eq!(
        layout_actions, expected,
        "KEY_ACTIONS entries missing from ANSI_ROWS are appended as an extra cap row"
    );
}

#[test]
fn standard_button_codes_are_unique_and_valid() {
    let mut codes = BUTTONS.iter().map(|(code, _)| *code).collect::<Vec<_>>();
    let count = codes.len();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), count, "button codes must be unique");

    let mut source = String::from("[gamepad.navi.bindings]\n");
    for (code, _) in BUTTONS {
        source.push_str(&format!("{code} = \"pointer.left\"\n"));
    }
    let config: Config = toml::from_str(&source).unwrap();
    config.validate().unwrap();
    use std::str::FromStr;
    for (code, _) in BUTTONS {
        assert!(
            evdev::KeyCode::from_str(code).is_ok(),
            "{code} must be a known evdev button"
        );
    }
}

#[test]
fn face_labels_follow_the_selected_layout() {
    assert_eq!(button_face_label(Template::Xbox, "BTN_SOUTH"), "A");
    assert_eq!(button_face_label(Template::Xbox, "BTN_EAST"), "B");
    assert_eq!(button_face_label(Template::Xbox, "BTN_WEST"), "X");
    assert_eq!(button_face_label(Template::Xbox, "BTN_NORTH"), "Y");
    assert_eq!(button_face_label(Template::Xbox, "BTN_TL"), "LB");
    assert_eq!(button_face_label(Template::Xbox, "BTN_SELECT"), "Select");
    // DS4 labels use the PlayStation names (UX-R-053).
    assert_eq!(button_face_label(Template::Ds4, "BTN_SOUTH"), "Cross");
    assert_eq!(button_face_label(Template::Ds4, "BTN_EAST"), "Circle");
    assert_eq!(button_face_label(Template::Ds4, "BTN_WEST"), "Square");
    assert_eq!(button_face_label(Template::Ds4, "BTN_NORTH"), "Triangle");
    assert_eq!(button_full_name(Template::Ds4, "BTN_SOUTH"), "Cross");
    assert_eq!(button_full_name(Template::Ds4, "BTN_EAST"), "Circle");
    assert_eq!(button_full_name(Template::Ds4, "BTN_WEST"), "Square");
    assert_eq!(button_full_name(Template::Ds4, "BTN_NORTH"), "Triangle");
    assert_eq!(button_face_label(Template::Ds4, "BTN_TL"), "L1");
    assert_eq!(button_face_label(Template::Ds4, "BTN_START"), "Options");
    assert_eq!(button_face_label(Template::Switch, "BTN_SOUTH"), "B");
    assert_eq!(button_face_label(Template::Switch, "BTN_EAST"), "A");
    assert_eq!(button_face_label(Template::Switch, "BTN_WEST"), "Y");
    assert_eq!(button_face_label(Template::Switch, "BTN_NORTH"), "X");
    assert_eq!(button_face_label(Template::Switch, "BTN_TL"), "L");
    assert_eq!(button_face_label(Template::Switch, "BTN_TR2"), "ZR");
    assert_eq!(button_face_label(Template::Xbox, "0x130"), "?");

    for template in [Template::Xbox, Template::Ds4, Template::Switch] {
        for (code, _) in BUTTONS {
            assert_ne!(
                button_face_label(template, code),
                "?",
                "{code} has no face label"
            );
        }
    }
    assert_eq!(
        combo_label(Template::Switch, &json!(["BTN_SELECT", "BTN_START"])),
        "Minus + Plus"
    );
    assert_eq!(
        combo_label(Template::Xbox, &json!(["BTN_SELECT", "BTN_START"])),
        "Select + Start"
    );
}

#[test]
fn action_labels_state_what_the_action_does() {
    assert_eq!(action_label("tab"), "Next Output");
    assert_eq!(action_label("back"), "Previous Output");
    assert_eq!(action_label("close"), "Close Popup");
    assert_eq!(action_label("open"), "Open Popup");
    assert_eq!(action_label("confirm"), "Confirm");
    assert_eq!(action_label("pointer.left"), "Left Click");
    assert_eq!(action_label("pointer.scroll-down"), "Scroll Down");
    assert_eq!(action_label("niri.focus-workspace-next"), "Next Workspace");
    assert_eq!(
        action_label("niri.move-window-monitor-prev"),
        "Move Window to Previous Monitor"
    );
    assert_eq!(action_label("key.esc"), "Esc");
    assert_eq!(action_label("key.f10"), "F10");
    assert_eq!(action_label("key.a"), "A");
    assert_eq!(action_label("custom.action"), "custom.action");
}

#[test]
fn assigning_a_pedal_moves_the_role_and_swaps_with_the_other_pedal() {
    let mut model = default_model();
    // Defaults: LT decel, RT accel.
    assert_eq!(pedal_role(&model, "BTN_TL2"), Some("Decel"));
    assert_eq!(pedal_role(&model, "BTN_TR2"), Some("Accel"));
    assert_eq!(pedal_role(&model, "BTN_SOUTH"), None);

    // A face button takes Decel; LT loses it, RT keeps Accel.
    assign_pedal(&mut model, "BTN_SOUTH", "decel_axis");
    assert_eq!(pedal_role(&model, "BTN_SOUTH"), Some("Decel"));
    assert_eq!(pedal_role(&model, "BTN_TL2"), None);
    assert_eq!(pedal_role(&model, "BTN_TR2"), Some("Accel"));
    assert_eq!(
        callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_SOUTH").main,
        "Left Click",
        "a bound button keeps its action label"
    );

    // Giving Accel to the Decel control swaps: the pair never collides.
    assign_pedal(&mut model, "BTN_SOUTH", "accel_axis");
    assert_eq!(pedal_role(&model, "BTN_SOUTH"), Some("Accel"));
    assert_eq!(pedal_role(&model, "BTN_TR2"), Some("Decel"));
    assert_eq!(pedal_control(&model, "decel_axis"), "BTN_TR2");
}

#[test]
fn stick_callouts_open_a_menu_and_sources_are_assigned_there() {
    let Some(mut harness) = studio_harness([1280.0, 900.0], EXAMPLE_CONFIG) else {
        return;
    };
    let app = harness.state_mut();
    app.controller_tab = ControllerTab::Bindings;
    app.handle_code_click(sources::STICK_LEFT);
    assert_eq!(app.buttons.stick_menu, Some(true));
    // Clicking the other stick moves the menu; clicking the same one closes it.
    app.handle_code_click(sources::STICK_RIGHT);
    assert_eq!(app.buttons.stick_menu, Some(false));
    app.handle_code_click(sources::STICK_RIGHT);
    assert_eq!(app.buttons.stick_menu, None);

    // Pointer follows the right stick; scroll keeps its stick.
    app.choose_source(
        crate::model::Consumer::Pointer,
        crate::controller::SourceChoice::Stick("right"),
    );
    harness.step();
    let model = &harness.state().model;
    assert_eq!(
        model["gamepad"]["navi"]["pointer"]["stick"],
        serde_json::json!("right")
    );
}

#[test]
fn callout_labels_describe_each_situation() {
    let model = default_model();
    let desktop = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_SOUTH");
    assert_eq!(desktop.face, "A");
    assert_eq!(desktop.main, "Left Click");
    assert!(!desktop.dimmed);

    // LB is an activator input in the default config: the callout keeps the tap
    // action visible, and the modifier tag names the page it opens.
    let lb = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_TL");
    assert_eq!(lb.main, "Back Mouse Button");
    assert_eq!(
        links::modifier_page_names(&model, Template::Xbox, "BTN_TL"),
        ["LB"]
    );

    // Trigger buttons share their axis with trigger modsets when configured.
    let mut with_trigger = model.clone();
    with_trigger["gamepad"]["navi"]["modset"]
        .as_array_mut()
        .unwrap()
        .push(json!({"activator": ["ABS_Z"], "bindings": {}}));
    let lt = callout_view(
        Template::Xbox,
        &with_trigger,
        &Situation::Desktop,
        "BTN_TL2",
    );
    assert_eq!(lt.main, "Decel");
    assert_eq!(
        links::modifier_page_names(&with_trigger, Template::Xbox, "BTN_TL2"),
        ["LT Pull"]
    );
    assert!(
        links::modifier_page_names(&model, Template::Xbox, "BTN_SOUTH").is_empty(),
        "a face button opens no page"
    );
    let guide = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_MODE");
    assert!(guide.detail.contains("Mode Toggle"), "{}", guide.detail);

    // In the modset view a bound button shows its action in accent and
    // an unchanged button says it still runs its Desktop action.
    let hold = Situation::Set(0);
    let up = callout_view(Template::Xbox, &model, &hold, "BTN_DPAD_UP");
    assert_eq!(up.main, "Previous Window");
    assert!(up.accent);
    assert!(!up.dimmed);
    let a = callout_view(Template::Xbox, &model, &hold, "BTN_SOUTH");
    assert_eq!(a.main, "Left Click");
    assert!(a.detail.is_empty());
    assert!(a.dimmed);
    let lb = callout_view(Template::Xbox, &model, &hold, "BTN_TL");
    assert_eq!(lb.badge.as_deref(), Some("Activator"));
    assert_eq!(lb.detail, "Hold");
}

#[test]
fn a_changed_binding_renders_its_action_without_a_marker() {
    let mut model = default_model();
    model["gamepad"]["navi"]["bindings"]["BTN_NORTH"] = json!("key.enter");
    let y = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_NORTH");
    assert_eq!(y.main, "Enter");
    let x = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_WEST");
    assert_eq!(x.main, "Middle Click");
}

#[test]
fn dpad_collapses_to_one_line_for_a_key_family() {
    let mut model = default_model();
    let desktop = dpad_view(Template::Xbox, &model, &Situation::Desktop);
    assert_eq!(desktop.summary, "Arrow Keys");
    let hold = dpad_view(Template::Xbox, &model, &Situation::Set(0));
    assert_eq!(hold.summary, "Workspace Left / Right · Window Up / Down");
    model["gamepad"]["navi"]["modset"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "activator": ["ABS_Z"],
            "bindings": {
                "BTN_DPAD_LEFT": "niri.focus-monitor-prev",
                "BTN_DPAD_RIGHT": "niri.focus-monitor-next",
                "BTN_DPAD_UP": "niri.move-window-monitor-prev",
                "BTN_DPAD_DOWN": "niri.move-window-monitor-next",
            }
        }));
    let monitor = dpad_view(Template::Xbox, &model, &Situation::Set(2));
    assert_eq!(
        monitor.summary,
        "Move Window Up / Down · Focus Monitor Left / Right"
    );
}

#[test]
fn defaults_diff_counts_cells_modsets_and_combos() {
    let default = default_model();
    let changes = default_changes(Template::Xbox, &default);
    assert!(changes.is_empty(), "{changes:#?}");

    let example = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../config/niri-xmb.toml.example"
    ))
    .unwrap();
    let config = Config::from_toml_str(&example, std::path::Path::new(".")).unwrap();
    let example_model = serde_json::to_value(config).unwrap();
    let changes = default_changes(Template::Xbox, &example_model);
    assert!(
        changes.is_empty(),
        "example config matches built-in defaults: {changes:#?}"
    );

    let mut model = default_model();
    model["gamepad"]["navi"]["bindings"]["BTN_NORTH"] = json!("key.enter");
    model["gamepad"]["open_combo"] = json!(["BTN_SELECT", "BTN_START"]);
    let changes = default_changes(Template::Xbox, &model);
    assert_eq!(changes.len(), 2, "{changes:#?}");
    assert!(changes.iter().any(|change| change.label == "Y · Desktop"));
    assert!(changes.iter().any(|change| change.label == "Open Popup"));
}

#[test]
fn reverting_one_change_restores_only_that_cell() {
    let mut model = default_model();
    model["gamepad"]["navi"]["bindings"]["BTN_NORTH"] = json!("key.enter");
    model["gamepad"]["popup"]["confirm"]["keys"] = json!(["space"]);
    let changes = default_changes(Template::Xbox, &model);
    let y = changes
        .iter()
        .find(|change| change.label == "Y · Desktop")
        .unwrap();
    revert_change(&mut model, y);
    assert_eq!(
        model["gamepad"]["navi"]["bindings"]["BTN_NORTH"],
        json!("xmb.toggle")
    );
    assert_eq!(
        model["gamepad"]["popup"]["confirm"]["keys"],
        json!(["space"])
    );
}

#[test]
fn two_click_edit_writes_and_clears_the_model() {
    let mut model = default_model();
    let desktop = Situation::Desktop;
    apply_picker_choice(
        &mut model,
        &desktop,
        "BTN_SOUTH",
        PickerChoice::Action("pointer.right".to_string()),
    );
    assert_eq!(
        model["gamepad"]["navi"]["bindings"]["BTN_SOUTH"],
        json!("pointer.right")
    );
    apply_picker_choice(&mut model, &desktop, "BTN_SOUTH", PickerChoice::Nothing);
    assert!(
        model["gamepad"]["navi"]["bindings"]
            .get("BTN_SOUTH")
            .is_none()
    );
    apply_picker_choice(&mut model, &desktop, "BTN_SOUTH", PickerChoice::Default);
    assert_eq!(
        model["gamepad"]["navi"]["bindings"]["BTN_SOUTH"],
        json!("pointer.left")
    );
}

#[test]
fn picker_lists_only_actions_valid_in_that_situation() {
    let desktop = picker_groups(&Situation::Desktop);
    let flat = desktop
        .iter()
        .flat_map(|(_, items)| items.iter().copied())
        .collect::<Vec<_>>();
    let mut expected = desktop_picker_actions();
    let mut sorted = flat.clone();
    expected.sort_unstable();
    sorted.sort_unstable();
    assert_eq!(sorted, expected);
    for action in &flat {
        let mut config = Config::default();
        config
            .gamepad
            .navi
            .bindings
            .insert("BTN_SOUTH".to_string(), (*action).to_string());
        assert!(
            config.validate_all().is_empty(),
            "{action} is not a valid Desktop action: {:?}",
            config.validate_all()
        );
    }
    assert!(flat.contains(&"xmb.toggle"));
}

#[test]
fn add_seeds_are_valid_and_never_placeholders() {
    let model = default_model();
    let mut seeded = model.clone();
    while let Some(seed) = xhb::new_modset_seed(&seeded, Template::Xbox) {
        seeded["gamepad"]["navi"]["modset"]
            .as_array_mut()
            .unwrap()
            .push(seed);
        let config =
            Config::from_json_value(&seeded, std::path::Path::new(".")).expect("valid modset seed");
        assert!(config.validate_all().is_empty());
    }
    assert_eq!(modset_count(&seeded), niri_xmb::config::MODSET_MAX_COUNT);

    // Both combo seeds are valid and differ from the other combo.
    for kind in [ComboKind::Open, ComboKind::Toggle] {
        let seed = seed_combo(kind, &model).unwrap();
        assert_eq!(seed.len(), 2);
        let mut seeded = model.clone();
        set_json_path(&mut seeded, kind.path(), json!(seed));
        let config = Config::from_json_value(&seeded, std::path::Path::new("."))
            .expect("combo seed is valid");
        assert!(config.validate_all().is_empty());
    }

    // A toggle equal to the open combo forces the next seed.
    let mut model = default_model();
    model["gamepad"]["open_combo"] = json!(["BTN_SELECT", "BTN_START"]);
    model["gamepad"]["mode"]["toggle"] = json!(["BTN_SELECT", "BTN_START"]);
    let seed = seed_combo(ComboKind::Open, &model).unwrap();
    let set = BTreeSet::from_iter(seed.iter().cloned());
    assert_ne!(set, codes(&model["gamepad"]["mode"]["toggle"]));
}

#[test]
fn dropdown_hover_code_round_trips_through_egui_data() {
    // The drawing reads the previous frame, so rotation publishes the code
    // one frame later and clears it when no callout is hovered.
    let ctx = egui::Context::default();
    assert_eq!(crate::bindings::hovered_code(&ctx), None);
    set_hover_code(&ctx, "BTN_SOUTH");
    begin_hover_frame(&ctx);
    assert_eq!(hovered_code(&ctx).as_deref(), Some("BTN_SOUTH"));
    begin_hover_frame(&ctx);
    assert_eq!(hovered_code(&ctx), None);
    clear_hover_code(&ctx);
    assert_eq!(hovered_code(&ctx), None);
}

#[test]
fn drop_retargets_the_dock_and_keeps_search() {
    let mut state = PageState::default();
    state.open_dock_code("BTN_SOUTH", Situation::Desktop);
    state.search = "prev".into();
    state.retarget_dock("BTN_EAST", &Situation::Desktop);
    assert!(matches!(
        state.dock_target(),
        Some(DockTarget::Button { code, situation })
            if code == "BTN_EAST" && *situation == Situation::Desktop
    ));
    assert_eq!(
        state.search, "prev",
        "a drop keeps the filtered action list"
    );

    state.open_dock_code("BTN_SOUTH", Situation::Set(0));
    state.retarget_dock("BTN_DPAD_UP", &Situation::Set(1));
    assert!(matches!(
        state.dock_target(),
        Some(DockTarget::Button { code, situation })
            if code == "BTN_DPAD_UP" && *situation == Situation::Set(1)
    ));
}

#[test]
fn removal_choices_name_the_actual_fallback() {
    assert_eq!(removal_label(&Situation::Desktop), "Nothing");
    assert_eq!(removal_label(&Situation::Set(0)), "Use Base");
    assert_eq!(removal_label(&Situation::Set(0)), "Use Base");
    assert_eq!(
        default_removal_label(&Situation::Desktop),
        "Default: Nothing"
    );
    assert_eq!(default_removal_label(&Situation::Set(0)), "Default: Base");
    assert_eq!(default_removal_label(&Situation::Set(0)), "Default: Base");
}

#[test]
fn modset_fallbacks_resolve_to_the_real_action() {
    let model = default_model();
    let set = Situation::Set(0);
    assert_eq!(
        fallback_text(&model, Template::Xbox, &set, "BTN_DPAD_UP"),
        Some(("Up".to_string(), "Base".to_string()))
    );
    assert_eq!(
        fallback_text(&model, Template::Xbox, &set, "BTN_NORTH"),
        Some(("Toggle Popup".to_string(), "Base".to_string()))
    );
    assert_eq!(
        fallback_text(&model, Template::Xbox, &Situation::Set(0), "BTN_SOUTH"),
        Some(("Left Click".to_string(), "Base".to_string()))
    );
}

#[test]
fn default_modset_chips_show_the_activator_label_once() {
    let mut model = default_model();
    assert_eq!(xhb::layer_label(Template::Xbox, &model, 0), "LB");
    assert_eq!(xhb::layer_label(Template::Xbox, &model, 1), "RB");
    model["gamepad"]["navi"]["modset"]
        .as_array_mut()
        .unwrap()
        .push(json!({"activator": ["ABS_Z"], "bindings": {}}));
    assert_eq!(xhb::layer_label(Template::Xbox, &model, 2), "LT Pull");
    let mut named = model.clone();
    named["gamepad"]["navi"]["modset"][0]["name"] = json!("Navigation");
    assert_eq!(
        xhb::layer_label(Template::Xbox, &named, 0),
        "LB · Navigation"
    );
}

#[test]
fn new_modset_seed_stores_no_name_and_follows_the_layout() {
    let model = default_model();
    let mut seed = xhb::new_modset_seed(&model, Template::Xbox).expect("free input");
    assert!(seed.get("name").is_none(), "{seed}");
    let input = seed["activator"][0]
        .as_str()
        .expect("one input")
        .to_string();
    let mut model = model;
    model["gamepad"]["navi"]["modset"]
        .as_array_mut()
        .expect("modsets")
        .push(seed.take());
    let index = modset_count(&model) - 1;
    // The name is the assigned button as the current layout draws it.
    for template in [Template::Xbox, Template::Ds4, Template::Switch] {
        let label = xhb::input_label(template, &input);
        assert_eq!(xhb::set_label(template, &model, index), label);
        assert_eq!(xhb::layer_label(template, &model, index), label);
    }
    // A name saved by an older build that equals the derived label under any
    // layout is old seeded data and follows the layout too.
    model["gamepad"]["navi"]["modset"][index]["name"] =
        json!(xhb::input_label(Template::Xbox, &input));
    assert_eq!(
        xhb::set_label(Template::Ds4, &model, index),
        xhb::input_label(Template::Ds4, &input)
    );
    // An explicit name equal to the next free button label steers the seed
    // to another input so the new entry stays valid.
    let mut named = model.clone();
    named["gamepad"]["navi"]["modset"][0]["name"] =
        json!(xhb::input_label(Template::Xbox, "BTN_NORTH"));
    let seed = xhb::new_modset_seed(&named, Template::Xbox).expect("free input");
    assert_ne!(seed["activator"][0], json!("BTN_NORTH"));
}

#[test]
fn inspector_lists_modset_overrides() {
    let mut model = default_model();
    model["gamepad"]["navi"]["modset"][1]["bindings"]["BTN_SOUTH"] = json!("key.q");
    model["gamepad"]["navi"]["modset"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "activator": ["ABS_Z"],
            "bindings": {"BTN_SOUTH": "niri.focus-monitor-next"}
        }));
    let parts = inspector_parts(&model, Template::Xbox, "BTN_SOUTH");
    assert!(
        parts.iter().any(|part| part == "Base: Left Click"),
        "{parts:?}"
    );
    assert!(
        parts.iter().any(|part| part == "Popup verbs: Confirm"),
        "{parts:?}"
    );
    assert!(parts.iter().any(|part| part == "RB: Q"), "{parts:?}");
    assert!(
        parts.iter().any(|part| part == "LT Pull: Next Monitor"),
        "{parts:?}"
    );
}

#[test]
fn compact_cross_labels_use_inherited_actions_once() {
    let mut model = default_model();
    model["gamepad"]["navi"]["bindings"]["BTN_DPAD_UP"] = json!("niri.focus-workspace-prev");
    model["gamepad"]["navi"]["bindings"]["BTN_DPAD_DOWN"] =
        json!("niri.move-window-workspace-next");
    // Unbound modset cells inherit Base.
    model["gamepad"]["navi"]["modset"][1]["bindings"] = json!({});
    let situation = Situation::Set(1);
    let view = dpad_view(Template::Xbox, &model, &situation);
    assert_eq!(view.cells[0].action, "Prev Workspace");
    assert_eq!(view.cells[3].action, "Window to Next WS");
    assert_eq!(
        callout_view(Template::Xbox, &model, &situation, "BTN_DPAD_UP")
            .raw
            .as_deref(),
        Some("niri.focus-workspace-prev")
    );
}

#[test]
fn stick_callouts_follow_pointer_and_scroll_settings() {
    let mut model = default_model();
    let desktop = Situation::Desktop;
    assert_eq!(
        stick_roles(&model, &desktop, true).main,
        "Pointer",
        "default left stick"
    );
    assert_eq!(
        stick_roles(&model, &desktop, false).main,
        "Scroll",
        "default right stick"
    );

    model["gamepad"]["navi"]["pointer"]["stick"] = json!("right");
    model["gamepad"]["navi"]["pointer"]["scroll_stick"] = json!("left");
    assert_eq!(stick_roles(&model, &desktop, true).main, "Scroll");
    assert_eq!(stick_roles(&model, &desktop, false).main, "Pointer");

    model["gamepad"]["navi"]["pointer"]["enabled"] = json!(false);
    assert_eq!(stick_roles(&model, &desktop, true).main, "Scroll");
    assert_eq!(stick_roles(&model, &desktop, false).main, "—");
    model["gamepad"]["navi"]["pointer"]["enabled"] = json!(true);

    model["gamepad"]["navi"]["pointer"]["stick"] = json!("left");
    model["gamepad"]["navi"]["pointer"]["scroll_stick"] = json!("right");
    model["gamepad"]["navi"]["pointer"]["scroll_source"] = json!("dpad");
    assert_eq!(stick_roles(&model, &desktop, false).main, "—");

    model["gamepad"]["navi"]["pointer"]["scroll_stick"] = json!("right");
    model["gamepad"]["navi"]["pointer"]["source"] = json!("auto");
    model["gamepad"]["navi"]["pointer"]["scroll_source"] = json!("auto");
    model["gamepad"]["navi"]["pointer"]["stick"] = json!("left");
    model["gamepad"]["navi"]["pointer"]["scroll_stick"] = json!("left");
    assert_eq!(stick_roles(&model, &desktop, true).main, "Pointer + Scroll");
}

#[test]
fn hover_ring_clears_when_pointer_leaves_a_callout() {
    use egui::Event;
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    let rects = page_rects(&harness.ctx);
    let callout = page_center(&rects, "BTN_TL");
    harness
        .input_mut()
        .events
        .push(Event::PointerMoved(callout));
    harness.step();
    harness.step();
    assert_eq!(
        hovered_code(&harness.ctx).as_deref(),
        Some("BTN_TL"),
        "the drawing sees the hover after one rotation"
    );
    harness
        .input_mut()
        .events
        .push(Event::PointerMoved(egui::pos2(2.0, 2.0)));
    harness.step();
    harness.step();
    assert_eq!(
        hovered_code(&harness.ctx),
        None,
        "leaving the callout clears the ring instead of keeping it"
    );
}

#[test]
fn narrow_dock_stacks_the_keyboard_under_the_mouse() {
    let Some(mut harness) = studio_harness([700.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    // 700 logical px is under the fit floor: a 1.5 manual multiplier keeps
    // the 583-point dock width this narrow-layout case needs.
    harness.state_mut().user_zoom = 1.5;
    harness.step();
    open_bindings(&mut harness);
    harness
        .state_mut()
        .buttons
        .open_dock_code("BTN_SOUTH", Situation::Desktop);
    harness.step();
    let rects = page_rects(&harness.ctx);
    let mouse = rects
        .picks
        .iter()
        .find(|(name, _)| name == "dock:pointer.left")
        .map(|(_, rect)| *rect)
        .expect("mouse M1 rect");
    let key = rects
        .picks
        .iter()
        .find(|(name, _)| name == "dock:key.q")
        .map(|(_, rect)| *rect)
        .expect("key Q rect");
    assert!(
        mouse.bottom() < key.top(),
        "the keyboard sits below the mouse: {mouse:?} {key:?}"
    );
}

#[test]
fn every_layout_has_the_same_dpad_and_face_cross() {
    let model = default_model();
    for template in [Template::Xbox, Template::Ds4, Template::Switch] {
        let dpad = dpad_view(template, &model, &Situation::Desktop);
        let face = face_view(template, &model, &Situation::Desktop);
        assert_eq!(dpad.cells.len(), 4);
        assert_eq!(face.cells.len(), 4);
        assert_eq!(
            dpad.cells.iter().map(|cell| cell.code).collect::<Vec<_>>(),
            DPAD.to_vec(),
            "{} D-pad order",
            template.label()
        );
        assert_eq!(
            face.cells.iter().map(|cell| cell.code).collect::<Vec<_>>(),
            FACE.to_vec(),
            "{} face order",
            template.label()
        );
        for cell in dpad.cells.iter().chain(face.cells.iter()) {
            assert!(!cell.action.is_empty(), "{} action", template.label());
        }
    }

    // DualShock paints shapes in the same four positions; the others print
    // the layout letter.
    assert_eq!(face_mark(Template::Ds4, "BTN_NORTH"), CellMark::Triangle);
    assert_eq!(face_mark(Template::Ds4, "BTN_EAST"), CellMark::Circle);
    assert_eq!(face_mark(Template::Ds4, "BTN_SOUTH"), CellMark::Cross);
    assert_eq!(face_mark(Template::Ds4, "BTN_WEST"), CellMark::Square);
    assert_eq!(
        face_mark(Template::Xbox, "BTN_NORTH"),
        CellMark::Letter("Y")
    );
    assert_eq!(face_mark(Template::Xbox, "BTN_WEST"), CellMark::Letter("X"));
    assert_eq!(face_mark(Template::Xbox, "BTN_EAST"), CellMark::Letter("B"));
    assert_eq!(
        face_mark(Template::Xbox, "BTN_SOUTH"),
        CellMark::Letter("A")
    );
    assert_eq!(
        face_mark(Template::Switch, "BTN_NORTH"),
        CellMark::Letter("X")
    );
    assert_eq!(
        face_mark(Template::Switch, "BTN_WEST"),
        CellMark::Letter("Y")
    );
    assert_eq!(
        face_mark(Template::Switch, "BTN_EAST"),
        CellMark::Letter("A")
    );
    assert_eq!(
        face_mark(Template::Switch, "BTN_SOUTH"),
        CellMark::Letter("B")
    );

    // A face group has no shared family, so it never collapses to a summary.
    assert!(
        face_view(Template::Xbox, &model, &Situation::Desktop)
            .summary
            .is_empty()
    );
}

#[test]
fn dock_columns_group_every_valid_action_by_situation() {
    let desktop = dock_columns(&Situation::Desktop);
    assert_eq!(
        desktop.iter().map(|(title, _)| *title).collect::<Vec<_>>(),
        ["Mouse", "Keys", "Desktop / Niri", "Popup"]
    );
    let flat = desktop
        .iter()
        .flat_map(|(_, items)| items.iter().map(|(action, _)| *action))
        .collect::<Vec<_>>();
    let mut expected = desktop_picker_actions();
    let mut sorted = flat.clone();
    expected.sort_unstable();
    sorted.sort_unstable();
    assert_eq!(sorted, expected);
    assert!(flat.contains(&"xmb.toggle"));
    for (_, items) in &desktop {
        for (action, label) in items {
            assert!(!label.is_empty(), "{action} has no label");
            assert_ne!(label, action, "{action} must have a plain-language label");
        }
    }

    assert_eq!(
        dock_columns(&Situation::Set(0))
            .iter()
            .map(|(title, _)| *title)
            .collect::<Vec<_>>(),
        ["Mouse", "Keys", "Desktop / Niri", "Popup"]
    );
}

#[test]
fn combo_draft_uses_the_daemon_message_for_an_equal_pair() {
    let other = BTreeSet::from(["BTN_SELECT".to_string(), "BTN_START".to_string()]);
    assert_eq!(
        combo_draft_error("BTN_SELECT", "BTN_START", &other).as_deref(),
        Some("Game / Desktop must differ from Open Popup")
    );
    assert!(combo_draft_error("BTN_SELECT", "BTN_MODE", &other).is_none());
    assert!(combo_draft_error("BTN_SELECT", "BTN_SELECT", &other).is_some());
    assert!(combo_draft_error("", "BTN_START", &other).is_some());
}

#[test]
fn dock_and_callouts_keep_their_rects_when_selection_changes() {
    let Some(mut harness) = studio_harness([1440.0, 920.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    let empty = page_rects(&harness.ctx);
    let dock = empty.dock.expect("the dock is always drawn");
    assert!(
        (DOCK_MIN_HEIGHT..=DOCK_HEIGHT).contains(&dock.height()),
        "dock reserved height {}",
        dock.height()
    );
    assert!(empty.callouts.len() > 8, "{:?}", empty.callouts);

    // Button dock.
    harness
        .state_mut()
        .buttons
        .open_dock_code("BTN_SOUTH", Situation::Desktop);
    harness.step();
    let open = page_rects(&harness.ctx);
    assert_eq!(empty.dock, open.dock);
    assert_eq!(empty.callouts, open.callouts);

    // Combo editor uses the same reserved box.
    harness.state_mut().buttons.open_dock_combo("toggle");
    harness.step();
    let combo = page_rects(&harness.ctx);
    assert_eq!(empty.dock, combo.dock);
    assert_eq!(empty.callouts, combo.callouts);

    // The selected modset keeps the same drawing and dock.
    harness.state_mut().buttons.situation = Situation::Set(1);
    harness
        .state_mut()
        .buttons
        .open_dock_code("BTN_DPAD_UP", Situation::Set(1));
    harness.step();
    let set = page_rects(&harness.ctx);
    assert!(set.dock.is_some());
    assert!(set.callouts.iter().any(|(name, _)| name == "BTN_DPAD_UP"));
}

#[test]
fn picking_a_dock_item_keeps_the_dock_open() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness
        .state_mut()
        .buttons
        .open_dock_code("BTN_SOUTH", Situation::Desktop);
    harness.step();
    let rects = page_rects(&harness.ctx);
    let target = |harness: &Harness<StudioApp>| {
        matches!(
            harness.state().buttons.dock_target(),
            Some(DockTarget::Button { code, .. }) if code == "BTN_SOUTH"
        )
    };
    let binding = |harness: &Harness<StudioApp>| {
        harness.state().model["gamepad"]["navi"]["bindings"]["BTN_SOUTH"]
            .as_str()
            .map(str::to_string)
    };

    // A plain click only explores: it highlights the action and binds nothing.
    let before = binding(&harness);
    click(&mut harness, page_center(&rects, "dock:pointer.right"));
    assert_eq!(binding(&harness), before, "a plain click must not bind");
    assert_eq!(
        harness.state().buttons.explored.as_deref(),
        Some("pointer.right")
    );
    click(&mut harness, page_center(&rects, "dock:pointer.right"));
    assert!(
        harness.state().buttons.explored.is_none(),
        "a second plain click clears the exploration"
    );
    // A right click sets the action on the button the dock edits.
    right_click(&mut harness, page_center(&rects, "dock:pointer.right"));
    assert_eq!(binding(&harness).as_deref(), Some("pointer.right"));
    assert!(target(&harness), "the dock must stay on the same button");
    // The inspector and the current chip read the new model next frame.
    let rects = page_rects(&harness.ctx);
    right_click(&mut harness, page_center(&rects, "dock:pointer.middle"));
    assert_eq!(binding(&harness).as_deref(), Some("pointer.middle"));
    assert!(target(&harness));
    click(&mut harness, page_center(&rects, "dock:nothing"));
    assert_eq!(binding(&harness), None);
    assert!(target(&harness));
    let rects = page_rects(&harness.ctx);
    click(&mut harness, page_center(&rects, "dock:default"));
    assert_eq!(binding(&harness).as_deref(), Some("pointer.left"));
    assert!(target(&harness));
    // Clicking the selected control again still closes the dock.
    click(&mut harness, page_center(&rects, "BTN_SOUTH"));
    assert!(harness.state().buttons.dock_target().is_none());
}

#[test]
fn dock_and_picker_chips_stay_compact() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness
        .state_mut()
        .buttons
        .open_dock_code("BTN_SOUTH", Situation::Desktop);
    harness.step();
    let rects = page_rects(&harness.ctx);
    let dock = rects.dock.expect("dock rect");
    assert!(
        dock.width() <= DOCK_MAX_WIDTH,
        "the dock must not span the page: {dock:?}"
    );
    for action in ["xmb.toggle", "niri.focus-workspace-prev"] {
        let rect = rects
            .picks
            .iter()
            .find(|(name, _)| name == &format!("dock:{action}"))
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("{action} has no picker rect"));
        assert!(rect.width() <= 170.0, "{action} chip stretched to {rect:?}");
        assert_eq!(rect.height(), 22.0, "{action} chip height");
    }
    let key_q = rects
        .picks
        .iter()
        .find(|(name, _)| name == "dock:key.q")
        .map(|(_, rect)| *rect)
        .expect("key Q rect");
    assert!(key_q.width() <= 40.0, "keyboard caps stay small: {key_q:?}");
    let mouse_left = rects
        .picks
        .iter()
        .find(|(name, _)| name == "dock:pointer.left")
        .map(|(_, rect)| *rect)
        .expect("mouse M1 rect");
    assert!(
        mouse_left.width() <= 40.0 && mouse_left.height() >= 28.0,
        "the mouse segment is a compact shape, not a stretched chip: {mouse_left:?}"
    );
}

/// Drive one right click through the public egui input path.
fn right_click(harness: &mut Harness<StudioApp>, pos: egui::Pos2) {
    use egui::{Event, PointerButton};
    harness.input_mut().events.push(Event::PointerMoved(pos));
    harness.step();
    for pressed in [true, false] {
        harness.input_mut().events.push(Event::PointerButton {
            pos,
            button: PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
    }
    harness.step();
}

/// Drive one pointer click through the public egui input path.
fn click(harness: &mut Harness<StudioApp>, pos: egui::Pos2) {
    use egui::{Event, PointerButton};
    harness.input_mut().events.push(Event::PointerMoved(pos));
    harness.step();
    harness.input_mut().events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    harness.step();
    harness.input_mut().events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    harness.step();
    harness.step();
}

/// Two quick primary clicks at one point.
fn double_click(harness: &mut Harness<StudioApp>, pos: egui::Pos2) {
    use egui::{Event, PointerButton};
    harness.input_mut().events.push(Event::PointerMoved(pos));
    harness.step();
    // Both clicks land in one frame, inside egui's double-click window.
    for pressed in [true, false, true, false] {
        harness.input_mut().events.push(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    harness.step();
    harness.step();
}

/// Drive one pointer drag through the public egui input path. `mid` runs
/// after the drag has moved but before the drop, so a probe can inspect the
/// drag preview or save a mid-drag render.
fn drag_with(
    harness: &mut Harness<StudioApp>,
    from: egui::Pos2,
    to: egui::Pos2,
    mut mid: impl FnMut(&mut Harness<StudioApp>),
) {
    use egui::{Event, PointerButton};
    let send = |harness: &mut Harness<StudioApp>, event: Event| {
        harness.input_mut().events.push(event);
        harness.step();
    };
    send(harness, Event::PointerMoved(from));
    send(
        harness,
        Event::PointerButton {
            pos: from,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    );
    for step in 1..=8 {
        let t = step as f32 / 8.0;
        send(
            harness,
            Event::PointerMoved(egui::pos2(
                from.x + (to.x - from.x) * t,
                from.y + (to.y - from.y) * t,
            )),
        );
        if step == 8 {
            mid(harness);
        }
    }
    send(
        harness,
        Event::PointerButton {
            pos: to,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    );
    harness.step();
    harness.step();
}

fn drag(harness: &mut Harness<StudioApp>, from: egui::Pos2, to: egui::Pos2) {
    drag_with(harness, from, to, |_| {});
}

fn page_center(rects: &PageRects, name: &str) -> egui::Pos2 {
    rects
        .callouts
        .iter()
        .chain(rects.picks.iter())
        .rev()
        .find(|(candidate, _)| candidate == name)
        .map(|(_, rect)| rect.center())
        .unwrap_or_else(|| panic!("{name} has no rect: {:?}", rects.callouts))
}

/// Drag and drop in both directions through the real Buttons page: actions
/// onto a callout, a cross cell, and a pad hotspot; buttons onto picker
/// items. Set `NIRI_XMB_DND_PNG_DIR` to save evidence renders.
#[test]
fn drag_and_drop_assigns_in_both_directions() {
    use crate::widgets::drag_chip_state;
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness
        .state_mut()
        .buttons
        .open_dock_code("BTN_NORTH", Situation::Desktop);
    harness.step();
    let rects = page_rects(&harness.ctx);
    let pad = rects
        .callouts
        .iter()
        .find(|(name, _)| name == "pad")
        .unwrap()
        .1;
    let artwork =
        image::load_from_memory(include_bytes!("../../../../assets/controller-render.png"))
            .unwrap();
    let aspect = artwork.height() as f32 / artwork.width() as f32;
    let image = Rect::from_center_size(
        pad.center(),
        if pad.width() * aspect <= pad.height() {
            Vec2::new(pad.width(), pad.width() * aspect)
        } else {
            Vec2::new(pad.height() / aspect, pad.height())
        },
    );
    let hotspot = |code: &str| {
        let spot = Template::Xbox
            .hotspots()
            .iter()
            .find(|spot| spot.code == Some(code))
            .unwrap();
        egui::pos2(
            image.left() + image.width() * spot.x,
            image.top() + image.height() * spot.y,
        )
    };
    let open_popup_chip = page_center(&rects, "dock:xmb.toggle");
    let mouse_left = page_center(&rects, "dock:pointer.left");
    let key_q = page_center(&rects, "dock:key.q");
    let key_w = page_center(&rects, "dock:key.w");
    let key_e = page_center(&rects, "dock:key.e");
    let prev_ws_chip = page_center(&rects, "dock:niri.focus-workspace-prev");
    let lt = page_center(&rects, "BTN_TL2");
    let lb = page_center(&rects, "BTN_TL");
    let y_cell = page_center(&rects, "BTN_NORTH");
    let b_cell = page_center(&rects, "BTN_EAST");
    let binding = |harness: &Harness<StudioApp>, code: &str| {
        harness.state().model["gamepad"]["navi"]["bindings"][code]
            .as_str()
            .map(str::to_string)
    };
    let dock_code = |harness: &Harness<StudioApp>| match harness.state().buttons.dock_target() {
        Some(DockTarget::Button { code, .. }) => Some(code.clone()),
        _ => None,
    };

    let save_render = |harness: &mut Harness<StudioApp>, name: &str| {
        if let Ok(dir) = std::env::var("NIRI_XMB_DND_PNG_DIR") {
            let path = std::path::PathBuf::from(dir).join(name);
            harness
                .render()
                .expect("render")
                .save(&path)
                .expect("save render");
        }
    };

    save_render(&mut harness, "dnd-before.png");
    // Action chip -> callout row. The mid-drag frame proves the ghost is
    // painted and optionally saves the evidence render.
    drag_with(&mut harness, open_popup_chip, lt, |harness| {
        let preview = drag_chip_state(&harness.ctx).expect("drag preview mid-drag");
        assert_eq!(preview.label, "Toggle Popup");
        save_render(harness, "dnd-mid-drag.png");
    });
    assert_eq!(binding(&harness, "BTN_TL2").as_deref(), Some("xmb.toggle"));
    assert_eq!(
        dock_code(&harness).as_deref(),
        Some("BTN_TL2"),
        "a callout drop moves the dock to the dropped-on button"
    );
    // Mouse zone -> cross cell.
    drag(&mut harness, mouse_left, y_cell);
    assert_eq!(
        binding(&harness, "BTN_NORTH").as_deref(),
        Some("pointer.left")
    );
    assert_eq!(
        dock_code(&harness).as_deref(),
        Some("BTN_NORTH"),
        "a cross drop moves the dock"
    );
    // Key cap -> pad hotspot (A button on the drawing).
    drag(&mut harness, key_q, hotspot("BTN_SOUTH"));
    assert_eq!(binding(&harness, "BTN_SOUTH").as_deref(), Some("key.q"));
    assert_eq!(
        dock_code(&harness).as_deref(),
        Some("BTN_SOUTH"),
        "a pad drop moves the dock"
    );
    save_render(&mut harness, "dnd-actions-onto-buttons.png");
    // Callout button -> key cap. A button dropped on a picker item assigns
    // there, and the dock follows it instead of staying on the old button.
    drag(&mut harness, lb, key_w);
    assert_eq!(binding(&harness, "BTN_TL").as_deref(), Some("key.w"));
    assert_eq!(
        dock_code(&harness).as_deref(),
        Some("BTN_TL"),
        "an AssignTo drop moves the dock"
    );
    // Cross-cell button -> desktop chip.
    drag(&mut harness, b_cell, prev_ws_chip);
    assert_eq!(
        binding(&harness, "BTN_EAST").as_deref(),
        Some("niri.focus-workspace-prev")
    );
    assert_eq!(dock_code(&harness).as_deref(), Some("BTN_EAST"));
    // Pad hotspot button (Guide) -> key cap.
    drag(&mut harness, hotspot("BTN_MODE"), key_e);
    assert_eq!(binding(&harness, "BTN_MODE").as_deref(), Some("key.e"));
    assert_eq!(dock_code(&harness).as_deref(), Some("BTN_MODE"));
    save_render(&mut harness, "dnd-buttons-onto-actions.png");
}

/// The D-pad and face groups share one geometry, and the shoulder and stick
/// rows sit on the same lines on both sides of the drawing.
#[test]
fn mirrored_columns_share_row_lines_and_cross_geometry() {
    let Some(mut harness) = studio_harness([1440.0, 920.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    let rects = page_rects(&harness.ctx);
    let find = |name: &str| {
        rects
            .callouts
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("{name} has no recorded rect: {:?}", rects.callouts))
    };
    let near = |a: f32, b: f32| (a - b).abs() <= 0.5;
    for (left, right) in [
        ("BTN_TL2", "BTN_TR2"),
        ("BTN_TL", "BTN_TR"),
        ("L Stick", "R Stick"),
        ("BTN_THUMBL", "BTN_THUMBR"),
    ] {
        let (l, r) = (find(left), find(right));
        eprintln!("{left}: {l:?}\n{right}: {r:?}");
        assert!(near(l.top(), r.top()), "row tops differ for {left}/{right}");
        assert!(
            near(l.width(), r.width()),
            "row widths differ for {left}/{right}"
        );
    }
    let (dpad, face) = (find("D-pad"), find("Face Buttons"));
    eprintln!("D-pad: {dpad:?}\nFace: {face:?}");
    assert!(near(dpad.top(), face.top()), "cross group tops differ");
    assert!(
        near(dpad.height(), face.height()),
        "cross group heights differ"
    );
    assert!(
        near(dpad.width(), face.width()),
        "cross group widths differ"
    );
}

#[test]
fn set_picker_fallback_reset_and_validation_use_daemon_contract() {
    let mut model = default_model();
    let base = model["gamepad"]["navi"]["bindings"].clone();

    for set in 0..modset_count(&model) {
        let situation = Situation::Set(set);
        assert_eq!(
            picker_groups(&situation),
            picker_groups(&Situation::Desktop)
        );
        apply_picker_choice(
            &mut model,
            &situation,
            "BTN_SOUTH",
            PickerChoice::Action("key.q".into()),
        );
        let view = callout_view(Template::Xbox, &model, &situation, "BTN_SOUTH");
        assert!(view.accent);
        let change = default_changes(Template::Xbox, &model)
            .into_iter()
            .find(|change| change.kind == ChangeKind::Modsets)
            .unwrap();
        revert_change(&mut model, &change);
        assert_eq!(
            current_action(&model, &situation, "BTN_SOUTH"),
            current_action(&default_model(), &situation, "BTN_SOUTH")
        );
    }
    assert_eq!(model["gamepad"]["navi"]["bindings"], base);
    for bad in [json!(149), json!(501), json!("oops"), json!("501")] {
        model["gamepad"]["navi"]["xhb"]["tap_ms"] = bad;
        let errors = crate::validation::field_errors(&model);
        assert!(
            errors
                .iter()
                .any(|error| error.path == "gamepad.navi.xhb.tap_ms"),
            "{errors:?}"
        );
    }
    // Reset keeps the modset settings, so repair the invalid value first
    // and prove it survives along with a cleared set map.
    model["gamepad"]["navi"]["xhb"]["tap_ms"] = json!(310);
    model["gamepad"]["navi"]["modset"][1]["bindings"] = json!({"BTN_SOUTH": "key.q"});
    reset_bindings_model(&mut model);
    assert_eq!(model["gamepad"]["navi"]["xhb"]["tap_ms"], json!(310));
    assert_eq!(
        model["gamepad"]["navi"]["modset"],
        default_model()["gamepad"]["navi"]["modset"]
    );
    assert!(crate::validation::field_errors(&model).is_empty());
}

#[test]
fn binding_defaults_follow_the_activator_after_rename_and_reorder() {
    let mut model = default_model();
    model["gamepad"]["navi"]["modset"]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    model["gamepad"]["navi"]["modset"][0]["name"] = json!("Move");
    model["gamepad"]["navi"]["modset"][0]["bindings"]["BTN_DPAD_LEFT"] = json!("key.q");
    apply_picker_choice(
        &mut model,
        &Situation::Set(0),
        "BTN_DPAD_LEFT",
        PickerChoice::Default,
    );
    assert_eq!(
        current_action(&model, &Situation::Set(0), "BTN_DPAD_LEFT").as_deref(),
        Some("niri.move-window-workspace-prev")
    );
}

#[test]
fn drag_and_drop_assigns_in_set_view() {
    let Some(mut harness) = studio_harness([1440.0, 1060.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    // Every modset stays visible, including an empty one.
    let situation = Situation::Set(1);
    harness.state_mut().buttons.situation = situation.clone();
    harness
        .state_mut()
        .buttons
        .open_dock_code("BTN_NORTH", situation.clone());
    harness.step();
    let rects = page_rects(&harness.ctx);
    let mouse_left = page_center(&rects, "dock:pointer.left");
    let key_w = page_center(&rects, "dock:key.w");
    let cell = |name: &str| page_center(&rects, name);
    let before = harness.state().model["gamepad"]["navi"]["bindings"].clone();
    drag(&mut harness, mouse_left, cell("BTN_NORTH"));
    assert_eq!(
        current_action(&harness.state().model, &situation, "BTN_NORTH").as_deref(),
        Some("pointer.left")
    );
    drag(&mut harness, cell("BTN_EAST"), key_w);
    assert_eq!(
        current_action(&harness.state().model, &situation, "BTN_EAST").as_deref(),
        Some("key.w")
    );
    assert_eq!(harness.state().model["gamepad"]["navi"]["bindings"], before);
    // The selected drawing has one pair of crosses. Copy an inherited Base
    // action between slots without writing to a different modset.
    harness.state_mut().model["gamepad"]["navi"]["modset"][1]["bindings"]
        .as_object_mut()
        .unwrap()
        .remove("BTN_DPAD_UP");
    harness.step();
    let rects = page_rects(&harness.ctx);
    let source = page_center(&rects, "BTN_DPAD_UP");
    let target = page_center(&rects, "BTN_EAST");
    drag(&mut harness, source, target);
    assert_eq!(
        current_action(&harness.state().model, &situation, "BTN_EAST").as_deref(),
        Some("key.up")
    );
    assert_eq!(harness.state().model["gamepad"]["navi"]["bindings"], before);
}

#[test]
fn base_page_fits_without_scrolling() {
    const PAGE_ABOVE_DOCK_BUDGET: f32 = 800.0 - DOCK_MIN_HEIGHT - PAGE_TAIL;
    let Some(mut harness) = studio_harness([1440.0, 1100.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.step();
    let rects = page_rects(&harness.ctx);
    let dock = rects.dock.expect("the dock is drawn");
    let (above, viewport) = rects.fit.expect("the page records its fit");
    assert_eq!(
        dock.height(),
        DOCK_HEIGHT,
        "a large window gives the full dock"
    );
    assert!(
        above + dock.height() + PAGE_TAIL <= viewport + 0.5,
        "the page needs {} of {viewport}",
        above + dock.height() + PAGE_TAIL
    );
    assert!(
        above <= PAGE_ABOVE_DOCK_BUDGET,
        "the page above the dock is {above}pt; the budget is {PAGE_ABOVE_DOCK_BUDGET}pt"
    );
}

/// An open button dock shows its whole content, with no scrollbar of its
/// own, in a large window and in the smallest window that gives the dock
/// its full page budget.
#[test]
fn open_dock_shows_all_its_content_without_scrolling() {
    for height in [1100.0, 850.0] {
        let Some(mut harness) = studio_harness([1440.0, height], EXAMPLE_CONFIG) else {
            return;
        };
        open_bindings(&mut harness);
        harness
            .state_mut()
            .buttons
            .open_dock_code("BTN_SOUTH", Situation::Desktop);
        harness.step();
        harness.step();
        let rects = page_rects(&harness.ctx);
        let (content, visible) = rects.dock_scroll.expect("the dock records its scroll area");
        assert!(
            content <= visible + 0.5,
            "{height}pt window: the dock needs {content}pt and shows {visible}pt"
        );
    }
}

#[test]
fn shoulders_and_triggers_are_the_modifiers_of_their_pages() {
    let mut model = default_model();
    assert_eq!(
        links::page_modifiers(&model, &Situation::Set(0)),
        ["BTN_TL"]
    );
    assert_eq!(
        links::page_modifiers(&model, &Situation::Set(1)),
        ["BTN_TR"]
    );
    assert!(links::page_modifiers(&model, &Situation::Desktop).is_empty());
    // Trigger-axis modsets map to their physical trigger buttons on the drawing.
    model["gamepad"]["navi"]["modset"]
        .as_array_mut()
        .unwrap()
        .extend([
            json!({"activator": ["ABS_Z"], "bindings": {}}),
            json!({"activator": ["ABS_RZ"], "bindings": {}}),
        ]);
    assert_eq!(
        links::page_modifiers(&model, &Situation::Set(2)),
        ["BTN_TL2"]
    );
    assert_eq!(
        links::page_modifiers(&model, &Situation::Set(3)),
        ["BTN_TR2"]
    );
    // Every modifier button has its own colour.
    let colors = ["BTN_TL", "BTN_TR", "BTN_TL2", "BTN_TR2"].map(links::modifier_color);
    for (index, color) in colors.iter().enumerate() {
        assert!(
            !colors[index + 1..].contains(color),
            "colour {index} repeats"
        );
    }
    // Each modset tab carries one colour bar for its single activator.
    let app_marks = |situation: &Situation| {
        links::page_modifiers(&model, situation)
            .into_iter()
            .map(links::modifier_color)
            .count()
    };
    assert_eq!(app_marks(&Situation::Set(0)), 1);
    assert_eq!(app_marks(&Situation::Set(2)), 1);
}

#[test]
fn modifier_glyph_sits_in_the_function_box_and_lines_follow_the_toggle() {
    let Some(mut harness) = studio_harness([1440.0, 1100.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.step();
    let pod = |harness: &Harness<StudioApp>, code: &str| {
        crate::widgets::pod_geometry(&harness.ctx, code).unwrap_or_else(|| panic!("{code} pod"))
    };
    // The key chip stays plain like every other key; the modifier marker is
    // the glyph inside the function box, beside the face chip, not a pill.
    for code in ["BTN_TL", "BTN_TR"] {
        let pod = pod(&harness, code);
        let marker = pod.tag.unwrap_or_else(|| panic!("{code} opens pages"));
        assert!(
            !marker.intersects(pod.face),
            "{code}: {marker:?} {:?}",
            pod.face
        );
    }
    assert!(pod(&harness, "BTN_THUMBL").tag.is_none());
    // The toggle is on the page and defaults off; the lane space only
    // exists while the lines are on.
    assert!(!harness.state().buttons.show_lines);
    let off = harness.state().lane_space();
    harness.state_mut().buttons.show_lines = true;
    harness.step();
    assert!(harness.state().lane_space() > off);
}

#[test]
fn cross_groups_are_compact_and_sit_against_the_drawing() {
    let Some(mut harness) = studio_harness([1440.0, 1100.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    let rects = page_rects(&harness.ctx);
    let find = |name: &str| {
        rects
            .callouts
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("{name} has no recorded rect"))
    };
    let (dpad, face) = (find("D-pad"), find("Face Buttons"));
    assert!(
        dpad.width() <= 250.0,
        "D-pad group is {}pt wide",
        dpad.width()
    );
    assert!(
        face.width() <= 250.0,
        "face group is {}pt wide",
        face.width()
    );
    // The left group ends where the left callout rows end; the right group
    // starts where the right rows start.
    assert!((dpad.right() - find("BTN_TL").right()).abs() <= 0.5);
    assert!((face.left() - find("BTN_TR").left()).abs() <= 0.5);
}

#[test]
fn double_clicking_the_modifier_glyph_shows_its_first_page() {
    let Some(mut harness) = studio_harness([1440.0, 1100.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.step();
    let glyph = crate::widgets::pod_geometry(&harness.ctx, "BTN_TL")
        .and_then(|pod| pod.tag)
        .expect("LB is a modifier");
    assert_eq!(harness.state().buttons.situation, Situation::Desktop);
    click(&mut harness, glyph.center());
    harness.step();
    assert_eq!(
        harness.state().buttons.situation,
        Situation::Desktop,
        "one click selects the row and leaves the page alone"
    );
    double_click(&mut harness, glyph.center());
    harness.step();
    assert_eq!(harness.state().buttons.situation, Situation::Set(0));
}

/// The page starts at the left edge of its card, and the keyboard keeps its
/// shape inside the dock without a horizontal scrollbar of its own.
#[test]
fn page_is_left_aligned_and_the_keyboard_needs_no_scroll() {
    // A large display and the default 1440 px window at 1.2 zoom (1200pt).
    for size in [[1440.0, 1100.0], [1200.0, 900.0]] {
        keyboard_fits_at(size);
    }
}

fn keyboard_fits_at(size: [f32; 2]) {
    let Some(mut harness) = studio_harness(size, EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness
        .state_mut()
        .buttons
        .open_dock_code("BTN_SOUTH", Situation::Desktop);
    harness.step();
    harness.step();
    let rects = page_rects(&harness.ctx);
    let dock = rects.dock.expect("dock");
    let row = rects
        .callouts
        .iter()
        .find(|(name, _)| name == "BTN_TL")
        .map(|(_, rect)| *rect)
        .expect("LB row");
    assert!(
        (row.left() - dock.left()).abs() <= 1.0,
        "stage starts at {} but the dock at {}",
        row.left(),
        dock.left()
    );
    let board = rects
        .picks
        .iter()
        .find(|(name, _)| name == "keyboard-board")
        .map(|(_, rect)| *rect)
        .expect("keyboard board");
    assert!(
        board.right() <= dock.right() + 0.5,
        "the keyboard leaves the dock: {board:?} vs {dock:?}"
    );
    assert!(
        board.width() <= 900.0,
        "the keyboard is stretched to {}pt",
        board.width()
    );
}

#[test]
fn changed_control_shows_no_callout_marker_and_no_reset_pill() {
    let Some(mut harness) = studio_harness([1440.0, 1100.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.state_mut().model["gamepad"]["navi"]["bindings"]["BTN_TL"] =
        serde_json::json!("pointer.right");
    harness.step();
    harness.step();
    let view = callout_view(
        Template::Xbox,
        &harness.state().model,
        &Situation::Desktop,
        "BTN_TL",
    );
    assert_eq!(view.main, "Right Click");
    // Reset lives in the dock only; the callouts carry no Reset field.
    assert!(
        harness
            .state()
            .focus
            .nodes()
            .iter()
            .all(|node| !node.label.starts_with("Reset ")
                || !matches!(
                    node.kind,
                    crate::focus::NodeKind::Item(ItemGroup::Callouts, _)
                )),
        "callouts offer no Reset item"
    );
}

#[test]
fn tab_arrows_enter_drive_situation_tabs() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    // Verbs reach the Layers group's second chip; confirm selects it.
    goto(&mut harness, ItemGroup::Situations.item_id(1));
    assert_eq!(
        harness.state().focus.current_item(),
        Some((ItemGroup::Situations, 1))
    );
    key(&mut harness, egui::Key::Enter);
    let app = harness.state();
    let tabs = visible_situations(&app.model);
    assert_eq!(app.buttons.situation, tabs[1]);
    assert!(
        !app.native_focused,
        "keyboard mode surrenders egui-native focus"
    );
}

#[test]
fn esc_backs_out_one_level_at_a_time() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.state_mut().buttons.dock = Some(DockTarget::Button {
        code: "BTN_SOUTH".to_string(),
        situation: Situation::Desktop,
    });
    harness.step();
    key(&mut harness, egui::Key::ArrowDown);
    assert!(harness.state().focus.is_active());
    // First Esc closes the dock; the ring stays on the rail.
    key(&mut harness, egui::Key::Escape);
    assert!(harness.state().buttons.dock.is_none());
    assert!(harness.state().focus.is_active());
    // At the rail the next Esc opens the main menu.
    key(&mut harness, egui::Key::Escape);
    assert!(harness.state().show_menu);
}

#[test]
fn typing_owns_arrows() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.state_mut().buttons.dock = Some(DockTarget::Button {
        code: "BTN_SOUTH".to_string(),
        situation: Situation::Desktop,
    });
    harness.step();
    let search = harness
        .state()
        .buttons
        .search_rect
        .expect("dock search box records its rect");
    click(&mut harness, search.center());
    assert!(
        harness.state().native_focused,
        "clicking the search box focuses it natively"
    );
    harness.key_press(egui::Key::ArrowRight);
    harness.step();
    assert!(
        !harness.state().focus.is_active(),
        "arrows never yank focus out of a text field"
    );
}

#[test]
fn verbs_reach_callouts_and_the_dock_is_their_editor() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    let order: Vec<String> = harness
        .state()
        .buttons
        .callout_rects
        .iter()
        .map(|(code, _)| code.clone())
        .collect();
    assert!(order.len() > 2, "the Buttons page lists callouts");
    goto(&mut harness, ItemGroup::Callouts.item_id(1));
    key(&mut harness, egui::Key::Enter);
    assert_eq!(
        harness.state().buttons.dock_target(),
        Some(&DockTarget::Button {
            code: order[1].clone(),
            situation: Situation::Desktop,
        }),
        "Enter opens the dock for the focused callout, like a click"
    );
    assert!(
        harness.state().focus.path().contains(&ItemGroup::Dock.id()),
        "the ring moves into the dock"
    );
    key(&mut harness, egui::Key::Escape);
    assert!(
        harness.state().buttons.dock_target().is_none(),
        "close shuts the dock"
    );
    assert_eq!(
        harness.state().focus.current_item(),
        Some((ItemGroup::Callouts, 1)),
        "and returns the ring to the callout"
    );
}

#[test]
fn native_tab_chains_while_typing_and_esc_returns_to_void() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.state_mut().buttons.dock = Some(DockTarget::Button {
        code: "BTN_SOUTH".to_string(),
        situation: Situation::Desktop,
    });
    harness.step();
    let search = harness
        .state()
        .buttons
        .search_rect
        .expect("dock search box records its rect");
    click(&mut harness, search.center());
    // Tab while a field holds focus stays native: the engine never activates.
    harness.key_press(egui::Key::Tab);
    harness.step();
    assert!(!harness.state().focus.is_active());
    assert!(
        harness.state().native_focused,
        "native focus moved to the next widget"
    );
    // Esc clears native focus without showing the ring; the next verb
    // from pointer mode shows it on the shown section.
    harness.key_press(egui::Key::Escape);
    harness.step();
    assert!(!harness.state().native_focused);
    assert!(!harness.state().focus.is_active());
    key(&mut harness, egui::Key::Tab);
    assert_eq!(
        harness
            .state()
            .focus
            .current()
            .map(|node| node.kind.clone()),
        Some(NodeKind::Section(Section::Controller.index()))
    );
}

/// Open the dock for a button without clicking, like the render harness.
fn open_dock(harness: &mut Harness<StudioApp>, code: &str) {
    let situation = harness.state().buttons.situation.clone();
    harness.state_mut().buttons.open_dock_code(code, situation);
    harness.step();
}

/// Focusable dock items in draw order: `nothing`, `default`, then actions.
fn dock_items(harness: &Harness<StudioApp>) -> Vec<(String, egui::Rect)> {
    dock_focus_items(&page_rects(&harness.ctx))
        .into_iter()
        .map(|(key, rect)| (key.to_string(), rect))
        .collect()
}

/// Verbs from pointer mode to dock item `index`. Nothing and Default are
/// native buttons too; the tree keeps the native stop for them.
fn focus_dock_item(harness: &mut Harness<StudioApp>, index: usize) {
    let rect = dock_items(harness)[index].1;
    let id = harness
        .state()
        .content_focus
        .iter()
        .find(|(_, drawn)| *drawn == rect)
        .map_or(ItemGroup::Dock.item_id(index), |(id, _)| *id);
    goto(harness, id);
}

#[test]
fn enter_on_dock_item_assigns_its_action() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    open_dock(&mut harness, "BTN_SOUTH");
    let items = dock_items(&harness);
    let index = items
        .iter()
        .position(|(key, _)| key == "pointer.left")
        .expect("the dock offers Left click");
    focus_dock_item(&mut harness, index);
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_eq!(
        harness.state().model["gamepad"]["navi"]["bindings"]["BTN_SOUTH"],
        serde_json::json!("pointer.left")
    );
    assert!(
        harness.state().buttons.dock_target().is_some(),
        "assigning keeps the dock open"
    );
}

#[test]
fn enter_on_nothing_clears_the_binding() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    open_dock(&mut harness, "BTN_SOUTH");
    apply_picker_choice(
        &mut harness.state_mut().model,
        &Situation::Desktop,
        "BTN_SOUTH",
        PickerChoice::Action("pointer.left".to_string()),
    );
    harness.step();
    let items = dock_items(&harness);
    let index = items
        .iter()
        .position(|(key, _)| key == "nothing")
        .expect("the dock header offers Nothing");
    focus_dock_item(&mut harness, index);
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert!(
        harness.state().model["gamepad"]["navi"]["bindings"]
            .get("BTN_SOUTH")
            .is_none(),
        "Nothing removes the binding"
    );
}

#[test]
fn enter_on_layer_callout_opens_its_layer_dock() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.state_mut().buttons.situation = Situation::Set(0);
    harness.step();
    let code = harness.state().buttons.callout_rects[0].0.clone();
    goto(&mut harness, ItemGroup::Callouts.item_id(0));
    key(&mut harness, egui::Key::Enter);
    assert_eq!(
        harness.state().buttons.dock_target(),
        Some(&DockTarget::Button {
            code,
            situation: Situation::Set(0)
        })
    );
}

#[test]
fn cross_cells_join_the_callout_order() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    let order: Vec<String> = harness
        .state()
        .buttons
        .callout_rects
        .iter()
        .map(|(code, _)| code.clone())
        .collect();
    for code in [
        "BTN_DPAD_UP",
        "BTN_DPAD_DOWN",
        "BTN_DPAD_LEFT",
        "BTN_DPAD_RIGHT",
        "BTN_NORTH",
        "BTN_EAST",
        "BTN_SOUTH",
        "BTN_WEST",
    ] {
        assert!(
            order.contains(&code.to_string()),
            "cross cell {code} is keyboard-reachable"
        );
    }
    let index = order
        .iter()
        .position(|code| code == "BTN_DPAD_UP")
        .expect("D-pad up is listed");
    goto(&mut harness, ItemGroup::Callouts.item_id(index));
    key(&mut harness, egui::Key::Enter);
    assert_eq!(
        harness.state().buttons.dock_target(),
        Some(&DockTarget::Button {
            code: "BTN_DPAD_UP".to_string(),
            situation: Situation::Desktop,
        }),
        "Enter edits the focused cross cell, like a click"
    );
}

#[test]
fn hint_bar_shows_native_focus_while_typing() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.state_mut().buttons.dock = Some(DockTarget::Button {
        code: "BTN_SOUTH".to_string(),
        situation: Situation::Desktop,
    });
    harness.step();
    let search = harness
        .state()
        .buttons
        .search_rect
        .expect("dock search box records its rect");
    click(&mut harness, search.center());
    let (mode, hints) = harness.state().hint_state();
    assert_eq!(mode, "Editing");
    assert!(hints.contains(&("Esc".to_string(), "done".to_string())));
}

#[test]
fn dock_region_follows_the_search_filter() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    open_dock(&mut harness, "BTN_SOUTH");
    harness.state_mut().buttons.search = "scroll".to_string();
    harness.step();
    let items = dock_items(&harness);
    assert!(
        !items.iter().any(|(key, _)| key == "title"),
        "static dock title must not be registered as a focusable dock item: {items:?}"
    );
    let (index, action) = items
        .iter()
        .enumerate()
        .find(|(_, (key, _))| !["nothing", "default"].contains(&key.as_str()))
        .map(|(index, (key, _))| (index, key.clone()))
        .expect("the filter leaves a scroll action");
    assert!(
        action.contains("scroll"),
        "expected a filtered scroll action, got {action:?}"
    );
    focus_dock_item(&mut harness, index);
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_eq!(
        harness.state().model["gamepad"]["navi"]["bindings"]["BTN_SOUTH"],
        serde_json::json!(action)
    );
    let config = niri_xmb::config::Config::from_effective_json_value(&harness.state().model)
        .expect("dock confirmation must produce a valid config");
    assert!(
        config.validate_all().is_empty(),
        "dock confirmation failed daemon validation: {:?}",
        config.validate_all()
    );
}

#[test]
fn popup_verb_changes_revert_each_input_and_keep_desktop_independent() {
    let mut model = default_model();
    let desktop = model["gamepad"]["navi"].clone();
    model["gamepad"]["popup"]["up"]["keys"] = json!(["Up", "w"]);
    model["gamepad"]["popup"]["up"]["buttons"] = json!(["0x2f0"]);
    let changes = default_changes(Template::Xbox, &model);
    assert_eq!(changes.len(), 2);
    let keyboard = changes
        .iter()
        .find(|change| change.kind == ChangeKind::Popup("keys".into()))
        .unwrap();
    revert_change(&mut model, keyboard);
    assert_eq!(model["gamepad"]["popup"]["up"]["keys"], json!(["Up"]));
    assert_eq!(model["gamepad"]["popup"]["up"]["buttons"], json!(["0x2f0"]));
    let button = changes
        .iter()
        .find(|change| change.kind == ChangeKind::Popup("buttons".into()))
        .unwrap();
    revert_change(&mut model, button);
    assert!(default_changes(Template::Xbox, &model).is_empty());
    assert_eq!(model["gamepad"]["navi"], desktop);
}

#[test]
fn popup_field_errors_use_daemon_wording_for_each_input() {
    let mut model = default_model();
    model["gamepad"]["popup"]["up"]["keys"] = json!(["Up", "not_a_keysym"]);
    model["gamepad"]["popup"]["down"]["buttons"] = json!(["NOT_A_BUTTON"]);
    let config: Config = serde_json::from_value(model.clone()).unwrap();
    let errors = crate::validation::field_errors(&model);
    for field in ["gamepad.popup.up.keys", "gamepad.popup.down.buttons"] {
        let daemon = config
            .validate_all()
            .into_iter()
            .find(|message| message.starts_with(field))
            .unwrap();
        assert!(
            errors
                .iter()
                .any(|error| error.path == field && error.message == daemon)
        );
    }
}

#[test]
fn popup_confirm_setting_diff_revert_and_reset_follow_defaults() {
    let mut model = default_model();
    model["gamepad"]["popup_confirm_button"] = json!("circle");
    let changes = default_changes(Template::Xbox, &model);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, ChangeKind::PopupConfirmButton);
    revert_change(&mut model, &changes[0]);
    assert_eq!(model["gamepad"]["popup_confirm_button"], "cross");
    model["gamepad"]["popup_confirm_button"] = json!("circle");
    reset_bindings_model(&mut model);
    assert_eq!(model["gamepad"]["popup_confirm_button"], "cross");
    assert!(default_changes(Template::Xbox, &model).is_empty());
}

#[test]
fn buttons_situations_are_base_and_modsets() {
    let model = default_model();
    let mut expected = vec![Situation::Desktop];
    expected.extend((0..modset_count(&model)).map(Situation::Set));
    assert_eq!(visible_situations(&model), expected);
}

/// The header slots keep their rects for every selected control, default,
/// and situation, at both review sizes.
#[test]
fn dock_header_slots_keep_their_rects_across_controls_and_situations() {
    for size in [[1920.0, 1080.0], [900.0, 600.0]] {
        let Some(mut harness) = studio_harness(size, EXAMPLE_CONFIG) else {
            return;
        };
        open_bindings(&mut harness);
        harness.state_mut().model["gamepad"]["navi"]["modset"][0]["name"] =
            json!("A Very Long Modset Name");
        harness.step();
        let mut baseline: Option<[Rect; 4]> = None;
        let cases = [
            ("BTN_SOUTH", Situation::Desktop),
            ("BTN_DPAD_DOWN", Situation::Desktop),
            ("BTN_TRIGGER_HAPPY1", Situation::Desktop),
            ("BTN_SOUTH", Situation::Set(0)),
        ];
        for (index, (code, situation)) in cases.into_iter().enumerate() {
            harness.state_mut().buttons.situation = situation.clone();
            harness
                .state_mut()
                .buttons
                .open_dock_code(code, situation.clone());
            harness.step();
            harness.step();
            let rects = page_rects(&harness.ctx);
            let pick = |key: &str| {
                rects
                    .picks
                    .iter()
                    .rev()
                    .find(|(name, _)| name == key)
                    .map(|(_, rect)| *rect)
                    .unwrap_or_else(|| panic!("{key} is drawn"))
            };
            let header = [
                pick("dock:title"),
                pick("dock:search"),
                pick("dock:nothing"),
                pick("dock:default"),
            ];
            assert_eq!(
                header[2].size(),
                Vec2::splat(DOCK_ICON_SIZE),
                "{size:?} case {index}: trash slot"
            );
            assert_eq!(
                header[3].size(),
                Vec2::splat(DOCK_ICON_SIZE),
                "{size:?} case {index}: refresh slot"
            );
            assert!(
                header[1].width() >= DOCK_SEARCH_MIN_WIDTH - 1.0,
                "{size:?} case {index}: search field narrower than its floor"
            );
            match baseline {
                Some(base) => assert_eq!(
                    header, base,
                    "{size:?} case {index} {code} {situation:?} moved the header"
                ),
                None => baseline = Some(header),
            }
        }
    }
}

/// Icon-only header buttons keep the words as their accessible names, the
/// refresh hover states the default, and a no-op refresh writes nothing.
#[test]
fn dock_icon_buttons_keep_their_words_and_disabled_state() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness
        .state_mut()
        .buttons
        .open_dock_code("BTN_SOUTH", Situation::Desktop);
    harness.step();
    harness.step();
    let rects = page_rects(&harness.ctx);
    let label = |key: &str| {
        rects
            .pick_labels
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| panic!("{key} has a label"))
    };
    assert_eq!(label("dock:nothing"), "Nothing");
    assert_eq!(label("dock:default"), "Default: Left Click");
    let nodes = harness.state().focus.nodes();
    for (key, text) in [
        ("dock:nothing", "Nothing"),
        ("dock:default", "Default: Left Click"),
    ] {
        let rect = rects
            .picks
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, rect)| *rect)
            .unwrap();
        assert!(
            nodes
                .iter()
                .any(|node| node.label == text && node.rect == rect),
            "the focus tree misses {text:?}"
        );
    }
    // South already runs its default, so the refresh icon is disabled: a
    // click must not record a new edit.
    let before = harness.state().model.clone();
    let refresh = rects
        .picks
        .iter()
        .rev()
        .find(|(name, _)| name == "dock:default")
        .map(|(_, rect)| *rect)
        .unwrap();
    click(&mut harness, refresh.center());
    assert_eq!(
        harness.state().model,
        before,
        "a disabled refresh wrote the model"
    );
    assert!(
        harness.state().buttons.dock_target().is_some_and(
            |target| matches!(target, DockTarget::Button { code, .. } if code == "BTN_SOUTH")
        ),
        "the dock stays on the edited button"
    );
}

/// Dragging one callout onto another swaps the two assignments, and one
/// undo restores both.
#[test]
fn dragging_a_callout_onto_another_swaps_them_in_one_undo_step() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    let rects = page_rects(&harness.ctx);
    let binding = |harness: &Harness<StudioApp>, code: &str| {
        harness.state().model["gamepad"]["navi"]["bindings"][code]
            .as_str()
            .map(str::to_string)
    };
    let north_before = binding(&harness, "BTN_NORTH");
    let east_before = binding(&harness, "BTN_EAST");
    assert_ne!(north_before, east_before);
    drag(
        &mut harness,
        page_center(&rects, "BTN_NORTH"),
        page_center(&rects, "BTN_EAST"),
    );
    assert_eq!(binding(&harness, "BTN_NORTH"), east_before);
    assert_eq!(binding(&harness, "BTN_EAST"), north_before);
    // One undo returns both sides: the swap is a single history step.
    harness.input_mut().modifiers = egui::Modifiers::CTRL;
    harness.input_mut().events.push(egui::Event::Key {
        key: egui::Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::CTRL,
    });
    harness.step();
    harness.input_mut().modifiers = egui::Modifiers::NONE;
    harness.step();
    harness.step();
    assert_eq!(binding(&harness, "BTN_NORTH"), north_before);
    assert_eq!(binding(&harness, "BTN_EAST"), east_before);
}

/// A swap inside a modset writes only that modset's table.
#[test]
fn swapping_inside_a_modset_keeps_base_untouched() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    let situation = Situation::Set(0);
    harness.state_mut().buttons.situation = situation.clone();
    harness
        .state_mut()
        .buttons
        .open_dock_code("BTN_SOUTH", situation.clone());
    harness.step();
    let base = harness.state().model["gamepad"]["navi"]["bindings"].clone();
    let rects = page_rects(&harness.ctx);
    drag(
        &mut harness,
        page_center(&rects, "BTN_NORTH"),
        page_center(&rects, "BTN_EAST"),
    );
    let action =
        |code: &str| current_action(&harness.state().model, &situation, code).unwrap_or_default();
    assert_eq!(action("BTN_NORTH"), "pointer.right");
    assert_eq!(action("BTN_EAST"), "xmb.toggle");
    assert_eq!(
        harness.state().model["gamepad"]["navi"]["bindings"],
        base,
        "a modset swap must not write Base"
    );
}

/// Right-click shows the floating trash button without moving the layout;
/// using it, Esc, or a click elsewhere closes it.
#[test]
fn right_click_callout_trash_clears_without_moving_the_layout() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.step();
    let before = page_rects(&harness.ctx);
    right_click(&mut harness, page_center(&before, "BTN_NORTH"));
    assert!(
        harness.state().buttons.trash_overlay.is_some(),
        "right click on a callout opens the trash"
    );
    let opened = page_rects(&harness.ctx);
    assert_eq!(opened.dock, before.dock, "the dock moved");
    assert_eq!(opened.callouts, before.callouts, "a callout moved");
    assert_eq!(opened.picks, before.picks, "a header slot moved");
    let trash = harness
        .state()
        .buttons
        .trash_rect
        .expect("the overlay is drawn");
    click(&mut harness, trash.center());
    assert_eq!(
        harness.state().model["gamepad"]["navi"]["bindings"]["BTN_NORTH"],
        serde_json::Value::Null
    );
    assert!(harness.state().buttons.trash_overlay.is_none());
    let after = page_rects(&harness.ctx);
    assert_eq!(after.callouts, before.callouts, "clearing moved a callout");
    assert_eq!(after.dock, before.dock, "clearing moved the dock");
    // The toolbar's Display toggle counts changed bindings, so its own label
    // width legitimately follows the clear; the header slots must not.
    assert_eq!(
        after
            .picks
            .iter()
            .filter(|(name, _)| name.starts_with("dock:"))
            .collect::<Vec<_>>(),
        before
            .picks
            .iter()
            .filter(|(name, _)| name.starts_with("dock:"))
            .collect::<Vec<_>>(),
        "clearing moved a header slot"
    );

    // Esc closes the overlay without clearing.
    right_click(&mut harness, page_center(&after, "BTN_EAST"));
    assert!(harness.state().buttons.trash_overlay.is_some());
    harness.key_press(egui::Key::Escape);
    harness.step();
    harness.step();
    assert!(
        harness.state().buttons.trash_overlay.is_none(),
        "Esc keeps it"
    );
    assert_eq!(
        harness.state().model["gamepad"]["navi"]["bindings"]["BTN_EAST"],
        serde_json::json!("pointer.right"),
        "Esc must not clear"
    );

    // A click elsewhere closes it too.
    right_click(&mut harness, page_center(&after, "BTN_EAST"));
    assert!(harness.state().buttons.trash_overlay.is_some());
    click(&mut harness, egui::pos2(4.0, 4.0));
    assert!(
        harness.state().buttons.trash_overlay.is_none(),
        "a click outside keeps the overlay"
    );
    assert_eq!(
        harness.state().model["gamepad"]["navi"]["bindings"]["BTN_EAST"],
        serde_json::json!("pointer.right")
    );

    // Cross-group cells show the same overlay.
    right_click(&mut harness, page_center(&after, "BTN_DPAD_LEFT"));
    assert!(matches!(
        harness.state().buttons.trash_overlay.as_ref(),
        Some((code, _)) if code == "BTN_DPAD_LEFT"
    ));
    harness.key_press(egui::Key::Escape);
    harness.step();
    harness.step();
}

/// Hovering a face or D-pad cell opens no hover card: the cell already names
/// its button and action, and a repeated name is the reported bug.
#[test]
fn face_and_dpad_cells_open_no_hover_card() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.step();
    for code in DPAD.into_iter().chain(FACE) {
        let rects = page_rects(&harness.ctx);
        let center = rects
            .callouts
            .iter()
            .rev()
            .find(|(name, _)| name == code)
            .map(|(_, rect)| rect.center())
            .unwrap_or_else(|| panic!("{code} has a cell rect"));
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(center));
        harness.step();
        harness.step();
        let id = page_rects(&harness.ctx)
            .cell_ids
            .iter()
            .rev()
            .find(|(name, _)| name == code)
            .map(|(_, id)| *id)
            .unwrap_or_else(|| panic!("{code} records its response id"));
        assert!(
            !egui::Tooltip::was_tooltip_open_last_frame(&harness.ctx, id),
            "{code} opened a hover card"
        );
    }
}

/// The drag ghost names the dragged button once.
#[test]
fn drag_ghost_names_each_button_once() {
    assert_eq!(binding_drag_label(Template::Ds4, "BTN_NORTH"), "Triangle");
    assert_eq!(binding_drag_label(Template::Ds4, "BTN_EAST"), "Circle");
    assert_eq!(binding_drag_label(Template::Xbox, "BTN_NORTH"), "Y");
    assert_eq!(binding_drag_label(Template::Switch, "BTN_NORTH"), "X");
}
