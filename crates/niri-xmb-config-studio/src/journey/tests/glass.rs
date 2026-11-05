//! The optical controls use the existing keyboard editors and config boundary.
use super::*;

#[test]
fn glass_settings_are_reachable_and_keep_separate_tints() {
    let config = journey_config("glass_settings");
    let mut harness = require_harness([1440.0, 920.0], config);
    harness.state_mut().section = Section::Popup;
    harness.state_mut().popup_tab = PopupTab::Theme;
    harness.step();
    harness.step();
    activate(&mut harness, 3);
    assert_eq!(
        journey_value(&harness, "style.glass_enabled"),
        serde_json::json!(true)
    );
    leave_editing(&mut harness);
    activate(&mut harness, 5);
    assert_eq!(
        journey_value(&harness, "style.glass_mode"),
        serde_json::json!("light")
    );
    leave_editing(&mut harness);
    edit_stop(&mut harness, 7);
    retype_numeric_stop(&mut harness, 7, "0.65");
    leave_editing(&mut harness);
    edit_stop(&mut harness, 8);
    retype_numeric_stop(&mut harness, 8, "1.25");
    leave_editing(&mut harness);
    activate(&mut harness, 9);
    assert_eq!(
        journey_value(&harness, "style.glass_reduce_transparency"),
        serde_json::json!(true)
    );
    assert_eq!(
        journey_value(&harness, "style.glass_light_tint"),
        serde_json::json!(0.65)
    );
    assert_eq!(
        journey_value(&harness, "style.glass_dark_tint"),
        serde_json::json!(1.25)
    );
    assert!(harness.state().field_errors.is_empty());
    niri_xmb::config::Config::from_json_value(&harness.state().model, std::path::Path::new("."))
        .unwrap();
}
