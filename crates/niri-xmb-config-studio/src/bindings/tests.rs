use super::diff::{ChangeKind, default_changes, reset_bindings_model, revert_change};
use super::*;
use crate::controller::ControllerTab;
use crate::focus::{FocusPosition, FocusRegion};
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
    let niri =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/niri-xmb");
    if !niri.is_file() {
        eprintln!("skipping headless studio test: build target/debug/niri-xmb first");
        return None;
    }
    let mut harness = Harness::builder()
        .with_size(size)
        .wgpu()
        .build_eframe(|cc| StudioApp::new(cc, config.as_ref().to_path_buf(), niri));
    harness.step();
    Some(harness)
}

fn open_bindings(harness: &mut Harness<StudioApp>) {
    let app = harness.state_mut();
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
        .chain(["xmb.open"])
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
    // DS4 labels name the position; the shape names stay in tooltips.
    assert_eq!(button_face_label(Template::Ds4, "BTN_SOUTH"), "Face bottom");
    assert_eq!(button_face_label(Template::Ds4, "BTN_EAST"), "Face right");
    assert_eq!(button_face_label(Template::Ds4, "BTN_WEST"), "Face left");
    assert_eq!(button_face_label(Template::Ds4, "BTN_NORTH"), "Face top");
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

    // LB is a hold input in the default config: the callout keeps the tap
    // action visible, and the modifier tag names the pages it opens.
    let lb = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_TL");
    assert_eq!(lb.main, "Back mouse button");
    assert_eq!(
        links::modifier_page_names(&model, Template::Xbox, false, "BTN_TL"),
        ["L", "Hold LB"]
    );

    // Trigger buttons share their axis with the Hold, so the pedal is a
    // modifier too and the mode-toggle detail reaches Guide.
    let lt = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_TL2");
    assert_eq!(lt.main, "Brake");
    assert_eq!(
        links::modifier_page_names(&model, Template::Xbox, false, "BTN_TL2"),
        ["Hold LT + RT"]
    );
    assert!(
        links::modifier_page_names(&model, Template::Xbox, false, "BTN_SOUTH").is_empty(),
        "a face button opens no page"
    );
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
fn shoulder_set_tabs_default_to_sets_with_bindings() {
    let mut model = default_model();
    let sets = |model: &Value, show_all: bool| {
        visible_situations(model, show_all)
            .into_iter()
            .filter_map(|situation| match situation {
                Situation::Set(set) => Some(set),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    // L and R always show; the double-tap and ordered sets start hidden while
    // their maps are empty.
    assert_eq!(sets(&model, false), vec![XhbSet::L, XhbSet::R]);
    assert_eq!(sets(&model, true), XhbSet::ALL.to_vec());

    // A binding makes its set tab visible without the preference.
    model["gamepad"]["navi"]["xhb"]["ll"] = json!({"BTN_SOUTH": "key.q"});
    assert_eq!(sets(&model, false), vec![XhbSet::L, XhbSet::R, XhbSet::Ll]);

    // Legacy Hold tabs keep their unconditional place after the sets.
    model["gamepad"]["navi"]["layers"]["custom"] = json!({"hold": ["BTN_START"], "bindings": {}});
    let visible = visible_situations(&model, false);
    assert!(visible.contains(&Situation::Hold("custom".into())));
    assert_eq!(&visible[..2], &[Situation::Desktop, Situation::Popup]);
    let first_hold = visible
        .iter()
        .position(|situation| matches!(situation, Situation::Hold(_)))
        .unwrap();
    assert!(visible[..first_hold].iter().all(|situation| matches!(
        situation,
        Situation::Desktop | Situation::Popup | Situation::Set(_)
    )));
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
    // The studio table parses with the same action map as Base.
    assert_eq!(
        picker_groups(&Situation::Studio),
        picker_groups(&Situation::Desktop)
    );
}

#[test]
fn studio_tab_comes_last_and_edits_its_own_table() {
    let model = default_model();
    let visible = visible_situations(&model, false);
    assert_eq!(visible.last(), Some(&Situation::Studio));
    assert_eq!(
        Situation::Studio.binding_path("BTN_SOUTH"),
        "gamepad.navi.studio.bindings.BTN_SOUTH"
    );
    assert_eq!(removal_label(&Situation::Studio), "Use Base");
    assert_eq!(default_removal_label(&Situation::Studio), "Default: Base");
}

#[test]
fn studio_default_choice_writes_the_builtin_key_or_removes() {
    let mut model = default_model();
    // A code with a built-in key gets that key written explicitly, so the
    // surrounding sparse table keeps inheriting Base.
    apply_picker_choice(
        &mut model,
        &Situation::Studio,
        "BTN_SOUTH",
        PickerChoice::Default,
    );
    assert_eq!(
        model["gamepad"]["navi"]["studio"]["bindings"]["BTN_SOUTH"],
        json!("key.enter")
    );
    // A code without one is removed and inherits Base.
    model["gamepad"]["navi"]["studio"]["bindings"]["BTN_TL2"] = json!("key.q");
    apply_picker_choice(
        &mut model,
        &Situation::Studio,
        "BTN_TL2",
        PickerChoice::Default,
    );
    assert!(
        model["gamepad"]["navi"]["studio"]["bindings"]
            .get("BTN_TL2")
            .is_none()
    );
}

#[test]
fn studio_changes_diff_and_revert_through_the_defaults_panel() {
    let mut model = default_model();
    model["gamepad"]["navi"]["studio"]["bindings"]["BTN_SOUTH"] = json!("key.space");
    let changes = default_changes(Template::Xbox, &model);
    let change = changes
        .iter()
        .find(|change| change.kind == ChangeKind::Studio)
        .expect("studio edit lists as a change");
    assert_eq!(change.label, "A · In the studio");
    assert_eq!(change.current, "Space");
    assert_eq!(change.default, "Enter");
    revert_change(&mut model, change);
    assert_eq!(
        model["gamepad"]["navi"]["studio"]["bindings"]["BTN_SOUTH"],
        json!("key.enter")
    );
    assert!(
        default_changes(Template::Xbox, &model)
            .iter()
            .all(|change| change.kind != ChangeKind::Studio)
    );
}

#[test]
fn reset_all_drops_the_studio_table_back_to_builtins() {
    let mut model = default_model();
    model["gamepad"]["navi"]["studio"]["bindings"]["BTN_SOUTH"] = json!("key.space");
    reset_bindings_model(&mut model);
    assert!(model["gamepad"]["navi"]["studio"].is_null());
    assert!(
        default_changes(Template::Xbox, &model)
            .iter()
            .all(|change| change.kind != ChangeKind::Studio)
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
    assert_ne!(set, codes(&model["gamepad"]["mode"]["toggle"]));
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
                "layers": {"custom": {"hold": ["BTN_MODE"], "bindings": {}}},
                "xhb": {
                    "enabled": false,
                    "double_tap_ms": 310,
                    "overlay": false,
                    "overlay_always": true,
                    "ll": {"BTN_SOUTH": "key.q"}
                }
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
    // Reset clears the six set maps but keeps the shoulder-set settings.
    for set in XhbSet::ALL {
        assert_eq!(
            get_path(&model, &format!("gamepad.navi.xhb.{}", set.key())),
            Some(&json!({})),
            "{} set map",
            set.label()
        );
    }
    assert_eq!(model["gamepad"]["navi"]["xhb"]["enabled"], json!(false));
    assert_eq!(model["gamepad"]["navi"]["xhb"]["double_tap_ms"], json!(310));
    assert_eq!(model["gamepad"]["navi"]["xhb"]["overlay"], json!(false));
    assert_eq!(
        model["gamepad"]["navi"]["xhb"]["overlay_always"],
        json!(true)
    );
    assert!(
        default_changes(Template::Xbox, &model).is_empty(),
        "resetting must land exactly on the default bindings"
    );
}

#[test]
fn migration_on_load_is_one_undo_step() {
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
    let Some(mut harness) = studio_harness([1200.0, 800.0], &config_path) else {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    };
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

    state.open_dock_code("BTN_SOUTH", Situation::Set(XhbSet::Ll));
    state.retarget_dock("BTN_DPAD_UP", &Situation::Set(XhbSet::R));
    assert!(matches!(
        state.dock_target(),
        Some(DockTarget::Button { code, situation })
            if code == "BTN_DPAD_UP" && *situation == Situation::Set(XhbSet::R)
    ));
}

#[test]
fn removal_choices_name_the_actual_fallback() {
    assert_eq!(removal_label(&Situation::Desktop), "Nothing");
    assert_eq!(removal_label(&Situation::Popup), "Nothing");
    assert_eq!(removal_label(&Situation::Set(XhbSet::L)), "Use Hold / Base");
    assert_eq!(
        removal_label(&Situation::Hold("workspace".into())),
        "Use Base"
    );
    assert_eq!(
        default_removal_label(&Situation::Desktop),
        "Default: nothing"
    );
    assert_eq!(
        default_removal_label(&Situation::Set(XhbSet::L)),
        "Default: Hold / Base"
    );
    assert_eq!(
        default_removal_label(&Situation::Hold("workspace".into())),
        "Default: Base"
    );
}

#[test]
fn set_and_hold_fallbacks_resolve_to_the_real_action() {
    let model = default_model();
    let set = Situation::Set(XhbSet::L);
    assert_eq!(
        fallback_text(&model, Template::Xbox, &set, "BTN_DPAD_UP"),
        Some(("Previous window".to_string(), "Hold LB".to_string()))
    );
    assert_eq!(
        fallback_text(&model, Template::Xbox, &set, "BTN_NORTH"),
        Some(("Open popup".to_string(), "Base".to_string()))
    );
    assert_eq!(
        fallback_text(
            &model,
            Template::Xbox,
            &Situation::Hold("workspace".into()),
            "BTN_SOUTH"
        ),
        Some(("Left click".to_string(), "Base".to_string()))
    );
}

#[test]
fn inspector_lists_set_overrides_beside_holds() {
    let mut model = default_model();
    model["gamepad"]["navi"]["xhb"]["ll"]["BTN_SOUTH"] = json!("key.q");
    let parts = inspector_parts(&model, Template::Xbox, "BTN_SOUTH");
    assert!(
        parts.iter().any(|part| part == "Desktop: Left click"),
        "{parts:?}"
    );
    assert!(
        parts.iter().any(|part| part == "Popup open: Activate"),
        "{parts:?}"
    );
    assert!(parts.iter().any(|part| part == "LL: Q"), "{parts:?}");
    assert!(
        parts
            .iter()
            .any(|part| part == "Hold LB: Left click (Desktop)"),
        "{parts:?}"
    );
}

#[test]
fn compact_cross_labels_use_inherited_actions_once() {
    let mut model = default_model();
    model["gamepad"]["navi"]["bindings"]["BTN_DPAD_UP"] = json!("niri.focus-workspace-prev");
    model["gamepad"]["navi"]["bindings"]["BTN_DPAD_DOWN"] =
        json!("niri.move-window-workspace-next");
    // Without a legacy Hold the set cells inherit Base.
    model["gamepad"]["navi"]["layers"] = json!({});
    let situation = Situation::Set(XhbSet::Ll);
    let view = dpad_view(Template::Xbox, &model, &situation);
    assert_eq!(view.cells[0].action, "Prev workspace");
    assert_eq!(view.cells[3].action, "Window to next ws");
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

    // Restore the default assignment for the popup check.
    model["gamepad"]["navi"]["pointer"]["stick"] = json!("left");
    model["gamepad"]["navi"]["pointer"]["scroll_stick"] = json!("right");
    let popup = Situation::Popup;
    let right = stick_roles(&model, &popup, false);
    assert_eq!(right.main, "Scroll inactive");
    assert_eq!(right.detail, "Inactive while popup is open");
    assert!(right.tooltip.contains("popup"), "{}", right.tooltip);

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
            assert!(
                cell.tooltip.contains(cell.code),
                "{} tooltip {}",
                template.label(),
                cell.tooltip
            );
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
    assert!(flat.contains(&"xmb.open"));
    for (_, items) in &desktop {
        for (action, label) in items {
            assert!(!label.is_empty(), "{action} has no label");
            assert_ne!(label, action, "{action} must have a plain-language label");
        }
    }

    let popup = dock_columns(&Situation::Popup);
    assert_eq!(
        popup.iter().map(|(title, _)| *title).collect::<Vec<_>>(),
        ["Move selection", "Output", "Activate", "Close"]
    );
    let flat = popup
        .iter()
        .flat_map(|(_, items)| items.iter().map(|(action, _)| *action))
        .collect::<Vec<_>>();
    assert_eq!(flat, XMB_ACTIONS);
    assert!(!flat.contains(&"open"));

    assert_eq!(
        dock_columns(&Situation::Hold("x".into()))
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
        Some("gamepad.mode.toggle must differ from gamepad.open_combo")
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

    // Hold editor for a D-pad cell: the Hold header row (label + Delete
    // Hold) shifts the page down, so the box and rows keep their size but
    // not their position.
    harness.state_mut().buttons.situation = Situation::Hold("monitor".into());
    harness
        .state_mut()
        .buttons
        .open_dock_code("BTN_DPAD_UP", Situation::Hold("monitor".into()));
    harness.step();
    let hold = page_rects(&harness.ctx);
    assert_eq!(
        empty.dock.map(|rect| rect.size()),
        hold.dock.map(|rect| rect.size())
    );
    assert_eq!(empty.callouts.len(), hold.callouts.len());
    for ((_, before), (_, after)) in empty.callouts.iter().zip(hold.callouts.iter()) {
        assert_eq!(before.size(), after.size());
    }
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
    for action in ["xmb.open", "niri.focus-workspace-prev"] {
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
    // Popup actions are chips too, not full-column bars.
    harness.state_mut().buttons.situation = Situation::Popup;
    harness
        .state_mut()
        .buttons
        .open_dock_code("BTN_SOUTH", Situation::Popup);
    harness.step();
    let rects = page_rects(&harness.ctx);
    for action in [
        "up", "down", "left", "right", "back", "tab", "confirm", "close",
    ] {
        let rect = rects
            .picks
            .iter()
            .find(|(name, _)| name == &format!("dock:{action}"))
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("{action} has no popup rect"));
        assert!(
            rect.width() <= 130.0,
            "{action} popup chip stretched to {rect:?}"
        );
        assert_eq!(rect.height(), 22.0, "{action} popup chip height");
    }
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
/// items. Ignored by default (headless, slow); run explicitly.
#[test]
#[ignore = "headless drag-and-drop probe; run explicitly"]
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
    let open_popup_chip = page_center(&rects, "dock:xmb.open");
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

    harness
        .render()
        .expect("render")
        .save(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/dnd-before.png"
        ))
        .expect("save render");
    // Action chip -> callout row. The mid-drag frame proves the ghost is
    // painted and leaves the evidence render.
    drag_with(&mut harness, open_popup_chip, lt, |harness| {
        let preview = drag_chip_state(&harness.ctx).expect("drag preview mid-drag");
        assert_eq!(preview.label, "Open popup");
        harness
            .render()
            .expect("render")
            .save(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../target/dnd-mid-drag.png"
            ))
            .expect("save mid-drag render");
    });
    assert_eq!(binding(&harness, "BTN_TL2").as_deref(), Some("xmb.open"));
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
    harness
        .render()
        .expect("render")
        .save(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/dnd-actions-onto-buttons.png"
        ))
        .expect("save render");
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
    harness
        .render()
        .expect("render")
        .save(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/dnd-buttons-onto-actions.png"
        ))
        .expect("save render");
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
        ("L stick", "R stick"),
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
    let (dpad, face) = (find("D-pad"), find("Face buttons"));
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
    let legacy = model["gamepad"]["navi"]["layers"].clone();
    for set in XhbSet::ALL {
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
        assert!(view.accent && view.changed);
        let change = default_changes(Template::Xbox, &model)
            .into_iter()
            .find(|change| change.kind == ChangeKind::Set(set))
            .unwrap();
        revert_change(&mut model, &change);
        assert!(current_action(&model, &situation, "BTN_SOUTH").is_none());
        assert!(callout_view(Template::Xbox, &model, &situation, "BTN_SOUTH").dimmed);
    }
    assert_eq!(model["gamepad"]["navi"]["bindings"], base);
    assert_eq!(model["gamepad"]["navi"]["layers"], legacy);
    for bad in [json!(149), json!(501), json!("oops"), json!("501")] {
        model["gamepad"]["navi"]["xhb"]["double_tap_ms"] = bad;
        let errors = crate::validation::field_errors(&model);
        assert!(
            errors
                .iter()
                .any(|error| error.path == "gamepad.navi.xhb.double_tap_ms"),
            "{errors:?}"
        );
    }
    // Reset keeps the shoulder-set settings, so repair the invalid value first
    // and prove it survives along with a cleared set map.
    model["gamepad"]["navi"]["xhb"]["double_tap_ms"] = json!(310);
    model["gamepad"]["navi"]["xhb"]["ll"] = json!({"BTN_SOUTH": "key.q"});
    reset_bindings_model(&mut model);
    assert_eq!(model["gamepad"]["navi"]["xhb"]["double_tap_ms"], json!(310));
    assert_eq!(model["gamepad"]["navi"]["xhb"]["ll"], json!({}));
    assert!(crate::validation::field_errors(&model).is_empty());
}

#[test]
#[ignore = "headless set drag-and-drop probe; run explicitly"]
fn drag_and_drop_assigns_in_set_view() {
    let Some(mut harness) = studio_harness([1440.0, 1060.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    // LL is empty at first, so its tab is hidden by default. The probe edits
    // an empty set directly and turns on Show all sets to keep that tab
    // reachable, matching the real UI path.
    harness.state_mut().buttons.show_all_sets = true;
    let situation = Situation::Set(XhbSet::Ll);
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
    // The paired, inactive side is a real drop target for its own set.
    let ll = harness.state().model["gamepad"]["navi"]["xhb"]["ll"].clone();
    drag(&mut harness, mouse_left, cell("xhb:r:BTN_NORTH"));
    assert_eq!(
        current_action(
            &harness.state().model,
            &Situation::Set(XhbSet::R),
            "BTN_NORTH"
        )
        .as_deref(),
        Some("pointer.left")
    );
    assert_eq!(harness.state().model["gamepad"]["navi"]["xhb"]["ll"], ll);
    assert_eq!(harness.state().model["gamepad"]["navi"]["bindings"], before);
    assert_eq!(harness.state().buttons.situation, Situation::Set(XhbSet::R));
    assert!(matches!(
        harness.state().buttons.dock_target(),
        Some(DockTarget::Button { code, situation })
            if code == "BTN_NORTH" && *situation == Situation::Set(XhbSet::R)
    ));
    // A grid-to-grid drop copies the RESOLVED action, including an inherited
    // Base binding. The dock follows the destination set.
    harness.state_mut().buttons.situation = Situation::Set(XhbSet::Ll);
    harness.step();
    let rects = page_rects(&harness.ctx);
    let inherited_source = page_center(&rects, "xhb:ll:BTN_DPAD_UP");
    let inherited_target = page_center(&rects, "xhb:r:BTN_DPAD_UP");
    assert!(
        current_action(
            &harness.state().model,
            &Situation::Set(XhbSet::Ll),
            "BTN_DPAD_UP"
        )
        .is_none(),
        "the source slot is inherited, not explicit"
    );
    let expected = resolved_set_action(&harness.state().model, XhbSet::Ll, "BTN_DPAD_UP")
        .expect("the inherited slot resolves to an action");
    drag(&mut harness, inherited_source, inherited_target);
    assert_eq!(
        current_action(
            &harness.state().model,
            &Situation::Set(XhbSet::R),
            "BTN_DPAD_UP"
        )
        .as_deref(),
        Some(expected.as_str()),
        "the resolved inherited action is copied, not skipped"
    );
    assert_eq!(harness.state().model["gamepad"]["navi"]["bindings"], before);
    assert!(matches!(
        harness.state().buttons.dock_target(),
        Some(DockTarget::Button { code, situation })
            if code == "BTN_DPAD_UP" && *situation == Situation::Set(XhbSet::R)
    ));

    // Starting a grid drag keeps filtered action targets stable.
    harness.state_mut().buttons.search = "key.w".into();
    harness.step();
    let source = page_rects(&harness.ctx)
        .callouts
        .iter()
        .find(|(name, _)| name == "xhb:r:BTN_NORTH")
        .unwrap()
        .1
        .center();
    drag(&mut harness, source, egui::pos2(40., 40.));
    assert_eq!(harness.state().buttons.search, "key.w");
    harness.state_mut().buttons.search.clear();
    harness.step();
    harness
        .render()
        .expect("render")
        .save(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/dnd-set-ll.png"
        ))
        .expect("save render");
}

#[test]
fn set_edits_save_reload_and_remove_without_changing_legacy_tables() {
    use crate::model::{apply_patch, compute_patch};
    let source = "# keep comment\n[gamepad.navi.layers.custom]\nhold = [\"BTN_TL\"]\n[gamepad.navi.layers.custom.bindings]\nBTN_SOUTH = \"key.q\"\n";
    let config = Config::from_toml_str(source, std::path::Path::new(".")).unwrap();
    let before = serde_json::to_value(&config).unwrap();
    let mut edited = before.clone();
    for set in XhbSet::ALL {
        apply_picker_choice(
            &mut edited,
            &Situation::Set(set),
            "BTN_SOUTH",
            PickerChoice::Action("key.w".into()),
        );
    }
    edited["gamepad"]["navi"]["xhb"]["double_tap_ms"] = json!(310);
    let saved = apply_patch(source, &compute_patch(&before, &edited).to_json()).unwrap();
    assert!(saved.starts_with("# keep comment"));
    let reloaded = Config::from_toml_str(&saved, std::path::Path::new(".")).unwrap();
    assert_eq!(reloaded.gamepad.navi.layers, config.gamepad.navi.layers);
    assert_eq!(reloaded.gamepad.navi.bindings, config.gamepad.navi.bindings);
    assert_eq!(reloaded.gamepad.navi.xhb.double_tap_ms, 310);
    for set in XhbSet::ALL {
        assert_eq!(
            reloaded
                .gamepad
                .navi
                .xhb
                .bindings(set)
                .get("BTN_SOUTH")
                .map(String::as_str),
            Some("key.w")
        );
        apply_picker_choice(
            &mut edited,
            &Situation::Set(set),
            "BTN_SOUTH",
            PickerChoice::Nothing,
        );
    }
    let cleared = apply_patch(
        &saved,
        &compute_patch(&serde_json::to_value(&reloaded).unwrap(), &edited).to_json(),
    )
    .unwrap();
    let reloaded = Config::from_toml_str(&cleared, std::path::Path::new(".")).unwrap();
    assert!(
        XhbSet::ALL
            .into_iter()
            .all(|set| reloaded.gamepad.navi.xhb.bindings(set).is_empty())
    );
}

/// The Base page must not scroll in a window with room for it. A window of
/// 1440pt by 1100pt stands for a large display; the dock then takes its full
/// height. The page above the dock plus the smallest dock must also fit the
/// height of a 1080p display, so a window that size does not scroll either.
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
    let model = default_model();
    assert_eq!(
        links::page_modifiers(&model, &Situation::Set(XhbSet::L)),
        ["BTN_TL"]
    );
    assert_eq!(
        links::page_modifiers(&model, &Situation::Set(XhbSet::Rr)),
        ["BTN_TR"]
    );
    assert_eq!(
        links::page_modifiers(&model, &Situation::Set(XhbSet::LThenR)),
        ["BTN_TL", "BTN_TR"]
    );
    assert!(links::page_modifiers(&model, &Situation::Desktop).is_empty());
    assert!(links::page_modifiers(&model, &Situation::Popup).is_empty());
    // A legacy Hold names its own inputs; the default pedal Hold is held by
    // both triggers.
    let pedals = hold_names(&model)
        .into_iter()
        .map(Situation::Hold)
        .find(|situation| {
            let modifiers = links::page_modifiers(&model, situation);
            modifiers.contains(&"BTN_TL2") && modifiers.contains(&"BTN_TR2")
        });
    assert!(pedals.is_some(), "the trigger Hold lists both triggers");
    // Every modifier button has its own colour.
    let colors = ["BTN_TL", "BTN_TR", "BTN_TL2", "BTN_TR2"].map(links::modifier_color);
    for (index, color) in colors.iter().enumerate() {
        assert!(
            !colors[index + 1..].contains(color),
            "colour {index} repeats"
        );
    }
    // Tabs carry one colour bar per modifier of their page.
    let app_marks = |situation: &Situation| {
        links::page_modifiers(&model, situation)
            .into_iter()
            .map(links::modifier_color)
            .count()
    };
    assert_eq!(app_marks(&Situation::Set(XhbSet::RThenL)), 2);
}

#[test]
fn modifier_tags_sit_on_the_far_side_and_lines_follow_the_toggle() {
    let Some(mut harness) = studio_harness([1440.0, 1100.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.step();
    let tag = |harness: &Harness<StudioApp>, code: &str| {
        crate::widgets::pod_geometry(&harness.ctx, code).unwrap_or_else(|| panic!("{code} pod"))
    };
    // Left column: the face chip faces the drawing on the right, the tag
    // sits left of the function box. The right column mirrors it.
    let lb = tag(&harness, "BTN_TL");
    let lb_tag = lb.tag.expect("LB opens pages, so its row carries a tag");
    assert!(
        lb_tag.right() < lb.face.left(),
        "{lb_tag:?} vs {:?}",
        lb.face
    );
    let rb = tag(&harness, "BTN_TR");
    let rb_tag = rb.tag.expect("RB opens pages, so its row carries a tag");
    assert!(
        rb_tag.left() > rb.face.right(),
        "{rb_tag:?} vs {:?}",
        rb.face
    );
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
    let (dpad, face) = (find("D-pad"), find("Face buttons"));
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
fn clicking_a_modifier_tag_shows_its_first_page() {
    let Some(mut harness) = studio_harness([1440.0, 1100.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.step();
    let tag = crate::widgets::pod_geometry(&harness.ctx, "BTN_TL")
        .and_then(|pod| pod.tag)
        .expect("LB carries a modifier tag");
    // The tag is apart from the function box: a visible gap separates them.
    let row = page_rects(&harness.ctx)
        .callouts
        .iter()
        .find(|(name, _)| name == "BTN_TL")
        .map(|(_, rect)| *rect)
        .expect("LB row");
    assert!(tag.right() < row.right(), "the tag sits inside the row");
    assert_eq!(harness.state().buttons.situation, Situation::Desktop);
    click(&mut harness, tag.center());
    harness.step();
    assert_eq!(harness.state().buttons.situation, Situation::Set(XhbSet::L));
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
fn changed_dot_sits_on_the_function_box_and_is_explained() {
    let Some(mut harness) = studio_harness([1440.0, 1100.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    // Make LB differ from its default so its row carries the dot.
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
    assert!(view.changed);
    assert!(crate::widgets::changed_note().contains("differs from the default"));
}

#[test]
fn tab_arrows_enter_drive_situation_tabs() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    // Tab order is the nav rail, the controller tab strip, then the
    // situations; two Tabs pass through the first two regions.
    for _ in 0..3 {
        harness.key_press(egui::Key::Tab);
        harness.step();
    }
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Situations, 0))
    );
    harness.key_press(egui::Key::ArrowRight);
    harness.step();
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Situations, 1))
    );
    harness.key_press(egui::Key::Enter);
    harness.step();
    let app = harness.state();
    let tabs = visible_situations(&app.model, app.buttons.show_all_sets);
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
    harness.state_mut().buttons.adding_hold = true;
    harness.step();
    harness.key_press(egui::Key::Tab);
    harness.step();
    assert!(harness.state().focus.is_active());
    // First Esc closes the dock; the engine stays active.
    harness.key_press(egui::Key::Escape);
    harness.step();
    assert!(harness.state().buttons.dock.is_none());
    assert!(harness.state().buttons.adding_hold);
    assert!(harness.state().focus.is_active());
    // Second Esc cancels the Hold panel; third Esc leaves keyboard mode.
    harness.key_press(egui::Key::Escape);
    harness.step();
    assert!(!harness.state().buttons.adding_hold);
    assert!(harness.state().focus.is_active());
    harness.key_press(egui::Key::Escape);
    harness.step();
    assert!(!harness.state().focus.is_active());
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
fn arrows_walk_callouts_and_enter_toggles_the_dock() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    for _ in 0..4 {
        harness.key_press(egui::Key::Tab);
        harness.step();
    }
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Callouts, 0))
    );
    let order: Vec<String> = harness
        .state()
        .buttons
        .callout_rects
        .iter()
        .map(|(code, _)| code.clone())
        .collect();
    assert!(order.len() > 2, "the Buttons page lists callouts");
    harness.key_press(egui::Key::ArrowDown);
    harness.step();
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Callouts, 1))
    );
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_eq!(
        harness.state().buttons.dock_target(),
        Some(&DockTarget::Button {
            code: order[1].clone(),
            situation: Situation::Desktop,
        }),
        "Enter opens the dock for the focused callout, like a click"
    );
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert!(
        harness.state().buttons.dock_target().is_none(),
        "Enter again closes it, like a second click"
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
    // Esc clears native focus without touching the engine; the next Tab from
    // the void enters keyboard mode.
    harness.key_press(egui::Key::Escape);
    harness.step();
    assert!(!harness.state().native_focused);
    assert!(!harness.state().focus.is_active());
    harness.key_press(egui::Key::Tab);
    harness.step();
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::NavRail, 0))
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

/// Tab from the void into the dock region, then arrow down to `index`.
fn focus_dock_item(harness: &mut Harness<StudioApp>, index: usize) {
    for _ in 0..5 {
        harness.key_press(egui::Key::Tab);
        harness.step();
    }
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Dock, 0))
    );
    for _ in 0..index {
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
    }
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Dock, index))
    );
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

/// Tab from the void into the grid region, then arrow down to `index`.
/// Shoulder sets show the grid instead of callout rows, so it is fourth.
fn focus_grid_slot(harness: &mut Harness<StudioApp>, index: usize) {
    for _ in 0..4 {
        harness.key_press(egui::Key::Tab);
        harness.step();
    }
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Grid, 0))
    );
    for _ in 0..index {
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
    }
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Grid, index))
    );
}

#[test]
fn enter_on_grid_slot_opens_its_dock() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.state_mut().buttons.situation = Situation::Set(XhbSet::L);
    harness.step();
    let (set, code) = harness
        .state()
        .buttons
        .grid_items
        .first()
        .cloned()
        .map_or_else(
            || panic!("the L set shows grid slots"),
            |(set, code, _)| (set, code),
        );
    assert_eq!(set, Some(XhbSet::L));
    focus_grid_slot(&mut harness, 0);
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_eq!(
        harness.state().buttons.dock_target(),
        Some(&DockTarget::Button {
            code,
            situation: Situation::Set(XhbSet::L),
        }),
        "Enter edits the focused slot, like a click"
    );
}

#[test]
fn enter_on_other_side_slot_switches_situation() {
    let Some(mut harness) = studio_harness([1440.0, 1020.0], EXAMPLE_CONFIG) else {
        return;
    };
    open_bindings(&mut harness);
    harness.state_mut().buttons.situation = Situation::Set(XhbSet::L);
    harness.step();
    let second_panel = harness
        .state()
        .buttons
        .grid_items
        .iter()
        .position(|(set, _, _)| *set == Some(XhbSet::R))
        .expect("the R panel follows the L panel");
    focus_grid_slot(&mut harness, second_panel);
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_eq!(
        harness.state().buttons.situation,
        Situation::Set(XhbSet::R),
        "Enter on the other side selects it, like a click"
    );
    assert!(harness.state().buttons.dock_target().is_some());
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
    for _ in 0..4 {
        harness.key_press(egui::Key::Tab);
        harness.step();
    }
    for _ in 0..index {
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
    }
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Callouts, index))
    );
    harness.key_press(egui::Key::Enter);
    harness.step();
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
    assert_eq!(mode, "Focus");
    assert!(hints.contains(&("Tab".to_string(), "next".to_string())));
    assert!(hints.contains(&("Esc".to_string(), "release".to_string())));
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
    let (index, action) = items
        .iter()
        .enumerate()
        .find(|(_, (key, _))| key != "nothing" && key != "default")
        .map(|(index, (key, _))| (index, key.clone()))
        .expect("the filter leaves a scroll action");
    focus_dock_item(&mut harness, index);
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_eq!(
        harness.state().model["gamepad"]["navi"]["bindings"]["BTN_SOUTH"],
        serde_json::json!(action)
    );
}
