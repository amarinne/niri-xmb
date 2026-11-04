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
