//! D8 journeys: the on-screen keyboard and the live pickers, keys only.

use super::*;

/// D8 on-screen keyboard on the Keyboard page filter: F9 on the filter
/// stop opens it, Enter types the highlighted key, Esc closes it.
#[test]
fn osk_types_into_the_key_filter_keys_only() {
    let mut harness = open_keyboard();
    engine_goto(&mut harness, FocusRegion::Content, 0, 120);
    harness.key_press(egui::Key::F9);
    harness.step();
    assert!(harness.state().osk.is_some());
    harness.step();
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_eq!(harness.state().keymap_search, "q");
    harness.key_press(egui::Key::Escape);
    harness.step();
    assert!(harness.state().osk.is_none());
    assert_eq!(harness.state().keymap_search, "q");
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

/// D8 live outputs picker, keys only: Up/Down on the picker cycles the
/// outputs the daemon reports into the Output box. The expected names
/// are read back from the app, because a running daemon's own stream
/// may replace the injected snapshot.
#[test]
fn output_picker_cycles_live_outputs_keys_only() {
    let mut harness = open_popup(PopupTab::Bars);
    harness.state().live.lock().expect("live").snapshot = serde_json::json!({
        "generation": 1,
        "focused_window": null,
        "outputs": [
            {"name": "DP-1", "width": 1920, "height": 1080, "workspaces": []},
            {"name": "HDMI-A-1", "width": 1920, "height": 1080, "workspaces": []}
        ]
    });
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

    let names = harness.state().live_output_names();
    assert!(!names.is_empty(), "the injected snapshot lists outputs");

    // Stop 8 is the picker beside the Output box at stop 7.
    engine_goto(&mut harness, FocusRegion::Content, 8, 40);
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_native_stop(&harness, 8);
    harness.step();
    let start = journey_value(&harness, "bars.0.output")
        .as_str()
        .unwrap_or("")
        .to_string();
    let first = names
        .iter()
        .position(|name| *name == start)
        .map_or(0, |index| (index + 1) % names.len());
    harness.key_press(egui::Key::ArrowDown);
    harness.step();
    assert_eq!(
        journey_value(&harness, "bars.0.output"),
        serde_json::json!(names[first])
    );
    harness.key_press(egui::Key::ArrowDown);
    harness.step();
    assert_eq!(
        journey_value(&harness, "bars.0.output"),
        serde_json::json!(names[(first + 1) % names.len()])
    );
}
