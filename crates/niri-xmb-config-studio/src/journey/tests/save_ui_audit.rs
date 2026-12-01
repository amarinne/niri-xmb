//! Wave 2 slice W5A regression tests: save/undo baseline sync, theme snapshot
//! conflict detection, partial-save recovery, missing-config initialization,
//! dirty-load confirmation & failed-load preservation, Hot Save slot/tip,
//! Theme banner removal, and action vs validation status labels.

use super::*;
use crate::ActionErrorKind;
use crate::focus::NodeKind;
use crate::style::{ERROR, OK, WARN};
use serde_json::json;
use std::fs;
use std::path::PathBuf;

fn audit_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/journey/audit-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("audit test dir");
    dir
}

/// Finding 1.1: when a save completes after the user undid or edited while the
/// save was in flight, `poll_save` unconditionally advances `loaded`, `sha256`,
/// `theme_style`, `theme_style_key`, `config_base_style`, and `takeover` to
/// the saved snapshot while keeping the in-flight undo/edit in `model` dirty
/// and re-arming Hot Save when enabled.
#[test]
fn save_undo_ack_advances_baseline_and_preserves_in_flight_undo() {
    let config = journey_config("audit_save_undo_ack");
    let mut harness = require_harness([1440.0, 920.0], config.clone());
    let initial_height = harness.state().model["popup"]["height"].clone();
    let initial_sha = harness.state().sha256.clone();
    assert!(!initial_sha.is_empty());

    // Edit popup.height -> 420 and record in undo history.
    {
        let app = harness.state_mut();
        app.hot_save = true;
        app.model["popup"]["height"] = json!(420);
        app.sync_history();
        assert!(app.dirty());
        assert_eq!(app.history_undo.len(), 1);
    }

    // Simulate a save in flight for model(height=420), then undo BEFORE ack.
    let saved_model;
    let generation;
    {
        let app = harness.state_mut();
        saved_model = app.model.clone();
        generation = app.save_generation.wrapping_add(1);
        app.save_generation = generation;
        app.save_in_flight = true;
        app.hot_save_pending = false;
        app.last_edit_at = None;

        // User presses Undo while save is still in flight.
        app.undo();
        assert_eq!(app.model["popup"]["height"], initial_height);
        assert_ne!(app.model, saved_model);
    }

    // Save worker finishes and reports the new disk content + sha256.
    let new_sha = "1111111111111111111111111111111111111111111111111111111111111111";
    let candidate = fs::read_to_string(&config)
        .unwrap()
        .replace("height = 370", "height = 420");
    {
        let app = harness.state_mut();
        app.save_tx
            .send(crate::SaveResult {
                generation,
                model: saved_model.clone(),
                result: json!({
                    "ok": true,
                    "saved": true,
                    "sha256": new_sha,
                    "candidate": candidate,
                }),
            })
            .expect("save channel open");
        app.poll_save();

        // Baseline advanced unconditionally to the saved model + sha256.
        assert_eq!(app.loaded, saved_model);
        assert_eq!(app.sha256, new_sha);
        // In-flight undo in `self.model` stayed intact and remains dirty.
        assert_eq!(app.model["popup"]["height"], initial_height);
        assert!(app.dirty());
        assert_eq!(app.patch().set.get("popup.height"), Some(&initial_height));
        // Hot save re-armed so the undone edit will flush cleanly next.
        assert!(app.hot_save_pending);
        assert!(app.last_edit_at.is_some());
    }
}

/// Finding 1.2: editing the active theme file on disk outside Studio must NOT
/// be silently absorbed by `refresh_theme_info()`, and saving a theme edit in
/// Studio must fail as a conflict instead of overwriting the external edit.
#[test]
fn external_theme_edit_is_caught_as_conflict_on_save() {
    let dir = audit_dir("external-theme-conflict");
    fs::create_dir_all(dir.join("themes")).unwrap();
    let config_path = dir.join("config.toml");
    let theme_path = dir.join("themes/t.toml");
    fs::write(
        &config_path,
        "theme = \"themes/t.toml\"\n[style]\nbackground = \"#FF000000\"\npanel_radius = 12.0\n",
    )
    .unwrap();
    fs::write(&theme_path, "[style]\nbackground = \"#FF111111\"\n").unwrap();

    let mut harness = require_harness([1440.0, 920.0], config_path.clone());
    let loaded_theme_sha = harness
        .state()
        .theme_file
        .as_ref()
        .expect("theme loaded")
        .sha256
        .clone();

    // External editor modifies the theme file on disk.
    let external = "[style]\nbackground = \"#FF223344\"\n# external edit\n";
    fs::write(&theme_path, external).unwrap();

    // Studio edits the theme-owned style key and runs validation frames.
    {
        let app = harness.state_mut();
        app.hot_save = false;
        app.model["style"]["background"] = json!("#FFAABBCC");
        app.sync_history();
    }
    harness.step();
    harness.step();

    // `theme_file.sha256` must still match the snapshot from load, not disk!
    assert_eq!(
        harness.state().theme_file.as_ref().unwrap().sha256,
        loaded_theme_sha
    );

    // Save must fail with a conflict and leave the external theme edit intact.
    harness.state_mut().save(false);
    poll_frames(&mut harness, 400, |harness| !harness.state().save_in_flight);
    assert_eq!(harness.state().error_kind, Some(ActionErrorKind::Save));
    assert!(
        harness.state().error.contains("changed on disk"),
        "expected theme conflict error, got: {}",
        harness.state().error
    );
    assert_eq!(fs::read_to_string(&theme_path).unwrap(), external);
    fs::remove_dir_all(&dir).ok();
}

/// Finding 1.12: after a partial save (theme written, config rename failed),
/// `poll_save` advances the saved theme baseline and hash so a retry patches
/// only `config.toml` without a spurious theme conflict.
#[test]
fn partial_save_advances_theme_baseline_so_retry_patches_only_config() {
    let dir = audit_dir("partial-save-retry");
    fs::create_dir_all(dir.join("themes")).unwrap();
    let config_path = dir.join("config.toml");
    let theme_path = dir.join("themes/t.toml");
    fs::write(
        &config_path,
        "theme = \"themes/t.toml\"\n[style]\nbackground = \"#FF000000\"\npanel_radius = 12.0\n",
    )
    .unwrap();
    fs::write(&theme_path, "[style]\nbackground = \"#FF111111\"\n").unwrap();

    let mut harness = require_harness([1440.0, 920.0], config_path.clone());
    {
        let app = harness.state_mut();
        app.hot_save = false;
        app.model["style"]["background"] = json!("#FFAABBCC");
        app.model["style"]["panel_radius"] = json!(20.0);
        app.sync_history();
        assert!(!app.theme_patch().is_empty());
        assert!(!app.patch().is_empty());
    }

    // Write the patched theme to disk and deliver a partial-save result as if
    // theme rename succeeded and config rename subsequently failed.
    let written_theme = "[style]\nbackground = \"#FFAABBCC\"\n";
    fs::write(&theme_path, written_theme).unwrap();
    let theme_sha = {
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(written_theme.as_bytes()))
    };
    {
        let app = harness.state_mut();
        let generation = app.save_generation.wrapping_add(1);
        app.save_generation = generation;
        app.save_in_flight = true;
        let model = app.model.clone();
        app.save_tx
            .send(crate::SaveResult {
                generation,
                model,
                result: json!({
                    "ok": false,
                    "error": "simulated config rename failure",
                    "theme_saved": true,
                    "theme_sha256": theme_sha,
                    "theme": {
                        "path": theme_path.display().to_string(),
                        "sha256": theme_sha,
                        "keys": ["background"],
                        "style": {"background": "#FFAABBCC"},
                    }
                }),
            })
            .expect("save channel open");
        app.poll_save();

        assert_eq!(app.error_kind, Some(ActionErrorKind::Save));
        assert_eq!(app.theme_file.as_ref().unwrap().sha256, theme_sha);
        assert!(
            app.theme_patch().is_empty(),
            "already-written theme key must no longer be pending: {:?}",
            app.theme_patch()
        );
        assert_eq!(
            app.patch().set.get("style.panel_radius"),
            Some(&json!(20.0))
        );
        assert!(
            app.save_payload().get("theme").is_none(),
            "retry payload must only patch config.toml"
        );
    }

    // Retrying save now succeeds and writes config.toml cleanly.
    harness.state_mut().save(false);
    poll_frames(&mut harness, 400, |harness| !harness.state().save_in_flight);
    assert!(
        harness.state().error.is_empty(),
        "retry should succeed cleanly: {}",
        harness.state().error
    );
    assert!(!harness.state().dirty());
    assert!(
        fs::read_to_string(&config_path)
            .unwrap()
            .contains("panel_radius = 20.0")
    );
    fs::remove_dir_all(&dir).ok();
}

/// Finding 2.2: opening Studio on a missing config shows a clean empty state
/// with a keyboard-focusable "Initialize Config" button that loads defaults
/// into memory as a dirty draft and writes to disk only on Save.
#[test]
fn missing_config_initializes_dirty_draft_and_writes_only_on_save() {
    let dir = audit_dir("missing-init-ui");
    let target = dir.join("nested/config.toml");
    assert!(!target.exists());

    let mut harness = require_harness([1440.0, 920.0], target.clone());
    assert_eq!(harness.state().model, serde_json::Value::Null);
    assert!(harness.state().config_missing);
    assert!(harness.state().error.is_empty());

    // Navigate to "Initialize Config" by verbs and confirm.
    let init = node_labelled(&harness, "Initialize Config", |node| {
        matches!(node.kind, NodeKind::Field(_))
    });
    goto(&mut harness, init);
    key(&mut harness, egui::Key::Enter);
    harness.step();

    assert!(
        !target.exists(),
        "Initialize Config must not write to disk before Save"
    );
    assert_ne!(harness.state().model, serde_json::Value::Null);
    assert!(harness.state().create_pending);
    assert!(harness.state().dirty());
    assert_eq!(
        harness.state().loaded_config_path,
        target.display().to_string()
    );

    // Edit a field before saving, then save without daemon restart.
    harness.state_mut().model["popup"]["height"] = json!(410);
    harness.state_mut().sync_history();
    harness.state_mut().save(false);
    poll_frames(&mut harness, 400, |harness| !harness.state().save_in_flight);

    assert!(
        harness.state().error.is_empty(),
        "initial save failed: {}",
        harness.state().error
    );
    assert!(!harness.state().create_pending);
    assert!(!harness.state().dirty());
    assert!(target.is_file());
    assert!(
        fs::read_to_string(&target)
            .unwrap()
            .contains("height = 410")
    );
    fs::remove_dir_all(&dir).ok();
}

/// Finding 2.4: failed Load preserves draft, undo/redo, and `loaded_config_path`;
/// dirty Load opens a confirmation prompt with "Keep Draft" (default) and
/// "Discard & Load" without shifting persistent chrome layout.
#[test]
fn dirty_load_confirmation_and_failed_load_preserve_draft() {
    let dir = audit_dir("dirty-load");
    let first = journey_config("audit_dirty_load_1");
    let second = dir.join("second.toml");
    let second_text = fs::read_to_string(&first)
        .unwrap()
        .replace("height = 370", "height = 460");
    fs::write(&second, &second_text).unwrap();
    let broken = dir.join("broken.toml");
    fs::write(&broken, "[[[ invalid toml\n").unwrap();

    let mut harness = require_harness([1440.0, 920.0], first.clone());
    let loaded_first = harness.state().loaded_config_path.clone();

    // Make two edits and undo one so both undo and redo stacks are populated.
    {
        let app = harness.state_mut();
        app.hot_save = false;
        app.model["popup"]["height"] = json!(415);
        app.sync_history();
        app.model["popup"]["height"] = json!(430);
        app.sync_history();
        app.undo();
        assert_eq!(app.model["popup"]["height"], json!(415));
        assert_eq!(app.history_undo.len(), 1);
        assert_eq!(app.history_redo.len(), 1);
        assert!(app.dirty());
    }
    harness.step();

    // Typing a new path in the command bar must NOT redirect active operations.
    {
        let app = harness.state_mut();
        app.config_path = broken.display().to_string();
        assert_eq!(app.active_config_path(), loaded_first);
        assert_eq!(app.save_payload()["path"], json!(loaded_first));
    }

    // Record persistent chrome rects before opening confirmation prompt.
    let toolbar_before = harness
        .state()
        .focus
        .nodes()
        .iter()
        .find(|n| matches!(n.kind, NodeKind::Chrome(crate::focus::Chrome::Toolbar)))
        .map(|n| n.rect);
    let actions_before = harness
        .state()
        .focus
        .nodes()
        .iter()
        .find(|n| matches!(n.kind, NodeKind::Chrome(crate::focus::Chrome::Actions)))
        .map(|n| n.rect);

    // Triggering Load while dirty opens the confirmation prompt on Keep Draft.
    harness.state_mut().request_load();
    harness.step();
    assert!(harness.state().load_confirm.is_some());
    assert_eq!(
        harness.state().load_confirm.as_ref().unwrap().selected,
        0,
        "Keep Draft must be the default focus"
    );

    let toolbar_during = harness
        .state()
        .focus
        .nodes()
        .iter()
        .find(|n| matches!(n.kind, NodeKind::Chrome(crate::focus::Chrome::Toolbar)))
        .map(|n| n.rect);
    let actions_during = harness
        .state()
        .focus
        .nodes()
        .iter()
        .find(|n| matches!(n.kind, NodeKind::Chrome(crate::focus::Chrome::Actions)))
        .map(|n| n.rect);
    assert_eq!(toolbar_before, toolbar_during);
    assert_eq!(actions_before, actions_during);

    // Confirming default choice ("Keep Draft") cancels and preserves everything.
    press_verb(&mut harness, Verb::Confirm);
    assert!(harness.state().load_confirm.is_none());
    assert_eq!(harness.state().model["popup"]["height"], json!(415));
    assert_eq!(harness.state().history_undo.len(), 1);
    assert_eq!(harness.state().history_redo.len(), 1);
    assert_eq!(harness.state().loaded_config_path, loaded_first);

    // Choosing "Discard & Load" against a broken file STILL preserves the draft!
    harness.state_mut().request_load();
    harness.step();
    press_verb(&mut harness, Verb::Right);
    assert_eq!(harness.state().load_confirm.as_ref().unwrap().selected, 1);
    press_verb(&mut harness, Verb::Confirm);
    assert!(harness.state().load_confirm.is_none());
    assert_eq!(harness.state().error_kind, Some(ActionErrorKind::Load));
    assert_eq!(harness.state().model["popup"]["height"], json!(415));
    assert_eq!(harness.state().history_undo.len(), 1);
    assert_eq!(harness.state().history_redo.len(), 1);
    assert_eq!(harness.state().loaded_config_path, loaded_first);
    assert!(harness.state().dirty());

    // Choosing "Discard & Load" against a valid file loads it cleanly.
    harness.state_mut().config_path = second.display().to_string();
    harness.state_mut().request_load();
    harness.step();
    press_verb(&mut harness, Verb::Right);
    press_verb(&mut harness, Verb::Confirm);
    assert!(harness.state().load_confirm.is_none());
    assert!(harness.state().error.is_empty());
    assert_eq!(harness.state().model["popup"]["height"], json!(460));
    assert_eq!(
        harness.state().loaded_config_path,
        second.display().to_string()
    );
    assert!(!harness.state().dirty());
    assert!(harness.state().history_undo.is_empty());
    assert!(harness.state().history_redo.is_empty());
    fs::remove_dir_all(&dir).ok();
}

/// Finding 2.7 & 2.11: Hot Save carries its Consequence tip, and `action_status`
/// reserves `"{n} to fix"` strictly for field validation errors while naming
/// Save, Restart, Load, and general action errors distinctly.
#[test]
fn action_status_distinguishes_validation_errors_from_action_errors_and_hot_save_tip() {
    let entry = crate::i18n::entry_for_path("ui.action.hot_save").expect("hot_save catalog entry");
    assert_eq!(
        entry.tip.map(|tip| (tip.reason, tip.text)),
        Some((
            crate::i18n::TipReason::Consequence,
            "Restarts daemon after each valid edit"
        ))
    );

    let config = journey_config("audit_action_status");
    let mut harness = require_harness([1440.0, 920.0], config);
    {
        let app = harness.state_mut();
        assert_eq!(app.action_status_display(), ("All saved".to_string(), OK));

        // Action errors when field_errors is empty show the action label, never "1 to fix".
        app.set_action_error(ActionErrorKind::Save, "disk full");
        assert_eq!(
            app.action_status_display(),
            ("Save failed".to_string(), ERROR)
        );
        app.set_action_error(ActionErrorKind::Restart, "daemon failed");
        assert_eq!(
            app.action_status_display(),
            ("Restart failed".to_string(), ERROR)
        );
        app.set_action_error(ActionErrorKind::Load, "bad toml");
        assert_eq!(
            app.action_status_display(),
            ("Load failed".to_string(), ERROR)
        );
        app.set_action_error(ActionErrorKind::Other, "unexpected");
        assert_eq!(
            app.action_status_display(),
            ("Action failed".to_string(), ERROR)
        );

        // Field validation errors strictly own "{n} to fix".
        app.field_errors.push(crate::validation::FieldError {
            path: "popup.height".to_string(),
            message: "invalid height".to_string(),
        });
        assert_eq!(app.action_status_display(), ("1 to fix".to_string(), ERROR));
        app.field_errors.push(crate::validation::FieldError {
            path: "popup.width".to_string(),
            message: "invalid width".to_string(),
        });
        assert_eq!(app.action_status_display(), ("2 to fix".to_string(), ERROR));

        // Clearing field errors and action errors returns to unsaved/all saved.
        app.field_errors.clear();
        app.clear_action_error();
        app.model["popup"]["height"] = json!(412);
        app.sync_history();
        assert_eq!(app.action_status_display(), ("1 unsaved".to_string(), WARN));
    }
}

fn press_shortcut(harness: &mut Harness<StudioApp>, modifiers: egui::Modifiers, key: egui::Key) {
    harness.input_mut().modifiers = modifiers;
    harness.input_mut().events.push(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    });
    harness.step();
    harness.input_mut().modifiers = egui::Modifiers::NONE;
    harness.step();
}

/// Ctrl+Z / Ctrl+Shift+Z clear cached numeric/color drafts so widgets show the
/// restored model immediately, and undoing back to the saved baseline disarms
/// Hot Save instead of running a no-op write and daemon restart.
#[test]
fn ctrl_z_and_ctrl_shift_z_clear_drafts_and_disarm_hot_save_when_clean() {
    let config = journey_config("audit_ctrl_z_drafts");
    let mut harness = require_harness([1440.0, 920.0], config);
    let initial_height = harness.state().model["popup"]["height"].clone();
    let initial_bg = harness.state().model["style"]["background"].clone();

    {
        let app = harness.state_mut();
        app.hot_save = true;
        app.model["popup"]["height"] = json!(444);
        app.numeric_text
            .insert("popup.height".to_string(), "444".to_string());
        app.model["style"]["background"] = json!("#FF223344");
        app.color_drafts.insert(
            "style.background".to_string(),
            ("#FF223344".to_string(), std::time::Instant::now()),
        );
        app.sync_history();
        assert!(app.dirty());
        assert!(app.hot_save_pending);
    }

    // Ctrl+Z restores the model, clears stale widget drafts, and disarms Hot Save
    // because the reverted model matches the saved baseline with no save in flight.
    press_shortcut(&mut harness, egui::Modifiers::CTRL, egui::Key::Z);
    {
        let app = harness.state();
        assert_eq!(app.model["popup"]["height"], initial_height);
        assert_eq!(app.model["style"]["background"], initial_bg);
        assert!(app.numeric_text.is_empty());
        assert!(app.color_drafts.is_empty());
        assert!(!app.dirty());
        assert!(!app.hot_save_pending);
        assert!(!app.save_in_flight);
    }

    // Ctrl+Shift+Z redoes the edit (previously broken by matches_logically(CTRL))
    // and arms Hot Save with the history settle window.
    press_shortcut(
        &mut harness,
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        egui::Key::Z,
    );
    {
        let app = harness.state();
        assert_eq!(app.model["popup"]["height"], json!(444));
        assert_eq!(app.model["style"]["background"], json!("#FF223344"));
        assert!(app.numeric_text.is_empty());
        assert!(app.dirty());
        assert!(app.hot_save_pending);
        assert_eq!(app.hot_save_settle(false), crate::HOT_SAVE_HISTORY_SETTLE);
    }
}

/// Multi-frame slider drags and multi-keystroke typing in a model text box each
/// coalesce into a single undo step; pressing Ctrl+Z while still focused inside
/// the text box reverts the whole edit and clears its cached text draft.
#[test]
fn slider_drag_and_focused_typing_coalesce_into_single_undo_steps() {
    let config = journey_config("audit_gesture_coalesce");
    let mut harness = require_harness([1440.0, 920.0], config);
    harness.state_mut().hot_save = false;
    let initial_height = harness.state().model["popup"]["height"].clone();

    // Simulate a multi-frame pointer drag mutating popup.height across frames.
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: egui::pos2(10.0, 10.0),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    for value in [380, 395, 410, 425] {
        harness.state_mut().model["popup"]["height"] = json!(value);
        harness.step();
        assert!(
            harness.state().history_undo.is_empty(),
            "mid-drag frame {value} must not split undo history"
        );
        assert!(harness.state().can_undo());
    }
    // Release pointer: commits exactly one undo entry for the entire drag.
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: egui::pos2(10.0, 10.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    harness.step();
    assert_eq!(harness.state().history_undo.len(), 1);
    assert_eq!(harness.state().model["popup"]["height"], json!(425));

    // One Ctrl+Z returns straight to the pre-drag value.
    press_shortcut(&mut harness, egui::Modifiers::CTRL, egui::Key::Z);
    assert_eq!(harness.state().model["popup"]["height"], initial_height);
    assert!(harness.state().history_undo.is_empty());

    // Focus a numeric field on Controller > Analog and type a multi-digit value.
    open_controller_tab(&mut harness, crate::controller::ControllerTab::Analog);
    let initial_speed = harness.state().model["gamepad"]["navi"]["pointer"]["speed"].clone();
    edit_stop(&mut harness, 5);
    retype_numeric_stop(&mut harness, 5, "1800");
    assert_eq!(
        harness.state().model["gamepad"]["navi"]["pointer"]["speed"],
        json!(1800.0)
    );
    // Still focused in the numeric box: Ctrl+Z reverts the typing edit and
    // clears numeric_text so the widget displays the restored value.
    press_shortcut(&mut harness, egui::Modifiers::CTRL, egui::Key::Z);
    assert_eq!(
        harness.state().model["gamepad"]["navi"]["pointer"]["speed"],
        initial_speed
    );
    assert!(harness.state().history_undo.is_empty());
    assert!(harness.state().numeric_text.is_empty());
    // Ctrl+Shift+Z restores the typed value.
    press_shortcut(
        &mut harness,
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        egui::Key::Z,
    );
    assert_eq!(
        harness.state().model["gamepad"]["navi"]["pointer"]["speed"],
        json!(1800.0)
    );
}

/// Pressing Ctrl+Z while typing in a local (non-model) text box such as the
/// keyboard search filter keeps Ctrl+Z inside the box instead of undoing a
/// config model change.
#[test]
fn ctrl_z_in_local_text_field_does_not_undo_config_model() {
    let config = journey_config("audit_local_text_ctrl_z");
    let mut harness = require_harness([1440.0, 920.0], config);
    {
        let app = harness.state_mut();
        app.hot_save = false;
        app.model["popup"]["height"] = json!(432);
        app.sync_history();
        app.section = crate::Section::Keyboard;
    }
    harness.step();
    let search_id = *harness
        .state()
        .local_text_ids
        .last()
        .expect("keyboard search marked as local text");
    harness
        .ctx
        .memory_mut(|memory| memory.request_focus(search_id));
    harness.step();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("focus".to_string()));
    harness.step();
    assert_eq!(harness.state().keymap_search, "focus");

    press_shortcut(&mut harness, egui::Modifiers::CTRL, egui::Key::Z);
    assert_eq!(
        harness.state().model["popup"]["height"],
        json!(432),
        "Ctrl+Z in a local search box must not undo config model history"
    );
    assert_eq!(harness.state().history_undo.len(), 1);
}

/// Hot Save uses distinct settle delays for pointer edits, active text typing,
/// and undo/redo bursts, and never loops forever after a failed save.
#[test]
fn hot_save_settles_distinctly_and_does_not_retry_failed_saves() {
    let config = journey_config("audit_hot_save_settle");
    let mut harness = require_harness([1440.0, 920.0], config);
    let now = std::time::Instant::now();
    {
        let app = harness.state_mut();
        app.hot_save = true;
        app.model["popup"]["height"] = json!(418);
        app.sync_history();
        assert_eq!(app.hot_save_settle(false), crate::HOT_SAVE_SETTLE);
        assert_eq!(app.hot_save_settle(true), crate::HOT_SAVE_TEXT_SETTLE);
        assert!(!crate::hot_save_ready_after(
            true,
            Some(now),
            false,
            now + crate::HOT_SAVE_SETTLE,
            crate::HOT_SAVE_TEXT_SETTLE,
        ));
        assert!(crate::hot_save_ready_after(
            true,
            Some(now),
            false,
            now + crate::HOT_SAVE_TEXT_SETTLE,
            crate::HOT_SAVE_TEXT_SETTLE,
        ));

        // Simulate a dispatched save that fails on disk conflict.
        let generation = app.save_generation.wrapping_add(1);
        app.save_generation = generation;
        app.save_in_flight = true;
        app.hot_save_pending = false;
        app.last_edit_at = Some(now - std::time::Duration::from_secs(5));
        app.save_tx
            .send(crate::SaveResult {
                generation,
                model: app.model.clone(),
                result: json!({
                    "ok": false,
                    "saved": false,
                    "error": "config changed on disk",
                }),
            })
            .expect("save channel open");
        app.poll_save();
        assert!(!app.save_in_flight);
        assert!(!app.hot_save_pending);
        assert_eq!(app.error, "config changed on disk");
    }
    // Stepping again must not re-dispatch an infinite retry loop.
    harness.step();
    assert!(!harness.state().save_in_flight);
    assert!(!harness.state().hot_save_pending);
}
