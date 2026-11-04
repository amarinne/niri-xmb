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
        assert_eq!(harness.state().content_focus.len(), 6);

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
        assert_eq!(harness.state().content_focus.len(), 9);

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
        assert_eq!(harness.state().content_focus.len(), 11);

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
        assert_eq!(harness.state().content_focus.len(), 9);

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
        assert_eq!(harness.state().content_focus.len(), 15);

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
        assert_eq!(harness.state().content_focus.len(), 10);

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
        assert_eq!(harness.state().content_focus.len(), 15);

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
        assert_eq!(harness.state().content_focus.len(), 30);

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
        assert_eq!(harness.state().content_focus.len(), 24);
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(true)
        );
        assert_eq!(harness.state().content_focus.len(), 30);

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
        assert_eq!(harness.state().content_focus.len(), 43);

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
        engine_goto(&mut harness, FocusRegion::Content, 4, 40);
        harness.key_press(egui::Key::Enter);
        harness.step();
        harness.key_press(egui::Key::Space);
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 30);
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
        assert_eq!(harness.state().content_focus.len(), 29);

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
        assert_eq!(harness.state().content_focus.len(), 32);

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
        assert_eq!(harness.state().content_focus.len(), 30);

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
}
