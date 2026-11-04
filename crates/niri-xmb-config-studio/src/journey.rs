//! Phase 3 journey infrastructure: keys-only operation proofs, one per D7
//! operation. Journeys never skip: a missing daemon binary fails them, so a
//! green suite always means the journeys really ran.

use crate::controller::ControllerTab;
use crate::{Section, StudioApp};
use eframe::egui;
use egui_kittest::Harness;
use std::path::PathBuf;

fn daemon_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/niri-xmb")
}

/// Example config copy under `target/` so journeys that reach Save never
/// rewrite the checked-in example.
fn journey_config(name: &str) -> PathBuf {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/niri-xmb.toml.example");
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/journey");
    std::fs::create_dir_all(&dir).expect("journey config dir");
    let dest = dir.join(format!("{name}.toml"));
    std::fs::copy(&source, &dest).expect("copy example config");
    dest
}

/// Build a harness, failing — never skipping — when the daemon binary is
/// missing. Every D7 journey uses this so `cargo test` without a prior
/// `cargo build -p niri-xmb` goes red instead of silently passing.
fn require_harness(size: [f32; 2], config: PathBuf) -> Harness<'static, StudioApp> {
    let niri = daemon_binary();
    assert!(
        niri.is_file(),
        "journey needs target/debug/niri-xmb: run cargo build -p niri-xmb first"
    );
    let mut harness = Harness::builder()
        .with_size(size)
        .wgpu()
        .build_eframe(|cc| StudioApp::new(cc, config, niri));
    harness.step();
    harness
}

fn open_controller_tab(harness: &mut Harness<StudioApp>, tab: ControllerTab) {
    let app = harness.state_mut();
    app.section = Section::Controller;
    app.controller_tab = tab;
    harness.step();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::focus::{FocusPosition, FocusRegion};
    use crate::model::get_path;

    fn journey_value(harness: &Harness<StudioApp>, path: &str) -> serde_json::Value {
        get_path(&harness.state().model, path)
            .cloned()
            .unwrap_or(serde_json::Value::Null)
    }

    fn type_text(harness: &mut Harness<StudioApp>, text: &str) {
        harness
            .input_mut()
            .events
            .push(egui::Event::Text(text.to_string()));
        harness.step();
    }

    fn native_focused(harness: &Harness<StudioApp>) -> bool {
        harness.ctx.memory(|memory| memory.focused().is_some())
    }

    /// The native chain follows build order: stop `k` holds native focus.
    fn assert_native_stop(harness: &Harness<StudioApp>, stop: usize) {
        let expected = harness.state().content_focus.get(stop).map(|(id, _)| *id);
        let focused = harness.ctx.memory(|memory| memory.focused());
        assert_eq!(
            focused, expected,
            "native focus should sit on content stop {stop}"
        );
    }

    /// D7 Device Settings, keys only: Tab reaches the content stops, Enter
    /// starts editing, Tab chains through the fields, Space/typing operate
    /// them, Esc resumes the engine where editing started.
    #[test]
    fn device_settings_keys_only() {
        let config = journey_config("device");
        let mut harness = require_harness([1440.0, 920.0], config);
        open_controller_tab(&mut harness, ControllerTab::Device);
        assert_eq!(harness.state().content_focus.len(), 15);

        harness.key_press(egui::Key::Tab);
        harness.step();
        assert_eq!(
            harness.state().focus.current(),
            Some(FocusPosition(FocusRegion::NavRail, 0))
        );
        harness.key_press(egui::Key::Tab);
        harness.step();
        harness.key_press(egui::Key::Tab);
        harness.step();
        assert_eq!(
            harness.state().focus.current(),
            Some(FocusPosition(FocusRegion::Content, 0)),
            "third Tab reaches the first Device field"
        );

        // Enter hands native focus to the Enabled checkbox; Space toggles it.
        let enabled_before = journey_value(&harness, "gamepad.enabled");
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert!(native_focused(&harness), "editing starts on Enter");
        assert_native_stop(&harness, 0);
        assert_eq!(
            harness.state().focus.current(),
            Some(FocusPosition(FocusRegion::Content, 0)),
            "the engine suspends at the stop being edited"
        );
        assert_eq!(harness.state().hint_state().0, "Focus");
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.enabled"),
            serde_json::json!(!enabled_before.as_bool().unwrap_or(true)),
            "Space toggles the focused checkbox"
        );

        // Tab chains to the Preset combo; Down cycles one option (auto ->
        // xbox) without opening the pointer popup.
        harness.key_press(egui::Key::Tab);
        harness.step();
        assert_native_stop(&harness, 1);
        harness.step();
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.preset"),
            serde_json::json!("xbox"),
            "Down cycles the focused combo one option down"
        );
        assert_native_stop(&harness, 1);

        // Tab chains to the Devices text: a custom path, then back to
        // Automatic by clearing, then an absent path the daemon will reject
        // at save time but the editor holds.
        harness.key_press(egui::Key::Tab);
        harness.step();
        assert_native_stop(&harness, 2);
        type_text(&mut harness, "/dev/input/event9");
        assert_eq!(
            journey_value(&harness, "gamepad.devices"),
            serde_json::json!(["/dev/input/event9"]),
            "typing writes the custom path"
        );
        // Backspace per character: kittest releases modifiers before the
        // frame reads them, so Ctrl+A never matches (real keyboards hold
        // Ctrl and work); repeated Backspace clears keys-only either way.
        for _ in 0..20 {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        assert_eq!(
            journey_value(&harness, "gamepad.devices"),
            serde_json::json!([]),
            "clearing returns to Automatic"
        );
        type_text(&mut harness, "/dev/input/event-takeover-nonexistent");
        assert_eq!(
            journey_value(&harness, "gamepad.devices"),
            serde_json::json!(["/dev/input/event-takeover-nonexistent"]),
            "absent paths are held as typed"
        );

        // Default mode combo one down (game -> navi), then both checkboxes.
        harness.key_press(egui::Key::Tab);
        harness.step();
        assert_native_stop(&harness, 3);
        harness.step();
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.mode.default"),
            serde_json::json!("navi")
        );
        assert_native_stop(&harness, 3);
        let grab_before = journey_value(&harness, "gamepad.mode.grab_in_navi");
        harness.key_press(egui::Key::Tab);
        harness.step();
        assert_native_stop(&harness, 4);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_ne!(
            journey_value(&harness, "gamepad.mode.grab_in_navi"),
            grab_before
        );
        let reset_before = journey_value(&harness, "gamepad.mode.reset_on_disconnect");
        harness.key_press(egui::Key::Tab);
        harness.step();
        assert_native_stop(&harness, 5);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_ne!(
            journey_value(&harness, "gamepad.mode.reset_on_disconnect"),
            reset_before
        );

        // Esc leaves the field and resumes the engine where editing started.
        harness.key_press(egui::Key::Escape);
        harness.step();
        assert!(!native_focused(&harness));
        assert_eq!(
            harness.state().focus.current(),
            Some(FocusPosition(FocusRegion::Content, 0)),
            "Esc resumes the suspended engine stop"
        );
    }

    // ---- Buttons journeys (slice 3b) ----
    //
    // Fixture shape with the example config: 9 situation tabs (Desktop,
    // Popup, L, R, workspace, window, monitor, Studio, "+ Hold") and, with
    // the dock closed and the Defaults panel hidden, 9 Content stops:
    // Defaults chip, Show, Reset all, Lines, Layout, Open chip, Toggle
    // chip, + Add (disabled: both combos are set), threshold row.

    use crate::bindings::{DockTarget, Situation};
    use niri_xmb::config::XhbSet;

    /// Drive the D6 engine to a region item: Tab cycles regions, Right
    /// walks the items with wraparound. `bound` caps the arrow walk.
    fn engine_goto(
        harness: &mut Harness<StudioApp>,
        region: FocusRegion,
        index: usize,
        bound: usize,
    ) {
        for _ in 0..10 {
            if harness
                .state()
                .focus
                .current()
                .is_some_and(|position| position.0 == region)
            {
                break;
            }
            harness.key_press(egui::Key::Tab);
            harness.step();
        }
        assert_eq!(
            harness.state().focus.current().map(|position| position.0),
            Some(region),
            "Tab reaches the {region:?} region"
        );
        for _ in 0..bound {
            if harness.state().focus.current() == Some(FocusPosition(region, index)) {
                return;
            }
            harness.key_press(egui::Key::ArrowRight);
            harness.step();
        }
        assert_eq!(
            harness.state().focus.current(),
            Some(FocusPosition(region, index)),
            "arrows reach {region:?} item {index}"
        );
    }

    /// Tab through the native chain until Content stop `stop` holds native
    /// focus. The chain interleaves Content stops with situation tabs,
    /// callouts and dock picks, so a single Tab never suffices.
    fn tab_until_native_stop(harness: &mut Harness<StudioApp>, stop: usize) {
        for _ in 0..400 {
            let expected = harness.state().content_focus.get(stop).map(|(id, _)| *id);
            let focused = harness.ctx.memory(|memory| memory.focused());
            if focused.is_some() && focused == expected {
                return;
            }
            harness.key_press(egui::Key::Tab);
            harness.step();
        }
        assert_native_stop(harness, stop);
    }

    fn callout_index(harness: &Harness<StudioApp>, code: &str) -> usize {
        harness
            .state()
            .buttons
            .callout_rects
            .iter()
            .position(|(drawn, _)| drawn == code)
            .unwrap_or_else(|| panic!("callout for {code} is drawn"))
    }

    fn open_bindings() -> Harness<'static, StudioApp> {
        let config = journey_config("buttons");
        let mut harness = require_harness([1440.0, 920.0], config);
        open_controller_tab(&mut harness, ControllerTab::Bindings);
        harness
    }

    /// D7 Buttons situations, keys only: arrows + Enter switch situations,
    /// Enter on "+ Hold" opens the Hold panel, Cancel and Esc close it.
    #[test]
    fn buttons_situation_tabs_keys_only() {
        let mut harness = open_bindings();
        assert_eq!(harness.state().content_focus.len(), 18);

        engine_goto(&mut harness, FocusRegion::Situations, 1, 12);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_eq!(harness.state().buttons.situation, Situation::Popup);

        // The BTN_TL modifier tag names the L set first; its destination is
        // the L tab, reached here keys-only like a tag click would.
        engine_goto(&mut harness, FocusRegion::Situations, 2, 12);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_eq!(harness.state().buttons.situation, Situation::Set(XhbSet::L));

        engine_goto(&mut harness, FocusRegion::Situations, 0, 12);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_eq!(harness.state().buttons.situation, Situation::Desktop);

        // The trailing "+ Hold" tab opens the Hold panel: Choose/Cancel
        // join Content after the 9 header stops.
        engine_goto(&mut harness, FocusRegion::Situations, 8, 12);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert!(harness.state().buttons.adding_hold);
        assert_eq!(harness.state().content_focus.len(), 20);

        engine_goto(&mut harness, FocusRegion::Content, 10, 20);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 10);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert!(
            !harness.state().buttons.adding_hold,
            "Space on Cancel closes the Hold panel"
        );
        assert_eq!(harness.state().content_focus.len(), 18);

        engine_goto(&mut harness, FocusRegion::Situations, 8, 12);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert!(harness.state().buttons.adding_hold);
        harness.key_press(egui::Key::Escape);
        harness.step();
        assert!(
            !harness.state().buttons.adding_hold,
            "Esc closes the Hold panel"
        );
    }

    /// D7 Buttons holds, keys only: a callout opens the dock, "Use as
    /// Hold…" seeds a Hold from the button, Delete Hold removes it again.
    #[test]
    fn buttons_hold_create_remove_keys_only() {
        let mut harness = open_bindings();
        let south = callout_index(&harness, "BTN_SOUTH");

        engine_goto(&mut harness, FocusRegion::Callouts, south, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert!(
            matches!(
                &harness.state().buttons.dock,
                Some(DockTarget::Button { code, .. }) if code == "BTN_SOUTH"
            ),
            "Enter on the callout opens the dock for BTN_SOUTH"
        );
        // Dock header joins Content: search, Nothing, Default, Use as
        // Hold…, Close, Reset.
        assert_eq!(harness.state().content_focus.len(), 24);

        engine_goto(&mut harness, FocusRegion::Content, 12, 20);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 12);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            harness.state().buttons.situation,
            Situation::Hold("hold".to_string()),
            "Use as Hold… seeds a Hold and shows it"
        );
        // Dynamic layer names build their paths with `format!`: the i18n
        // path scan skips literals carrying braces.
        let hold_inputs = format!("gamepad.navi.layers.{}.hold", "hold");
        assert_eq!(
            journey_value(&harness, &hold_inputs),
            serde_json::json!(["BTN_SOUTH"])
        );

        for _ in 0..3 {
            if harness.state().buttons.dock.is_none() {
                break;
            }
            harness.key_press(egui::Key::Escape);
            harness.step();
        }
        assert!(
            harness.state().buttons.dock.is_none(),
            "Esc backs out of the dock"
        );
        // Header stops plus the Hold row's Delete Hold.
        assert_eq!(harness.state().content_focus.len(), 19);

        engine_goto(&mut harness, FocusRegion::Content, 9, 20);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 9);
        harness.key_press(egui::Key::Space);
        harness.step();
        let hold_layer = format!("gamepad.navi.layers.{}", "hold");
        assert_eq!(
            journey_value(&harness, &hold_layer),
            serde_json::Value::Null,
            "Delete Hold removes the layer"
        );
        assert_eq!(harness.state().buttons.situation, Situation::Desktop);
    }

    /// D7 Buttons combos, keys only: the Open chip opens the combo dock,
    /// Down cycles the First button, Apply writes the draft, Clear empties.
    #[test]
    fn buttons_combo_edit_clear_keys_only() {
        let mut harness = open_bindings();
        assert_eq!(
            journey_value(&harness, "gamepad.open_combo"),
            serde_json::json!(["BTN_SELECT", "BTN_START"])
        );

        engine_goto(&mut harness, FocusRegion::Content, 5, 20);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 5);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert!(
            matches!(&harness.state().buttons.dock, Some(DockTarget::Combo(_))),
            "Space on the Open chip opens the combo dock"
        );
        // Combo dock: Close, First, Second, Apply, Cancel, Clear.
        assert_eq!(harness.state().content_focus.len(), 24);

        tab_until_native_stop(&mut harness, 10);
        harness.step();
        // SELECT(12) -> START(13) is a rejected duplicate draft, so the
        // second step lands on THUMBL(14); the draft applies on Apply only.
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.open_combo"),
            serde_json::json!(["BTN_SELECT", "BTN_START"]),
            "cycling edits the draft, not the model"
        );
        tab_until_native_stop(&mut harness, 12);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.open_combo"),
            serde_json::json!(["BTN_THUMBL", "BTN_START"])
        );
        assert!(harness.state().buttons.dock.is_none());

        engine_goto(&mut harness, FocusRegion::Content, 5, 20);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        tab_until_native_stop(&mut harness, 14);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.open_combo"),
            serde_json::json!([]),
            "Clear empties the combo"
        );
        assert!(harness.state().buttons.dock.is_none());
    }

    /// D7 Buttons dock, keys only: search filters, Nothing removes the
    /// binding, Default restores it, Reset keeps defaults, Close shuts.
    #[test]
    fn buttons_dock_assign_keys_only() {
        let mut harness = open_bindings();
        let south = callout_index(&harness, "BTN_SOUTH");
        engine_goto(&mut harness, FocusRegion::Callouts, south, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();

        engine_goto(&mut harness, FocusRegion::Content, 9, 20);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 9);
        type_text(&mut harness, "workspace");
        assert_eq!(harness.state().buttons.search, "workspace");
        for _ in 0.."workspace".len() {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        assert_eq!(harness.state().buttons.search, "");

        tab_until_native_stop(&mut harness, 10);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.bindings.BTN_SOUTH"),
            serde_json::Value::Null,
            "Nothing removes the binding"
        );

        tab_until_native_stop(&mut harness, 11);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.bindings.BTN_SOUTH"),
            serde_json::json!("pointer.left"),
            "Default restores the binding"
        );

        tab_until_native_stop(&mut harness, 14);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.bindings.BTN_SOUTH"),
            serde_json::json!("pointer.left"),
            "Reset keeps the default binding"
        );

        tab_until_native_stop(&mut harness, 13);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert!(
            harness.state().buttons.dock.is_none(),
            "Close shuts the dock"
        );
    }

    /// D7 Buttons header, keys only: Down cycles the Layout combo through
    /// the hint options, and the trigger threshold moves under arrows.
    #[test]
    fn buttons_layout_and_threshold_keys_only() {
        let mut harness = open_bindings();
        engine_goto(&mut harness, FocusRegion::Content, 4, 20);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 4);
        harness.step();
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.hints"),
            serde_json::json!("xbox"),
            "Down cycles auto -> xbox"
        );
        assert_native_stop(&harness, 4);
        harness.key_press(egui::Key::ArrowUp);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.hints"),
            serde_json::json!("auto")
        );

        // Enter on the threshold stop hands native focus to the slider
        // itself; Right steps it one display unit (1%).
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 8, 20);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 8);
        let before = journey_value(&harness, "gamepad.navi.pointer.trigger_threshold");
        harness.key_press(egui::Key::ArrowRight);
        harness.step();
        assert_ne!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_threshold"),
            before,
            "Right on the threshold stop steps the slider"
        );
        assert_native_stop(&harness, 8);
    }

    /// D7 Buttons defaults, keys only: after removing a binding, the
    /// Defaults chip opens the diff and its Revert restores the binding.
    #[test]
    fn buttons_defaults_revert_keys_only() {
        let mut harness = open_bindings();
        let south = callout_index(&harness, "BTN_SOUTH");
        engine_goto(&mut harness, FocusRegion::Callouts, south, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 10, 20);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.bindings.BTN_SOUTH"),
            serde_json::Value::Null
        );
        for _ in 0..3 {
            if harness.state().buttons.dock.is_none() {
                break;
            }
            harness.key_press(egui::Key::Escape);
            harness.step();
        }

        engine_goto(&mut harness, FocusRegion::Content, 0, 20);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 0);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert!(harness.state().buttons.show_defaults);
        // Revert rows follow the 5 header stops; each revert shrinks the
        // list, so the first row always holds the next Revert.
        let grown = harness.state().content_focus.len();
        assert!(grown > 9, "the diff panel adds Revert stops");
        for _ in 5..grown {
            if journey_value(&harness, "gamepad.navi.bindings.BTN_SOUTH")
                == serde_json::json!("pointer.left")
            {
                break;
            }
            tab_until_native_stop(&mut harness, 5);
            harness.key_press(egui::Key::Space);
            harness.step();
        }
        assert_eq!(
            journey_value(&harness, "gamepad.navi.bindings.BTN_SOUTH"),
            serde_json::json!("pointer.left"),
            "a Revert restores the removed binding"
        );
    }

    // ---- Analog journeys (slice 3c) ----
    //
    // Fixture shape with the example config (synced: scroll matches the
    // pointer): 30 Content stops. Shared deadzone/curve (0, 1), Sync (2),
    // pointer card (Enabled 3, Reset 4, source 5, Speed 6, Max step 7,
    // inverts 8-9), scroll card (10-15 mirrored), accel Enabled (16),
    // decel input (17), Full decel (18), accel input (19), Full accel
    // (20), Smoothing (21), SOCD (22), preset (23), +Point (24), Edit as
    // points (25), Clear (26), Pull deadzone (27), Pull cap (28), Shape
    // curve (29; hidden once points exist).

    fn open_analog() -> Harness<'static, StudioApp> {
        let config = journey_config("analog");
        let mut harness = require_harness([1440.0, 920.0], config);
        open_controller_tab(&mut harness, ControllerTab::Analog);
        harness
    }

    /// Retype the numeric box at Content stop `stop`, already editing it:
    /// clear past any display length, then type. Clearing empties the
    /// box, and the first valid-to-invalid transition churns auto-ids and
    /// drops native focus (known wart); only then re-enter the stop for
    /// the box's new id. Re-entering while focus holds would send Enter
    /// to the text box, which surrenders focus on single-line fields.
    fn retype_numeric_stop(harness: &mut Harness<StudioApp>, stop: usize, text: &str) {
        for _ in 0..12 {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        let expected = harness.state().content_focus.get(stop).map(|(id, _)| *id);
        let focused = harness.ctx.memory(|memory| memory.focused());
        if focused.is_none() || focused != expected {
            engine_goto(harness, FocusRegion::Content, stop, 60);
            harness.key_press(egui::Key::Enter);
            harness.step();
            assert_native_stop(harness, stop);
        }
        type_text(harness, text);
    }

    /// Chrome stop `index` trails the page: path, load, undo, redo,
    /// changes, manual, hot, save, restart. `trailing` is 9 in Manual
    /// mode, 8 in Hot save where the save button hides.
    fn chrome_stop(harness: &Harness<StudioApp>, trailing: usize, index: usize) -> usize {
        harness.state().content_focus.len() - trailing + index
    }

    /// Leave editing; safe in Browse too (the void re-enters below).
    fn leave_editing(harness: &mut Harness<StudioApp>) {
        harness.key_press(egui::Key::Escape);
        harness.step();
    }

    /// Operate a chrome button keys-only from any state: arrows to the
    /// stop, Enter hands native focus over, Space activates.
    fn press_chrome(harness: &mut Harness<StudioApp>, trailing: usize, index: usize) {
        leave_editing(harness);
        let stop = chrome_stop(harness, trailing, index);
        engine_goto(harness, FocusRegion::Content, stop, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(harness, stop);
        harness.key_press(egui::Key::Space);
        harness.step();
    }

    /// Retype a long text stop (the command-bar path): clear past any
    /// path length, re-enter when emptying drops native focus, then type.
    fn retype_long_stop(harness: &mut Harness<StudioApp>, stop: usize, text: &str) {
        for _ in 0..120 {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        let expected = harness.state().content_focus.get(stop).map(|(id, _)| *id);
        let focused = harness.ctx.memory(|memory| memory.focused());
        if focused.is_none() || focused != expected {
            engine_goto(harness, FocusRegion::Content, stop, 80);
            harness.key_press(egui::Key::Enter);
            harness.step();
            assert_native_stop(harness, stop);
        }
        type_text(harness, text);
    }

    /// Step until `done` or `max` frames pass; save and restart finish
    /// on worker threads, so the journey polls instead of sleeping.
    fn poll_frames(
        harness: &mut Harness<StudioApp>,
        max: usize,
        done: impl Fn(&Harness<StudioApp>) -> bool,
    ) {
        for _ in 0..max {
            if done(harness) {
                return;
            }
            harness.step();
        }
        assert!(done(harness), "background work settled within {max} frames");
    }

    /// Daemon status through the worktree binary, best effort: journeys
    /// compare before/after text to prove a failed restart touched
    /// nothing, without requiring a live daemon. `last_scan_ms` ticks
    /// every rescan, so it is stripped before comparing.
    fn daemon_status_text() -> String {
        let raw = std::process::Command::new(daemon_binary())
            .arg("status")
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .unwrap_or_default();
        if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(discovery) = value.pointer_mut("/gamepad/discovery") {
                discovery
                    .as_object_mut()
                    .map(|map| map.remove("last_scan_ms"));
            }
            // Parallel studio tests subscribe to the live daemon, so the
            // subscriber count moves without any restart.
            if let Some(map) = value.as_object_mut() {
                map.remove("subscribers");
            }
            return serde_json::to_string(&value).unwrap_or(raw);
        }
        raw
    }

    /// Dismiss the global error banner keys-only. The banner trails the
    /// Content region, so it always holds the last stop while showing.
    fn dismiss_error_banner(harness: &mut Harness<StudioApp>) {
        leave_editing(harness);
        assert!(
            !harness.state().error.is_empty(),
            "a banner is showing to dismiss"
        );
        let before = harness.state().content_focus.len();
        engine_goto(harness, FocusRegion::Content, before - 1, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert!(
            harness.state().error.is_empty(),
            "Space on Dismiss clears the banner"
        );
        assert_eq!(harness.state().content_focus.len(), before - 1);
    }

    /// Run a source cycle and confirm the conflict prompt when one rises.
    /// Banner actions join Content right after Sync; the first action
    /// always applies the source (Replace rewrites, Remove clears cross).
    fn cycle_source(harness: &mut Harness<StudioApp>, down: bool) {
        let before = harness.state().content_focus.len();
        if down {
            harness.key_press(egui::Key::ArrowDown);
        } else {
            harness.key_press(egui::Key::ArrowUp);
        }
        harness.step();
        if harness.state().source_prompt.is_none() {
            return;
        }
        let grown = harness.state().content_focus.len() - before;
        assert!(
            grown == 2 || grown == 3,
            "the prompt banner adds 2-3 action stops, added {grown}"
        );
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(harness, FocusRegion::Content, 3, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert!(
            harness.state().source_prompt.is_none(),
            "the banner action commits the source"
        );
        assert_eq!(harness.state().content_focus.len(), before);
    }

    /// D7 Analog consumers, keys only: Enabled toggles the card's rows,
    /// arrows cycle the source, Speed retypes, Reset restores defaults.
    #[test]
    fn analog_consumers_keys_only() {
        let mut harness = open_analog();
        assert_eq!(harness.state().content_focus.len(), 39);

        engine_goto(&mut harness, FocusRegion::Content, 3, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 3);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(false)
        );
        // Source, Speed, Max step, inverts and Reset leave with the card.
        assert_eq!(harness.state().content_focus.len(), 33);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(true)
        );
        assert_eq!(harness.state().content_focus.len(), 39);

        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 5, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 5);
        harness.step();
        cycle_source(&mut harness, true);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.stick"),
            serde_json::json!("right"),
            "Down cycles the source left -> right"
        );
        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 5, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.step();
        cycle_source(&mut harness, true);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.source"),
            serde_json::json!("dpad"),
            "Down cycles the source right -> D-pad"
        );

        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 6, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 6);
        retype_numeric_stop(&mut harness, 6, "4000");
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.speed"),
            serde_json::json!(4000.0)
        );

        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 4, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.speed"),
            serde_json::json!(3200.0),
            "Reset restores the daemon default speed"
        );
    }

    /// D7 Analog sync, keys only: Sync off splits the response rows per
    /// consumer, Sync back on copies the pointer's values to scroll.
    #[test]
    fn analog_sync_keys_only() {
        let mut harness = open_analog();
        engine_goto(&mut harness, FocusRegion::Content, 2, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        // Unsynced: 4 response rows left, a 3-stop shared frame plus two
        // 11-stop consumer frames right; Sync moves to stop 4.
        assert_eq!(harness.state().content_focus.len(), 52);

        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 2, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 2);
        retype_numeric_stop(&mut harness, 2, "25");
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.scroll_deadzone"),
            serde_json::json!(0.25)
        );
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.deadzone"),
            serde_json::json!(0.1),
            "the pointer keeps its own deadzone while unsynced"
        );

        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        // Clearing the box raised a banner; dismiss it keys-only so the
        // Sync toggle below sees the valid-state stop count.
        dismiss_error_banner(&mut harness);
        engine_goto(&mut harness, FocusRegion::Content, 4, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 39);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.scroll_deadzone"),
            serde_json::json!(0.1),
            "Sync on copies the pointer deadzone to scroll"
        );
    }

    /// D7 Analog acceleration, keys only: pedal inputs cycle skipping the
    /// other pedal, multipliers retype, SOCD and presets cycle, the pull
    /// sliders step under arrows.
    #[test]
    fn analog_accel_keys_only() {
        let mut harness = open_analog();

        engine_goto(&mut harness, FocusRegion::Content, 17, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 17);
        harness.step();
        // ABS_Z(0) -> ABS_RZ(1) is the other pedal's input, so Down skips
        // to the first button.
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.decel_axis"),
            serde_json::json!("BTN_DPAD_UP")
        );
        harness.key_press(egui::Key::ArrowUp);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.decel_axis"),
            serde_json::json!("ABS_Z")
        );

        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 18, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 18);
        retype_numeric_stop(&mut harness, 18, "0.2");
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.accel.decel_floor"),
            serde_json::json!(0.2)
        );

        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 22, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.step();
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.speed_socd"),
            serde_json::json!("first"),
            "Down cycles the SOCD last -> first"
        );

        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 29, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 29);
        retype_numeric_stop(&mut harness, 29, "5");
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_curve"),
            serde_json::json!(5.0)
        );

        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        // Clearing the box raised a banner; dismiss it keys-only so the
        // curve cycle below sees the valid-state stop count.
        dismiss_error_banner(&mut harness);

        // Custom -> Linear resets the curve; Linear -> Soft start writes
        // two shape points and hides the curve row.
        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 23, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.step();
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_curve"),
            serde_json::json!(1.0)
        );
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_points")
                .as_array()
                .map(Vec::len),
            Some(2)
        );
        assert_eq!(harness.state().content_focus.len(), 38);

        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 27, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 27);
        harness.key_press(egui::Key::ArrowRight);
        harness.step();
        assert_ne!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_deadzone"),
            serde_json::json!(0.1),
            "Right steps the pull deadzone slider"
        );
    }

    /// D7 Analog shape points, keys only: + Point adds and selects a
    /// point, its Pull slider moves under arrows, Delete point and Clear
    /// remove points again.
    #[test]
    fn analog_shape_points_keys_only() {
        let mut harness = open_analog();
        engine_goto(&mut harness, FocusRegion::Content, 24, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_points")
                .as_array()
                .map(Vec::len),
            Some(1),
            "+ Point adds one shape point"
        );
        // Inspector Delete/Pull/Shape join before the deadzone; the curve
        // row hides while points exist.
        assert_eq!(harness.state().content_focus.len(), 41);

        let before = journey_value(&harness, "gamepad.navi.pointer.trigger_points");
        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 28, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 28);
        harness.key_press(egui::Key::ArrowRight);
        harness.step();
        assert_ne!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_points"),
            before,
            "Right moves the selected point's pull"
        );

        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 27, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_points")
                .as_array()
                .map(Vec::len),
            Some(0),
            "Delete point removes the selected point"
        );
        assert_eq!(harness.state().content_focus.len(), 39);

        // Leave editing so the engine owns Tab again.
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 24, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        tab_until_native_stop(&mut harness, 26);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_points")
                .as_array()
                .map(Vec::len),
            Some(0),
            "Clear removes every point"
        );
    }

    /// D7 Diagnostics, keys only: PageUp/PageDown scroll the long content.
    #[test]
    fn diagnostics_scroll_keys_only() {
        let config = journey_config("diagnostics");
        let mut harness = require_harness([1440.0, 500.0], config);
        open_controller_tab(&mut harness, ControllerTab::Diagnostics);
        {
            let app = harness.state_mut();
            let mut live = app.live.lock().unwrap();
            live.status["gamepad"]["enabled"] = serde_json::json!(true);
            live.status["gamepad"]["connected"] =
                serde_json::json!([{"path": "shot-pad", "preset": "xbox"}]);
            live.status["gamepad"]["readers"] = serde_json::json!(["shot-pad"]);
        }
        harness.step();
        harness.step();
        let scroll_id = harness
            .state()
            .content_scroll_id
            .expect("content scroll area registers its id");
        assert!(
            harness.state().content_scroll_max > 0.0,
            "the forced long body must overflow the 500px viewport"
        );
        let offset = egui::containers::scroll_area::State::load(&harness.ctx, scroll_id)
            .map(|state| state.offset.y);
        assert_eq!(offset, Some(0.0));
        harness.key_press(egui::Key::PageDown);
        harness.step();
        harness.step();
        let down = egui::containers::scroll_area::State::load(&harness.ctx, scroll_id)
            .map(|state| state.offset.y);
        assert!(
            down.is_some_and(|y| y > 0.0),
            "PageDown scrolls down, got {down:?}"
        );
        harness.key_press(egui::Key::PageDown);
        harness.step();
        harness.step();
        let further = egui::containers::scroll_area::State::load(&harness.ctx, scroll_id)
            .map(|state| state.offset.y);
        assert!(
            further.unwrap_or(0.0) >= down.unwrap_or(0.0),
            "repeated PageDown keeps going down"
        );
        harness.key_press(egui::Key::PageUp);
        harness.step();
        harness.step();
        let up = egui::containers::scroll_area::State::load(&harness.ctx, scroll_id)
            .map(|state| state.offset.y);
        assert!(
            up.unwrap_or(f32::MAX) < further.unwrap_or(0.0),
            "PageUp scrolls back up"
        );
    }

    // ---- FlyDigi journeys (slice 3d) ----

    use crate::flydigi::fixture::{FixtureOptions, FixtureState};

    fn open_flydigi(state: FixtureState) -> Harness<'static, StudioApp> {
        let config = journey_config("flydigi");
        let mut harness = require_harness([1440.0, 920.0], config);
        let app = harness.state_mut();
        app.section = Section::FlyDigi;
        app.flydigi = crate::flydigi::Page::fixture(FixtureOptions {
            state,
            slot: 0,
            focus: Some("all".to_string()),
        });
        harness.step();
        harness.step();
        harness
    }

    // Fixture shape, slot 0 Idle with every card expanded and every
    // Advanced block collapsed: 267 Content stops. Status 0-2 (Refresh,
    // Read, Save), slot tabs 3-6, profile name 7, mapping toggle 8,
    // unchanged buttons 9-13, paddle rows 14-29, extra notables 30-33,
    // extra unchanged 34, sticks 35-48, triggers 49-62, motion 63-67,
    // vibration 68-99, Add macro 100, lighting levels 101-104, all-units
    // colour 105, per-unit swatches 106-265, Show folder 266. A dirty page
    // adds Discard at 3; changed keys also add Revert all in the mapping
    // header. A pending write adds Confirm and Cancel after the slot tabs.

    // ---- Popup journeys (slice 3e) ----
    //
    // Example-config stop maps. Every tab starts with the urgent button
    // (0) and the four tab stops (1-4: Panel, Behavior, Theme, Bars).
    // Panel (51): outputs 5-7, surface 8-10, position 11-14, width 15-16,
    // height 17-18, follow delay 19, fixed 20-23, canvas 24-27, labels
    // 28, titles 29, placement rows 30-39 and 40-49 (delete, output,
    // x 3, y 3, margin, unit), Add placement 50.
    // Behavior (32): navigation 5-6, move popup 7, grab 8, drag 9, close
    // 10-16, drop 17-20, peek 21-26, animation 27-31.
    // Theme (58): theme combo 5, new theme 6, fill mode 7, background
    // 8-9, background end 10-11, panel colors 12-17, panel numbers
    // 18-23, item colors 24-33, item numbers 34-35, item sizes 36-37,
    // outlines 38-39, text colors 40-43, text numbers 44-45, layout
    // 46-50, urgent color 51-52, indicator 53-56, badge radius 57.
    // Bars (7): enabled 5, Add bar 6; a bar inserts delete 6, output
    // 7, edge 8, align 9, width 10, height 11, margin 12, offset 13,
    // column join 14, 7 display toggles 15-21 and wheel repeat 22
    // (17 stops); enabled stays 5, Add bar moves 6 -> 23.

    use crate::PopupTab;

    // ---- Keyboard journeys (slice 3f) ----
    //
    // Stop map: filter text 0, clear 1 (only while the filter is
    // non-empty), selected-key chip next while a key is selected, Reload
    // after those, then the 104 ANSI caps in draw order (escape first).

    fn open_keyboard() -> Harness<'static, StudioApp> {
        let config = journey_config("keyboard");
        let mut harness = require_harness([1440.0, 920.0], config);
        harness.state_mut().section = Section::Keyboard;
        harness.step();
        harness.step();
        harness
    }

    /// D7 Keyboard toolbar, keys only: filter text lands and shows
    /// Clear, Clear empties it, Reload re-reads without moving stops.
    #[test]
    fn keyboard_toolbar_keys_only() {
        let mut harness = open_keyboard();
        assert_eq!(harness.state().content_focus.len(), 115);

        engine_goto(&mut harness, FocusRegion::Content, 0, 120);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 0);
        type_text(&mut harness, "zzz-no-such-bind-zzz");
        assert_eq!(
            harness.state().keymap_search,
            "zzz-no-such-bind-zzz".to_string()
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 116);
        harness.key_press(egui::Key::Escape);
        harness.step();

        engine_goto(&mut harness, FocusRegion::Content, 1, 120);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 1);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(harness.state().keymap_search, String::new());
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 115);
        harness.key_press(egui::Key::Escape);
        harness.step();

        engine_goto(&mut harness, FocusRegion::Content, 1, 120);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 115);
    }

    /// D7 Keyboard board, keys only: Space on the escape cap selects it
    /// and shows the chip, Space on the chip clears it, Space on the cap
    /// again toggles it off.
    #[test]
    fn keyboard_board_keys_only() {
        let mut harness = open_keyboard();
        assert_eq!(harness.state().content_focus.len(), 115);

        engine_goto(&mut harness, FocusRegion::Content, 2, 120);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 2);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(harness.state().keymap_selected, Some("escape".to_string()));
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 116);
        harness.key_press(egui::Key::Escape);
        harness.step();

        // The chip sits at 1 while no filter text is typed.
        engine_goto(&mut harness, FocusRegion::Content, 1, 120);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(harness.state().keymap_selected, None);
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 115);
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Selecting from the cap and pressing it again toggles off.
        engine_goto(&mut harness, FocusRegion::Content, 2, 120);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(harness.state().keymap_selected, Some("escape".to_string()));
        harness.key_press(egui::Key::Escape);
        harness.step();
        // The chip pushed the escape cap from 2 to 3.
        engine_goto(&mut harness, FocusRegion::Content, 3, 120);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(harness.state().keymap_selected, None);
    }

    fn open_popup(tab: PopupTab) -> Harness<'static, StudioApp> {
        let config = journey_config("popup");
        let mut harness = require_harness([1440.0, 920.0], config);
        let app = harness.state_mut();
        app.section = Section::Popup;
        app.popup_tab = tab;
        harness.step();
        harness.step();
        harness
    }

    /// D7 Popup panel, keys only: urgent toggle, tab switching, segmented
    /// pick, length retype + unit switch, placement text/segmented/add.
    #[test]
    fn popup_panel_keys_only() {
        let mut harness = open_popup(PopupTab::PanelPlacements);
        assert_eq!(harness.state().content_focus.len(), 60);

        // Urgent simulation toggles twice from the preview card button.
        engine_goto(&mut harness, FocusRegion::Content, 0, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 0);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert!(harness.state().preview.urgent);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert!(!harness.state().preview.urgent);
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Tabs switch without a pointer: Behavior shows 32 stops.
        engine_goto(&mut harness, FocusRegion::Content, 2, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(harness.state().popup_tab, PopupTab::BehaviorPeekAnimation);
        assert_eq!(harness.state().content_focus.len(), 41);
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 1, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(harness.state().popup_tab, PopupTab::PanelPlacements);
        assert_eq!(harness.state().content_focus.len(), 60);
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Outputs: combined -> focused via its own segment stop.
        engine_goto(&mut harness, FocusRegion::Content, 5, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 5);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "popup.outputs"),
            serde_json::json!("focused")
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Width retypes to 40%, then the unit switch flips it to pixels.
        engine_goto(&mut harness, FocusRegion::Content, 15, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 15);
        retype_numeric_stop(&mut harness, 15, "40");
        assert_eq!(
            journey_value(&harness, "popup.width"),
            serde_json::json!("40%")
        );
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 16, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_ne!(
            journey_value(&harness, "popup.width"),
            serde_json::json!("40%"),
            "the unit switch converts the length to pixels"
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Labels toggle, placement output retype, placement X pick.
        engine_goto(&mut harness, FocusRegion::Content, 28, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "popup.show_labels"),
            serde_json::json!(true)
        );
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 31, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 31);
        for _ in 0.."HDMI-A-1".len() {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        type_text(&mut harness, "HDMI-A-9");
        assert_eq!(
            journey_value(&harness, "popup.placements.0.output"),
            serde_json::json!("HDMI-A-9")
        );
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 32, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "popup.placements.0.x"),
            serde_json::json!("left")
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Add placement grows the card by one 10-stop row; Delete
        // removes exactly that row.
        engine_goto(&mut harness, FocusRegion::Content, 50, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        harness.step();
        assert_eq!(
            harness.state().model["popup"]["placements"]
                .as_array()
                .map_or(0, Vec::len),
            3
        );
        assert_eq!(harness.state().content_focus.len(), 70);
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 50, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        harness.step();
        assert_eq!(
            harness.state().model["popup"]["placements"]
                .as_array()
                .map_or(0, Vec::len),
            2
        );
        assert_eq!(harness.state().content_focus.len(), 60);
    }

    /// D7 Popup behavior, keys only: navigation pick, grab/deadline
    /// retypes, close toggle, peek and animation numbers.
    #[test]
    fn popup_behavior_keys_only() {
        let mut harness = open_popup(PopupTab::BehaviorPeekAnimation);
        assert_eq!(harness.state().content_focus.len(), 41);

        engine_goto(&mut harness, FocusRegion::Content, 5, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "behavior.navigation"),
            serde_json::json!("deferred")
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        engine_goto(&mut harness, FocusRegion::Content, 8, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 8);
        retype_numeric_stop(&mut harness, 8, "120");
        assert_eq!(
            journey_value(&harness, "behavior.popup_grab_region"),
            serde_json::json!(120.0)
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        engine_goto(&mut harness, FocusRegion::Content, 10, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        // The example leaves the default on; Space turns it off.
        assert_eq!(
            journey_value(&harness, "behavior.close_on_outside_click"),
            serde_json::json!(false)
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        engine_goto(&mut harness, FocusRegion::Content, 22, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 22);
        retype_numeric_stop(&mut harness, 22, "2500");
        assert_eq!(
            journey_value(&harness, "peek.duration_ms"),
            serde_json::json!(2500)
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        engine_goto(&mut harness, FocusRegion::Content, 31, 60);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 31);
        retype_numeric_stop(&mut harness, 31, "0.75");
        assert_eq!(
            journey_value(&harness, "animation.open_scale"),
            serde_json::json!(0.75)
        );
    }

    /// D7 Popup theme, keys only: fill-mode cycle hides/shows rows, hex
    /// retype, indicator pick, new-theme create + cycle back to none.
    #[test]
    fn popup_theme_keys_only() {
        // Theme files persist beside the journey config; clear them so
        // the candidate list is deterministic on every run.
        let journey_dir =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/journey/themes");
        std::fs::remove_dir_all(&journey_dir).ok();
        let mut harness = open_popup(PopupTab::Theme);
        assert_eq!(harness.state().content_focus.len(), 67);

        // Fill mode radial -> flat hides the end color; -> linear shows
        // the end color and the angle row.
        engine_goto(&mut harness, FocusRegion::Content, 7, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 7);
        harness.step();
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            journey_value(&harness, "style.background_mode"),
            serde_json::json!("flat")
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 65);
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            journey_value(&harness, "style.background_mode"),
            serde_json::json!("linear")
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 68);
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Background hex retypes; the swatch stop next door stays put.
        engine_goto(&mut harness, FocusRegion::Content, 8, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 8);
        for _ in 0.."#f21b2530".len() {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        type_text(&mut harness, "#11223344");
        assert_eq!(
            journey_value(&harness, "style.background"),
            serde_json::json!("#11223344")
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Urgent indicator badge -> none drops the badge radius row.
        // Linear mode showed the angle row at 24, so the indicator sits
        // one stop later than the radial map.
        engine_goto(&mut harness, FocusRegion::Content, 54, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "style.urgent_indicator"),
            serde_json::json!("none")
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 67);
        harness.key_press(egui::Key::Escape);
        harness.step();

        // + New theme writes a valid file beside the journey config and
        // selects it; one Down cycles back to (none).
        engine_goto(&mut harness, FocusRegion::Content, 6, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        harness.step();
        let theme = journey_value(&harness, "theme");
        assert!(
            theme
                .as_str()
                .is_some_and(|path| path.ends_with("custom-1.toml")),
            "creating a theme selects it, got {theme}"
        );
        assert!(
            journey_dir.join("custom-1.toml").is_file(),
            "theme file written beside the journey config"
        );
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 5, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 5);
        harness.step();
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            journey_value(&harness, "theme"),
            serde_json::Value::Null,
            "Down wraps the single candidate back to (none)"
        );
    }

    /// D8 on-screen keyboard, keys only: F9 opens it on a free-text stop,
    /// arrows pick keys, Enter types, Backspace edits, Done closes, and a
    /// non-text stop ignores F9.
    #[test]
    fn osk_types_into_a_text_field_keys_only() {
        let mut harness = open_popup(PopupTab::Bars);
        engine_goto(&mut harness, FocusRegion::Content, 5, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 6, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        harness.step();
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Stop 6 (the Add bar button) is not text: F9 does nothing.
        engine_goto(&mut harness, FocusRegion::Content, 6, 40);
        harness.key_press(egui::Key::F9);
        harness.step();
        assert!(harness.state().osk.is_none());

        // Stop 7 is the Output text box.
        engine_goto(&mut harness, FocusRegion::Content, 7, 40);
        let before = journey_value(&harness, "bars.0.output")
            .as_str()
            .unwrap_or("")
            .to_string();
        harness.key_press(egui::Key::F9);
        harness.step();
        assert!(harness.state().osk.is_some(), "F9 opens on a text stop");
        assert_eq!(harness.state().hint_state().0, "Keyboard");
        harness.step();

        // Starts on q; Enter types it, Right to w, Down to s.
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::ArrowRight);
        harness.step();
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_eq!(
            journey_value(&harness, "bars.0.output"),
            serde_json::json!(format!("{before}qws"))
        );

        // Down twice reaches the control row at Space; Right to Backspace.
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        harness.key_press(egui::Key::ArrowRight);
        harness.step();
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_eq!(
            journey_value(&harness, "bars.0.output"),
            serde_json::json!(format!("{before}qw"))
        );

        // Esc closes, keeps the text, and the engine resumes on the stop.
        harness.key_press(egui::Key::Escape);
        harness.step();
        assert!(harness.state().osk.is_none());
        assert_eq!(
            journey_value(&harness, "bars.0.output"),
            serde_json::json!(format!("{before}qw"))
        );
        assert_eq!(
            harness.state().focus.current(),
            Some(FocusPosition(FocusRegion::Content, 7))
        );
    }

    /// D7 Popup bars, keys only: enable, add, edge cycle, output retype,
    /// delete. An empty example starts at 7 stops.
    #[test]
    fn popup_bars_keys_only() {
        let mut harness = open_popup(PopupTab::Bars);
        assert_eq!(harness.state().content_focus.len(), 16);

        let enabled_before = journey_value(&harness, "bars_enabled");
        engine_goto(&mut harness, FocusRegion::Content, 5, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "bars_enabled"),
            serde_json::json!(!enabled_before.as_bool().unwrap_or(false))
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        engine_goto(&mut harness, FocusRegion::Content, 6, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        harness.step();
        assert_eq!(
            harness.state().model["bars"].as_array().map_or(0, Vec::len),
            1
        );
        assert_eq!(harness.state().content_focus.len(), 33);
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Edge top -> bottom; the width/height limits swap with it.
        engine_goto(&mut harness, FocusRegion::Content, 8, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 8);
        harness.step();
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            journey_value(&harness, "bars.0.edge"),
            serde_json::json!("bottom")
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        engine_goto(&mut harness, FocusRegion::Content, 7, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 7);
        for _ in 0..30 {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        type_text(&mut harness, "HDMI-A-9");
        assert_eq!(
            journey_value(&harness, "bars.0.output"),
            serde_json::json!("HDMI-A-9")
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        engine_goto(&mut harness, FocusRegion::Content, 6, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        harness.step();
        assert_eq!(
            harness.state().model["bars"].as_array().map_or(0, Vec::len),
            0
        );
        assert_eq!(harness.state().content_focus.len(), 16);
    }

    /// D7 FlyDigi status, keys only: the engine reaches every status stop,
    /// Enter hands native focus to buttons and slot tabs, Esc resumes.
    #[test]
    fn flydigi_status_keys_only() {
        let mut harness = open_flydigi(FixtureState::Idle);
        assert_eq!(harness.state().content_focus.len(), 276);

        engine_goto(&mut harness, FocusRegion::Content, 0, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 0);
        harness.key_press(egui::Key::Escape);
        harness.step();
        assert!(!native_focused(&harness));
        assert_eq!(
            harness.state().focus.current(),
            Some(FocusPosition(FocusRegion::Content, 0))
        );

        engine_goto(&mut harness, FocusRegion::Content, 3, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 3);
        harness.key_press(egui::Key::Escape);
        harness.step();

        engine_goto(&mut harness, FocusRegion::Content, 266, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 266);
    }

    /// D7 FlyDigi mapping, keys only: arrows cycle a key target, Space
    /// toggles turbo (its rate rows leave with it), typing renames.
    #[test]
    fn flydigi_mapping_keys_only() {
        use niri_xmb::flydigi::config::KeyTarget;
        let mut harness = open_flydigi(FixtureState::Idle);

        // Key 18 target combo: Button(5) cycles one step down.
        engine_goto(&mut harness, FocusRegion::Content, 14, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 14);
        harness.step();
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().keys[18].target,
            KeyTarget::Button(6)
        );
        // The key edit adds Discard, the header Revert all, the row Revert;
        // the cycle's popup close repaints, so the same step already shows
        // all 270 and the combo sits at 16 with native focus still on it.
        assert_eq!(harness.state().content_focus.len(), 279);
        assert_native_stop(&harness, 16);
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Key 18 turbo toggle moved to 17 behind the three added stops;
        // Space turns turbo off and the rate rows leave with it.
        engine_goto(&mut harness, FocusRegion::Content, 17, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 17);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().keys[18].turbo,
            0
        );
        assert_eq!(harness.state().content_focus.len(), 277);
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Profile name moved to 8 behind Discard: typing renames it.
        engine_goto(&mut harness, FocusRegion::Content, 8, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 8);
        type_text(&mut harness, "X");
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().name,
            "ff14X"
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 277);
    }

    /// D7 FlyDigi macros, keys only: Add macro seeds one editable step,
    /// the trigger cycles, the delay retypes, Remove unwinds everything.
    #[test]
    fn flydigi_macros_keys_only() {
        let mut harness = open_flydigi(FixtureState::Idle);

        engine_goto(&mut harness, FocusRegion::Content, 100, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 100);
        harness.key_press(egui::Key::Space);
        harness.step();
        {
            let macros = &harness.state().flydigi.config.as_ref().unwrap().macros;
            assert_eq!(macros.len(), 1);
            assert_eq!(macros[0].steps.len(), 1);
        }
        // Header row (button, trigger, remove) plus one step row (remove,
        // delay, key, press, release) plus Add step, plus Discard on the
        // dirty page: 10 new stops, one frame after the push.
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 286);
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Trigger mode cycles 1 -> 2 without opening the popup.
        engine_goto(&mut harness, FocusRegion::Content, 102, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 102);
        harness.step();
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().macros[0].trigger_type,
            2
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Delay is a horizontal slider stop: Right walks it from the
        // 50 ms seed to 120 ms in 10 ms steps.
        engine_goto(&mut harness, FocusRegion::Content, 105, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 105);
        harness.step();
        for _ in 0..7 {
            harness.key_press(egui::Key::ArrowRight);
            harness.step();
        }
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().macros[0].steps[0].time_ms,
            120
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Remove step, then Remove macro: the card unwinds to one stop.
        engine_goto(&mut harness, FocusRegion::Content, 104, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().macros[0]
                .steps
                .len(),
            0
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 281);
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 103, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            harness
                .state()
                .flydigi
                .config
                .as_ref()
                .unwrap()
                .macros
                .len(),
            0
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 276);
    }

    /// D7 FlyDigi validation, keys only: an over-long name blocks Save
    /// with the daemon's error; clearing it re-arms the write confirm.
    #[test]
    fn flydigi_validation_keys_only() {
        let mut harness = open_flydigi(FixtureState::Idle);

        engine_goto(&mut harness, FocusRegion::Content, 7, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 7);
        type_text(&mut harness, "XXXXXXX");
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().name,
            "ff14XXXXXXX"
        );
        assert!(
            harness.state().flydigi.validation_error().is_some(),
            "11 UTF-16 units exceed the 10-unit controller limit"
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 277);
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Save stays shut while the name is invalid: no confirm row.
        engine_goto(&mut harness, FocusRegion::Content, 2, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        harness.step();
        assert_eq!(
            harness.state().content_focus.len(),
            277,
            "invalid edits never open the write confirm"
        );
        harness.key_press(egui::Key::Escape);
        harness.step();

        // Clearing the name re-validates; Save opens the confirm row and
        // Cancel closes it without sending a job. The dirty Discard sits
        // at 3, so the name box is stop 8 now.
        engine_goto(&mut harness, FocusRegion::Content, 8, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        for _ in 0..11 {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        assert_eq!(harness.state().flydigi.config.as_ref().unwrap().name, "");
        assert_eq!(harness.state().flydigi.validation_error(), None);
        harness.key_press(egui::Key::Escape);
        harness.step();
        engine_goto(&mut harness, FocusRegion::Content, 2, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 279);
        harness.key_press(egui::Key::Escape);
        harness.step();
        // Dirty Discard sits at 3, slots at 4-7, Confirm 8, Cancel 9.
        engine_goto(&mut harness, FocusRegion::Content, 9, 300);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 9);
        harness.key_press(egui::Key::Space);
        harness.step();
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 277);
    }

    /// D7 FlyDigi disconnected, keys only: Retry, Refresh, Read slot, a
    /// disabled Save and the four slot tabs stay reachable. The editor —
    /// backups included — needs a loaded slot, so it builds nothing.
    #[test]
    fn flydigi_disconnected_keys_only() {
        let mut harness = open_flydigi(FixtureState::Disconnected);
        assert_eq!(harness.state().content_focus.len(), 17);

        engine_goto(&mut harness, FocusRegion::Content, 0, 30);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 0);
        harness.key_press(egui::Key::Escape);
        harness.step();

        engine_goto(&mut harness, FocusRegion::Content, 7, 30);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 7);
    }

    /// D7 command bar, keys only: Load swaps the config, a missing path
    /// shows the banner with a Null model, and Load recovers back.
    #[test]
    fn chrome_command_bar_keys_only() {
        let config = journey_config("chrome_bar");
        let mut harness = require_harness([1440.0, 920.0], config);
        open_controller_tab(&mut harness, ControllerTab::Analog);
        assert_eq!(harness.state().content_focus.len(), 39);
        let good_path = harness.state().config_path.clone();

        let path = chrome_stop(&harness, 9, 0);
        engine_goto(&mut harness, FocusRegion::Content, path, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, path);
        retype_long_stop(&mut harness, path, "/nonexistent-dir-xyz/chrome.toml");
        press_chrome(&mut harness, 9, 1);
        assert_eq!(harness.state().model, serde_json::Value::Null);
        assert!(
            harness.state().error.contains("No such"),
            "missing file explains itself: {}",
            harness.state().error
        );
        dismiss_error_banner(&mut harness);

        let path = chrome_stop(&harness, 9, 0);
        engine_goto(&mut harness, FocusRegion::Content, path, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, path);
        retype_long_stop(&mut harness, path, &good_path);
        press_chrome(&mut harness, 9, 1);
        assert!(harness.state().model != serde_json::Value::Null);
        assert!(harness.state().error.is_empty());
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(true)
        );
    }

    /// D7 history, keys only: an edit pushes undo; undo restores the
    /// value and redo re-applies it.
    #[test]
    fn chrome_history_keys_only() {
        let mut harness = open_analog();
        assert_eq!(harness.state().content_focus.len(), 39);

        engine_goto(&mut harness, FocusRegion::Content, 3, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(false)
        );
        assert_eq!(harness.state().content_focus.len(), 33);
        let depth = harness.state().history_undo.len();

        press_chrome(&mut harness, 9, 2);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(true)
        );
        assert_eq!(harness.state().content_focus.len(), 39);
        assert_eq!(harness.state().history_undo.len(), depth - 1);
        assert_eq!(harness.state().history_redo.len(), 1);

        press_chrome(&mut harness, 9, 3);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(false)
        );
        assert_eq!(harness.state().content_focus.len(), 33);
    }

    /// D7 Changes popover, keys only: the toggle opens it, Close shuts
    /// it, and the migration Revert drops the migration. The Open
    /// actions are presence-only: clicking one would launch an editor.
    /// The owner-gamepad fixture migrates on load, so the Revert stop
    /// is always present here.
    #[test]
    fn chrome_changes_popover_keys_only() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../niri-xmb/tests/fixtures/owner-gamepad.toml");
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/journey");
        std::fs::create_dir_all(&dir).expect("journey config dir");
        let config = dir.join("chrome_popover.toml");
        std::fs::copy(&fixture, &config).expect("copy migration fixture");
        let mut harness = require_harness([1440.0, 920.0], config);
        open_controller_tab(&mut harness, ControllerTab::Analog);
        assert!(
            !harness.state().migration_notes.is_empty(),
            "the fixture migrates on load"
        );

        // The migration itself dirties the model, so the popover has rows.
        let page = harness.state().content_focus.len() - 9;
        press_chrome(&mut harness, 9, 4);
        assert!(harness.state().show_changes);
        assert_eq!(
            harness.state().content_focus.len(),
            page + 9 + 5,
            "Close, the migration Revert, and three Open actions"
        );

        leave_editing(&mut harness);
        engine_goto(&mut harness, FocusRegion::Content, page + 2, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert!(!harness.state().show_changes);
        assert_eq!(harness.state().content_focus.len(), page + 9);

        press_chrome(&mut harness, 9, 4);
        assert!(harness.state().show_changes);
        leave_editing(&mut harness);
        engine_goto(&mut harness, FocusRegion::Content, page + 3, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert!(harness.state().migration_notes.is_empty());
        assert_eq!(
            harness.state().model["gamepad"],
            harness.state().loaded["gamepad"]
        );
        leave_editing(&mut harness);
        engine_goto(&mut harness, FocusRegion::Content, page + 2, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert!(!harness.state().show_changes);
    }

    /// D7 save mode, keys only: Hot save hides the save button, Manual
    /// brings it back. The example loads clean, so enabling Hot cannot
    /// fire a real save-and-restart.
    #[test]
    fn chrome_mode_switch_keys_only() {
        let mut harness = open_analog();
        let base = harness.state().content_focus.len();
        assert_eq!(harness.state().model, harness.state().loaded);
        assert!(!harness.state().save_in_flight);

        press_chrome(&mut harness, 9, 6);
        assert!(harness.state().hot_save);
        assert!(
            !harness.state().save_in_flight,
            "an empty patch never starts the save worker"
        );
        assert!(harness.state().error.is_empty());
        assert_eq!(harness.state().content_focus.len(), base - 1);

        press_chrome(&mut harness, 8, 5);
        assert!(!harness.state().hot_save);
        assert_eq!(harness.state().content_focus.len(), base);
    }

    /// D7 Save blocked, keys only: an invalid edit disables Save. The
    /// disabled stop refuses native focus, and Space starts no worker
    /// and writes nothing.
    #[test]
    fn chrome_save_blocked_keys_only() {
        let config = journey_config("chrome_blocked");
        let mut harness = require_harness([1440.0, 920.0], config.clone());
        open_controller_tab(&mut harness, ControllerTab::Analog);
        let text_before = std::fs::read_to_string(&config).expect("journey config");

        engine_goto(&mut harness, FocusRegion::Content, 6, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, 6);
        retype_numeric_stop(&mut harness, 6, "abc");
        assert!(harness.state().dirty());
        assert!(!harness.state().field_errors.is_empty());
        if !harness.state().error.is_empty() {
            dismiss_error_banner(&mut harness);
        }

        leave_editing(&mut harness);
        let save = chrome_stop(&harness, 9, 7);
        engine_goto(&mut harness, FocusRegion::Content, save, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert!(
            harness.ctx.memory(|memory| memory.focused()).is_none(),
            "a disabled Save refuses native focus"
        );
        harness.key_press(egui::Key::Space);
        harness.step();
        assert!(!harness.state().save_in_flight);
        for _ in 0..10 {
            harness.step();
        }
        assert!(!harness.state().save_in_flight);
        assert_eq!(
            std::fs::read_to_string(&config).expect("journey config"),
            text_before
        );
    }

    /// D7 save conflict, keys only: an external edit fails the save
    /// with the conflict message, keeps the file, and never restarts.
    #[test]
    fn chrome_save_conflict_keys_only() {
        let config = journey_config("chrome_conflict");
        let mut harness = require_harness([1440.0, 920.0], config.clone());
        open_controller_tab(&mut harness, ControllerTab::Analog);
        let text_before = std::fs::read_to_string(&config).expect("journey config");

        engine_goto(&mut harness, FocusRegion::Content, 3, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        std::fs::write(&config, format!("{text_before}\n# journey external edit\n"))
            .expect("external edit");

        press_chrome(&mut harness, 9, 7);
        poll_frames(&mut harness, 400, |harness| !harness.state().save_in_flight);
        assert!(
            harness.state().error.contains("changed on disk"),
            "conflict explains itself: {}",
            harness.state().error
        );
        assert!(
            std::fs::read_to_string(&config)
                .expect("journey config")
                .ends_with("# journey external edit\n")
        );
        assert!(harness.state().is_dirty);
        assert!(!harness.state().restart_in_flight);
    }

    /// D7 Restart guarded, keys only: an invalid file fails validation
    /// before the daemon is touched, and the live status is unchanged.
    #[test]
    fn chrome_restart_invalid_keys_only() {
        let config = journey_config("chrome_restart");
        let mut harness = require_harness([1440.0, 920.0], config.clone());
        open_controller_tab(&mut harness, ControllerTab::Analog);
        let status_before = daemon_status_text();
        std::fs::write(&config, "[[[ broken toml \n").expect("break the config");

        press_chrome(&mut harness, 9, 8);
        poll_frames(&mut harness, 400, |harness| {
            !harness.state().restart_in_flight
        });
        assert!(
            harness.state().error.contains("validation"),
            "restart fails before stopping anything: {}",
            harness.state().error
        );
        assert_eq!(daemon_status_text(), status_before);
    }

    /// D7 narrow action bar, keys only: under 700 px the same 9 chrome
    /// stops trail the page and the Changes toggle still works. Narrow
    /// builds the footer before the popover, so Close trails it.
    #[test]
    fn chrome_narrow_action_bar_keys_only() {
        let config = journey_config("chrome_narrow");
        let mut harness = require_harness([640.0, 920.0], config);
        open_controller_tab(&mut harness, ControllerTab::Analog);
        assert_eq!(harness.state().content_focus.len(), 39);
        let page = 39 - 9;

        press_chrome(&mut harness, 9, 4);
        assert!(harness.state().show_changes);
        leave_editing(&mut harness);
        engine_goto(&mut harness, FocusRegion::Content, page + 9, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert!(!harness.state().show_changes);
    }

    /// D7 first run, keys only: a missing config opens with the banner
    /// and a Null model instead of crashing, and Load recovers fully.
    #[test]
    fn chrome_first_run_keys_only() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/journey");
        std::fs::create_dir_all(&dir).expect("journey config dir");
        let missing = dir.join("chrome_missing.toml");
        let _ = std::fs::remove_file(&missing);
        let mut harness = require_harness([1440.0, 920.0], missing);
        assert_eq!(harness.state().model, serde_json::Value::Null);
        assert!(!harness.state().error.is_empty());
        dismiss_error_banner(&mut harness);

        let good = journey_config("chrome_first_run").display().to_string();
        let path = chrome_stop(&harness, 9, 0);
        engine_goto(&mut harness, FocusRegion::Content, path, 80);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_native_stop(&harness, path);
        retype_long_stop(&mut harness, path, &good);
        press_chrome(&mut harness, 9, 1);
        assert!(harness.state().model != serde_json::Value::Null);
        assert!(harness.state().error.is_empty());
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(true)
        );
    }
}
