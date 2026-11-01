use super::*;
use niri_xmb::config::Config;

fn default_model() -> Value {
    template_model().clone()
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
    assert_eq!(button_face_label(Template::Ds4, "BTN_SOUTH"), "Cross");
    assert_eq!(button_face_label(Template::Ds4, "BTN_EAST"), "Circle");
    assert_eq!(button_face_label(Template::Ds4, "BTN_WEST"), "Square");
    assert_eq!(button_face_label(Template::Ds4, "BTN_NORTH"), "Triangle");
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
    assert_eq!(action_label("tab"), "Next output");
    assert_eq!(action_label("back"), "Previous output");
    assert_eq!(action_label("close"), "Close popup");
    assert_eq!(action_label("open"), "Open popup");
    assert_eq!(action_label("confirm"), "Activate");
    assert_eq!(action_label("pointer.left"), "Left click");
    assert_eq!(action_label("pointer.scroll-down"), "Scroll down");
    assert_eq!(action_label("niri.focus-workspace-next"), "Next workspace");
    assert_eq!(
        action_label("niri.move-window-monitor-prev"),
        "Move window to previous monitor"
    );
    assert_eq!(action_label("key.esc"), "Esc");
    assert_eq!(action_label("key.f10"), "F10");
    assert_eq!(action_label("key.a"), "A");
    assert_eq!(action_label("custom.action"), "custom.action");
}

#[test]
fn callout_labels_describe_each_situation() {
    let model = default_model();
    let desktop = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_SOUTH");
    assert_eq!(desktop.face, "A");
    assert_eq!(desktop.main, "Left click");
    assert!(!desktop.dimmed);
    assert!(!desktop.changed);

    let popup = callout_view(Template::Xbox, &model, &Situation::Popup, "BTN_SOUTH");
    assert_eq!(popup.main, "Activate");
    assert!(!popup.dimmed);

    // LB is a hold input in the default config: the callout names the hold
    // and keeps the tap action visible.
    let lb = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_TL");
    assert_eq!(lb.main, "Back mouse button");
    assert!(lb.detail.contains("Hold LB"), "{}", lb.detail);

    // Trigger buttons share their axis with the Hold, so the callout names
    // the Hold on the pedal and the mode-toggle detail reaches Guide.
    let lt = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_TL2");
    assert_eq!(lt.main, "Brake");
    assert!(lt.detail.contains("Hold LT + RT"), "{}", lt.detail);
    let guide = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_MODE");
    assert!(guide.detail.contains("mode toggle"), "{}", guide.detail);

    // In the hold view a bound button shows the hold action in accent and
    // an unchanged button says it still runs its Desktop action.
    let hold = Situation::Hold("workspace".to_string());
    let up = callout_view(Template::Xbox, &model, &hold, "BTN_DPAD_UP");
    assert_eq!(up.main, "Previous window");
    assert!(up.accent);
    assert!(!up.dimmed);
    let a = callout_view(Template::Xbox, &model, &hold, "BTN_SOUTH");
    assert_eq!(a.main, "Left click");
    assert_eq!(a.detail, "(Desktop)");
    assert!(a.dimmed);
    let lb = callout_view(Template::Xbox, &model, &hold, "BTN_TL");
    assert_eq!(lb.badge.as_deref(), Some("Held"));
    assert!(lb.detail.contains("Hold LB"));
}

#[test]
fn changed_buttons_carry_a_dot_only_against_the_defaults() {
    let mut model = default_model();
    model["gamepad"]["navi"]["bindings"]["BTN_NORTH"] = json!("key.enter");
    let y = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_NORTH");
    assert!(y.changed);
    assert_eq!(y.main, "Enter");
    let x = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_WEST");
    assert!(!x.changed);

    // The Popup table keeps its own comparison.
    let popup = callout_view(Template::Xbox, &model, &Situation::Popup, "BTN_NORTH");
    assert!(!popup.changed);
    assert_eq!(popup.main, "Activate");
}

#[test]
fn unpressed_buttons_show_a_dim_dash() {
    let mut model = default_model();
    model["gamepad"]["buttons"]
        .as_object_mut()
        .unwrap()
        .remove("BTN_SOUTH");
    let popup = callout_view(Template::Xbox, &model, &Situation::Popup, "BTN_SOUTH");
    assert_eq!(popup.main, "—");
    assert!(popup.dimmed);
    assert!(popup.changed);
}

#[test]
fn dpad_collapses_to_one_line_for_a_key_family() {
    let model = default_model();
    let desktop = dpad_view(Template::Xbox, &model, &Situation::Desktop);
    assert_eq!(desktop.summary, "Arrow keys");
    let popup = dpad_view(Template::Xbox, &model, &Situation::Popup);
    assert_eq!(popup.summary, "Select up / down / left / right");
    let hold = dpad_view(
        Template::Xbox,
        &model,
        &Situation::Hold("workspace".to_string()),
    );
    assert_eq!(hold.summary, "Workspace left / right · Window up / down");
    let monitor = dpad_view(
        Template::Xbox,
        &model,
        &Situation::Hold("monitor".to_string()),
    );
    assert_eq!(
        monitor.summary,
        "Move window up / down · Focus monitor left / right"
    );
}

#[test]
fn defaults_diff_counts_cells_holds_and_combos() {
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
    assert_eq!(changes.len(), 1, "{changes:#?}");
    assert_eq!(changes[0].label, "Open popup");

    let mut model = default_model();
    model["gamepad"]["navi"]["bindings"]["BTN_NORTH"] = json!("key.enter");
    model["gamepad"]["open_combo"] = json!(["BTN_SELECT", "BTN_START"]);
    let changes = default_changes(Template::Xbox, &model);
    assert_eq!(changes.len(), 2, "{changes:#?}");
    assert!(changes.iter().any(|change| change.label == "Y · Desktop"));
    assert!(changes.iter().any(|change| change.label == "Open popup"));
}

#[test]
fn reverting_one_change_restores_only_that_cell() {
    let mut model = default_model();
    model["gamepad"]["navi"]["bindings"]["BTN_NORTH"] = json!("key.enter");
    model["gamepad"]["buttons"]["BTN_SOUTH"] = json!("close");
    let changes = default_changes(Template::Xbox, &model);
    let y = changes
        .iter()
        .find(|change| change.label == "Y · Desktop")
        .unwrap();
    revert_change(&mut model, y);
    assert_eq!(
        model["gamepad"]["navi"]["bindings"]["BTN_NORTH"],
        json!("xmb.open")
    );
    assert_eq!(model["gamepad"]["buttons"]["BTN_SOUTH"], json!("close"));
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

    let popup = Situation::Popup;
    apply_picker_choice(
        &mut model,
        &popup,
        "BTN_SOUTH",
        PickerChoice::Action("close".to_string()),
    );
    assert_eq!(model["gamepad"]["buttons"]["BTN_SOUTH"], json!("close"));
}

#[test]
fn owner_fixture_migrates_to_three_changes_and_three_notes() {
    let source = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../niri-xmb/tests/fixtures/owner-gamepad.toml"
    ))
    .unwrap();
    let mut config: Config = toml::from_str(&source).unwrap();
    let notes = config.migrate();
    assert_eq!(notes.len(), 3, "{notes:#?}");
    assert!(
        notes
            .iter()
            .any(|note| note.contains("Trigger hold threshold"))
    );
    assert!(notes.iter().any(|note| note.contains("xmb.open")));
    assert!(notes.iter().any(|note| note.contains("Super")));
    let model = serde_json::to_value(config).unwrap();
    let changes = default_changes(Template::Xbox, &model);
    // The fixture has no window/workspace holds, so the page reports the two
    // removed defaults beside the open combo.
    assert_eq!(changes.len(), 3, "{changes:#?}");
    assert!(
        changes.iter().any(|change| change.label == "Hold LB"),
        "{changes:#?}"
    );
    assert!(
        changes.iter().any(|change| change.label == "Hold RB"),
        "{changes:#?}"
    );
    assert!(
        changes.iter().any(|change| change.label == "Open popup"),
        "{changes:#?}"
    );
}

#[test]
fn picker_lists_only_actions_valid_in_that_situation() {
    let desktop = picker_groups(&Situation::Desktop);
    let flat = desktop
        .iter()
        .flat_map(|(_, items)| items.iter().copied())
        .collect::<Vec<_>>();
    assert_eq!(flat.len(), ACTIONS.len());
    for action in &flat {
        assert!(ACTIONS.contains(action), "{action} missing from ACTIONS");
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
    assert!(flat.contains(&"xmb.open"));

    let popup = picker_groups(&Situation::Popup);
    let flat = popup
        .iter()
        .flat_map(|(_, items)| items.iter().copied())
        .collect::<Vec<_>>();
    assert_eq!(flat, XMB_ACTIONS);
    assert!(!flat.contains(&"open"));
    for action in &flat {
        let mut config = Config::default();
        let value: niri_xmb::config::GamepadAction = serde_json::from_value(json!(action)).unwrap();
        config
            .gamepad
            .buttons
            .insert("BTN_SOUTH".to_string(), value);
        assert!(
            config.validate_all().is_empty(),
            "{action} is not a valid Popup action: {:?}",
            config.validate_all()
        );
    }
    // A Hold uses the Desktop list, because holds only act on the Desktop.
    assert_eq!(
        picker_groups(&Situation::Hold("x".into())),
        picker_groups(&Situation::Desktop)
    );
}

#[test]
fn add_seeds_are_valid_and_never_placeholders() {
    let model = default_model();
    // Every offered hold input seeds a valid Hold.
    for (code, _) in hold_input_options(&model) {
        let (name, layer) = new_hold_seed(&model, code).unwrap();
        assert!(!name.is_empty());
        let mut seeded = model.clone();
        seeded["gamepad"]["navi"]["layers"][&name] = layer;
        let config = Config::from_json_value(&seeded, std::path::Path::new("."))
            .expect("hold seed is valid");
        assert!(config.validate_all().is_empty());
        for value in config.gamepad.navi.layers[&name].hold.iter() {
            assert!(!value.trim().is_empty());
            assert_ne!(value, "Choose action");
        }
    }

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
    assert_ne!(set, combo_codes(&model["gamepad"]["mode"]["toggle"]));
}

#[test]
fn new_hold_rejects_an_identical_single_input_hold() {
    let mut model = default_model();
    model["gamepad"]["navi"]["layers"]["one"] =
        json!({"hold": ["BTN_TL"], "hold_axes": [], "bindings": {}});
    assert!(new_hold_seed(&model, "BTN_TL").is_none());
    assert!(new_hold_seed(&model, "BTN_START").is_some());
}

#[test]
fn reset_replaces_all_binding_maps_holds_and_combos() {
    let mut model = json!({
        "gamepad": {
            "buttons": {"BTN_NORTH": "confirm"},
            "open_combo": ["BTN_SELECT", "BTN_START"],
            "mode": {"toggle": ["BTN_SELECT", "BTN_MODE"]},
            "navi": {
                "bindings": {"BTN_NORTH": "pointer.middle"},
                "layers": {"custom": {"hold": ["BTN_MODE"], "bindings": {}}}
            }
        }
    });
    reset_bindings_model(&mut model);
    let defaults = niri_xmb::config::GamepadConfig::default();
    assert_eq!(
        get_path(&model, "gamepad.buttons"),
        serde_json::to_value(defaults.buttons).ok().as_ref()
    );
    assert_eq!(
        get_path(&model, "gamepad.navi.bindings"),
        serde_json::to_value(defaults.navi.bindings).ok().as_ref()
    );
    assert_eq!(
        get_path(&model, "gamepad.navi.layers"),
        serde_json::to_value(defaults.navi.layers).ok().as_ref()
    );
    assert_eq!(
        get_path(&model, "gamepad.open_combo"),
        Some(&json!(defaults.open_combo))
    );
    assert_eq!(
        get_path(&model, "gamepad.mode.toggle"),
        Some(&json!(defaults.mode.toggle))
    );
    assert_eq!(
        get_path(&model, "gamepad.navi.bindings.BTN_NORTH"),
        Some(&json!("xmb.open"))
    );
    assert!(
        default_changes(Template::Xbox, &model).is_empty(),
        "resetting must land exactly on the defaults"
    );
}

#[test]
fn migration_on_load_is_one_undo_step() {
    use crate::{Section, StudioApp};
    use egui_kittest::Harness;
    let niri =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/niri-xmb");
    if !niri.is_file() {
        eprintln!("skipping headless studio test: build target/debug/niri-xmb first");
        return;
    }
    let fixture = std::path::PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../niri-xmb/tests/fixtures/owner-gamepad.toml"
    ));
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/niri-xmb-studio-migration-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.toml");
    std::fs::copy(&fixture, &config_path).unwrap();
    let mut harness = Harness::builder()
        .with_size([1200.0, 800.0])
        .wgpu()
        .build_eframe(|cc| StudioApp::new(cc, config_path.clone(), niri));
    harness.step();
    {
        let app = harness.state_mut();
        app.section = Section::Controller;
        assert_eq!(app.migration_notes.len(), 3, "{:#?}", app.migration_notes);
        assert_eq!(app.history_undo.len(), 1);
        assert_eq!(
            app.model["gamepad"]["buttons"]["BTN_NORTH"],
            json!("confirm")
        );
        assert_eq!(app.loaded["gamepad"]["buttons"]["BTN_NORTH"], json!("open"));
        assert_eq!(
            app.loaded["gamepad"]["navi"]["layers"]["monitor"]["hold_axes"]
                .as_array()
                .map(Vec::len),
            Some(2)
        );
        // Undo returns to the exact on-disk model in one step.
        app.undo();
        assert_eq!(app.model["gamepad"], app.loaded["gamepad"]);
        assert!(app.patch().is_empty());
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dropdown_hover_code_round_trips_through_egui_data() {
    // The drawing still reads hover state through the page helpers.
    let ctx = egui::Context::default();
    assert_eq!(crate::bindings::hovered_code(&ctx), None);
    set_hover_code(&ctx, "BTN_SOUTH");
    assert_eq!(hovered_code(&ctx).as_deref(), Some("BTN_SOUTH"));
    clear_hover_code(&ctx);
    assert_eq!(hovered_code(&ctx), None);
}
