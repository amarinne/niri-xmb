//! S7a search, result details and keyboard drawing use one verb path.
use super::analog::{field, open};
use super::*;
use crate::focus::NodeKind;

#[test]
fn keyboard_groups_search_on_screen_and_open_a_result_by_verbs() {
    let mut harness = require_harness([1440.0, 920.0], journey_config("s7a_keyboard"));
    // Deterministic keymap fixture; navigation and input below use verbs only.
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/journey/s7a-keymap.kdl");
    std::fs::write(&file, "binds { Mod+Q { quit; }; }\n").unwrap();
    harness.state_mut().keymap = crate::keymap::NiriKeymap::load(&file);
    harness.state_mut().shortcuts = crate::shortcuts::Inventory::niri_only(&harness.state().keymap);
    harness.state_mut().shortcuts_loaded = true;
    assert_eq!(
        harness.state().keymap.binds.len(),
        1,
        "{:?}",
        harness.state().keymap
    );
    let expected =
        crate::shortcuts::Chord::from_text(&harness.state().keymap.binds[0].hotkey).display_text();
    harness.state_mut().keymap_at = std::time::Instant::now();
    harness.step();
    open(&mut harness, Section::Keyboard, None);
    for label in ["Search and Filter", "Results", "Key Drawing"] {
        let id = node_labelled(&harness, label, |node| {
            matches!(node.kind, NodeKind::Group { .. })
        });
        goto(&mut harness, id);
    }
    let search = field(&harness, "Search");
    goto(&mut harness, search);
    press_verb(&mut harness, Verb::Confirm);
    assert!(harness.state().osk.is_some());
    press_verb(&mut harness, Verb::Confirm); // q, the first OSK key
    press_verb(&mut harness, Verb::Close);
    assert_eq!(harness.state().keymap_search, "q");
    let result = field(&harness, &expected);
    goto(&mut harness, result);
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(
        harness
            .ctx
            .data_mut(|data| data.get_temp::<bool>(result.with("detail"))),
        Some(true)
    );
}
