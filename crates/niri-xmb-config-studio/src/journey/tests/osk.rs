//! D8 journeys: the on-screen keyboard, the colour editor and the live
//! pickers, by verbs only. Pad confirm on a text or colour field opens the
//! matching tool.

use super::*;

/// Enable bars and add one, by verbs: stops 1 (Enabled) and 2 (Add bar).
fn add_a_bar(harness: &mut Harness<StudioApp>) {
    activate(harness, 1);
    activate(harness, 2);
    harness.step();
}

/// D8 on-screen keyboard on the Keyboard page filter: pad confirm on the
/// filter stop opens it, Enter types the highlighted key, Esc closes it.
#[test]
fn osk_types_into_the_key_filter_keys_only() {
    let mut harness = open_keyboard();
    goto_stop(&mut harness, 0);
    press_verb(&mut harness, Verb::Confirm);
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

/// D8 on-screen keyboard: pad confirm opens it on a free-text stop,
/// arrows pick keys, Enter types, Backspace edits, Done closes.
#[test]
fn osk_types_into_a_text_field_keys_only() {
    let mut harness = open_popup(PopupTab::Bars);
    add_a_bar(&mut harness);

    // Stop 3 is the Output text box.
    goto_stop(&mut harness, 3);
    let before = journey_value(&harness, "bars.0.output")
        .as_str()
        .unwrap_or("")
        .to_string();
    press_verb(&mut harness, Verb::Confirm);
    assert!(harness.state().osk.is_some(), "pad confirm opens on a text stop");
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

    // Esc closes, keeps the text, and the ring stays on the stop.
    harness.key_press(egui::Key::Escape);
    harness.step();
    assert!(harness.state().osk.is_none());
    assert_eq!(
        journey_value(&harness, "bars.0.output"),
        serde_json::json!(format!("{before}qw"))
    );
    assert_eq!(focused_stop(&harness), Some(3));
}

/// D8 live outputs picker, verbs only: left/right on the picker cycle the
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
    add_a_bar(&mut harness);

    let names = harness.state().live_output_names();
    assert!(!names.is_empty(), "the injected snapshot lists outputs");

    // Stop 4 is the picker beside the Output box at stop 3.
    goto_stop(&mut harness, 4);
    let start = journey_value(&harness, "bars.0.output")
        .as_str()
        .unwrap_or("")
        .to_string();
    let first = names
        .iter()
        .position(|name| *name == start)
        .map_or(0, |index| (index + 1) % names.len());
    key(&mut harness, egui::Key::ArrowRight);
    assert_eq!(
        journey_value(&harness, "bars.0.output"),
        serde_json::json!(names[first])
    );
    key(&mut harness, egui::Key::ArrowRight);
    assert_eq!(
        journey_value(&harness, "bars.0.output"),
        serde_json::json!(names[(first + 1) % names.len()])
    );
}

/// D8 colour editor: pad confirm on a colour stop opens it, Down and
/// Left change the alpha row, the swatch row applies a preset keeping that
/// alpha, Esc closes, and pad confirm and close do the same.
#[test]
fn colour_editor_adjusts_and_picks_swatches_keys_only() {
    let mut harness = open_popup(PopupTab::Theme);
    let (stop, path) = harness
        .state()
        .colour_stops
        .first()
        .cloned()
        .expect("the theme tab has colour fields");
    goto_stop(&mut harness, stop);
    press_verb(&mut harness, Verb::Confirm);
    assert!(
        harness.state().colour_edit.is_some(),
        "pad confirm opens on a colour stop"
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
    assert_eq!(focused_stop(&harness), Some(stop));

    // Pad confirm reaches the same editor, and pad close leaves it.
    press_verb(&mut harness, Verb::Confirm);
    assert!(harness.state().colour_edit.is_some());
    press_verb(&mut harness, Verb::Close);
    assert!(harness.state().colour_edit.is_none());
}
