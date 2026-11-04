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
    engine_goto(&mut harness, FocusRegion::Content, 6, 40);
    harness.key_press(egui::Key::Enter);
    harness.step();
    harness.key_press(egui::Key::Space);
    harness.step();
    harness.key_press(egui::Key::Escape);
    harness.step();
    engine_goto(&mut harness, FocusRegion::Content, 7, 40);
    harness.key_press(egui::Key::Enter);
    harness.step();
    harness.key_press(egui::Key::Space);
    harness.step();
    harness.step();
    harness.key_press(egui::Key::Escape);
    harness.step();

    // Stop 6 (the Add bar button) is not text: F9 does nothing.
    engine_goto(&mut harness, FocusRegion::Content, 7, 40);
    harness.key_press(egui::Key::F9);
    harness.step();
    assert!(harness.state().osk.is_none());

    // Stop 7 is the Output text box.
    engine_goto(&mut harness, FocusRegion::Content, 8, 40);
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
        Some(FocusPosition(FocusRegion::Content, 8))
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
    engine_goto(&mut harness, FocusRegion::Content, 6, 40);
    harness.key_press(egui::Key::Enter);
    harness.step();
    harness.key_press(egui::Key::Space);
    harness.step();
    harness.key_press(egui::Key::Escape);
    harness.step();
    engine_goto(&mut harness, FocusRegion::Content, 7, 40);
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
    engine_goto(&mut harness, FocusRegion::Content, 9, 40);
    harness.key_press(egui::Key::Enter);
    harness.step();
    assert_native_stop(&harness, 9);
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

/// D8 colour editor, keys only: F9 on a colour stop opens it, Down and
/// Left change the alpha row, the swatch row applies a preset keeping that
/// alpha, Esc closes, and the pad's Keyboard and Back roles do the same.
#[test]
fn colour_editor_adjusts_and_picks_swatches_keys_only() {
    let mut harness = open_popup(PopupTab::Theme);
    let (stop, path) = harness
        .state()
        .colour_stops
        .first()
        .cloned()
        .expect("the theme tab has colour fields");
    engine_goto(&mut harness, FocusRegion::Content, stop, 80);
    harness.key_press(egui::Key::F9);
    harness.step();
    assert!(
        harness.state().colour_edit.is_some(),
        "F9 opens on a colour stop"
    );
    assert!(harness.state().osk.is_none());
    assert_eq!(harness.state().hint_state().0, "Colour");
    harness.step();

    let alpha_of = |hex: &str| u8::from_str_radix(&hex[1..3], 16).expect("hex alpha");
    let before = journey_value(&harness, &path)
        .as_str()
        .expect("colour text")
        .to_string();
    for _ in 0..3 {
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
    }
    harness.key_press(if alpha_of(&before) > 0 {
        egui::Key::ArrowLeft
    } else {
        egui::Key::ArrowRight
    });
    harness.step();
    let nudged = journey_value(&harness, &path)
        .as_str()
        .expect("colour text")
        .to_string();
    assert_ne!(
        alpha_of(&nudged),
        alpha_of(&before),
        "alpha row changed the alpha"
    );

    // Swatch row: Right picks the second swatch, Enter applies its RGB.
    harness.key_press(egui::Key::ArrowDown);
    harness.step();
    harness.key_press(egui::Key::ArrowRight);
    harness.step();
    harness.key_press(egui::Key::Enter);
    harness.step();
    let applied = journey_value(&harness, &path)
        .as_str()
        .expect("colour text")
        .to_string();
    assert!(applied.ends_with("C8C8C8"), "swatch RGB applied: {applied}");
    assert_eq!(
        alpha_of(&applied),
        alpha_of(&nudged),
        "swatch keeps the alpha"
    );

    harness.key_press(egui::Key::Escape);
    harness.step();
    assert!(harness.state().colour_edit.is_none());
    assert_eq!(
        harness.state().focus.current(),
        Some(FocusPosition(FocusRegion::Content, stop))
    );

    // The fallback pad reaches the same editor.
    harness
        .state_mut()
        .apply_takeover_role(crate::takeover::TakeoverRole::Keyboard, true);
    assert!(harness.state().colour_edit.is_some());
    harness
        .state_mut()
        .apply_takeover_role(crate::takeover::TakeoverRole::Back, true);
    assert!(harness.state().colour_edit.is_none());
}
