//! Inline, per-field validation for the studio model.
//!
//! The daemon is the single source of truth: a model that parses as
//! [`Config`] is checked with `Config::validate_all`, and each daemon
//! message is mapped back to the studio's dotted field path so the error
//! can be shown under the input that caused it. Free-text fields the
//! daemon would reject while parsing (colours, lengths, output names,
//! device paths, axis names) are also checked directly, so a parse
//! failure in one field never hides an error in another.

use crate::model::{COLOR_FIELDS, get_path as get};
use niri_xmb::config::{
    Config, ConfigLengthKind, MAX_BAR_THICKNESS_PX, MAX_DURATION_MS, MAX_LOGICAL_DIMENSION_PX,
};
use niri_xmb::draw::StyleColor;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct FieldError {
    /// Studio dotted path, e.g. `bars.0.output`. Empty means model-wide.
    pub path: String,
    pub message: String,
}

impl FieldError {
    fn new(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }
}

/// Daemon length bounds as `(pixels, percent)` for a field kind.
fn length_range(kind: ConfigLengthKind) -> ((f64, f64), (f64, f64)) {
    let bounds = kind.bounds();
    (
        (bounds.min_pixels as f64, bounds.max_pixels as f64),
        (bounds.min_percent as f64, bounds.max_percent as f64),
    )
}

fn length_error(path: &str, kind: ConfigLengthKind, value: &Value) -> Option<String> {
    let (pixels, percent) = length_range(kind);
    match value {
        Value::Number(number) => {
            let value = number.as_f64()?;
            if !value.is_finite() || value < pixels.0 || value > pixels.1 {
                Some(format!(
                    "{path} must be finite and between {} and {}; got {value}",
                    pixels.0, pixels.1
                ))
            } else {
                None
            }
        }
        Value::String(text) => {
            let Some(raw) = text.trim().strip_suffix('%') else {
                return Some(format!(
                    "{path} must be a number or a percentage such as \"25%\"; got {text:?}"
                ));
            };
            match raw.trim().parse::<f64>() {
                Ok(value) if value.is_finite() && value >= percent.0 && value <= percent.1 => None,
                Ok(value) => Some(format!(
                    "{path} must be finite and between {} and {}; got {value}",
                    percent.0, percent.1
                )),
                Err(_) => Some(format!(
                    "{path} must be a number or a percentage such as \"25%\"; got {text:?}"
                )),
            }
        }
        _ => Some(format!(
            "{path} must be a number or a percentage such as \"25%\""
        )),
    }
}

fn output_error(value: &str) -> Option<&'static str> {
    if value.is_empty() || value.trim() != value {
        Some("must be a nonempty output name without surrounding whitespace")
    } else if value.len() > 255 || value.chars().any(char::is_control) {
        Some("must be at most 255 bytes and contain no control characters")
    } else {
        None
    }
}

fn push_unique(errors: &mut Vec<FieldError>, error: FieldError) {
    if !errors
        .iter()
        .any(|existing| existing.path == error.path && existing.message == error.message)
    {
        errors.push(error);
    }
}

/// Convert a daemon field name (`bars[0].output`, `gamepad.devices[2]`)
/// to the studio's dotted path (`bars.0.output`, `gamepad.devices.2`).
fn studio_path(daemon_field: &str) -> String {
    daemon_field.replace('[', ".").replace(']', "")
}

/// The daemon field a message is about: its first whitespace-delimited
/// token, minus any trailing punctuation added by context chains.
fn error_path(message: &str) -> String {
    let token = message.split_whitespace().next().unwrap_or("");
    let token = token.trim_end_matches([':', ',']);
    // Context chains join with ": "; a valid field never contains ':'.
    let token = token.split(':').next().unwrap_or(token);
    studio_path(token)
}

#[cfg(test)]
pub fn field_errors(model: &Value) -> Vec<FieldError> {
    field_errors_with_dir(model, Path::new("."))
}

pub fn field_errors_with_dir(model: &Value, config_dir: &Path) -> Vec<FieldError> {
    let mut errors: Vec<FieldError> = Vec::new();
    if model.is_null() {
        return errors;
    }

    // Output names are parsed as free text here so one malformed name does
    // not hide unrelated errors when the model cannot deserialize as Config.
    // Duplicate detection stays in Config::validate_all.
    for list_path in ["bars", "popup.placements"] {
        if let Some(items) = get(model, list_path).and_then(Value::as_array) {
            for (index, item) in items.iter().enumerate() {
                let path = format!("{list_path}.{index}.output");
                let output = item.get("output").and_then(Value::as_str).unwrap_or("");
                if let Some(reason) = output_error(output) {
                    push_unique(
                        &mut errors,
                        FieldError::new(
                            path.clone(),
                            format!("{list_path}[{index}].output {reason}"),
                        ),
                    );
                }
            }
        }
    }

    // Numeric bar limits are checked here as well as by the daemon. Keeping
    // these checks independent means one malformed output name cannot hide
    // errors in the same bar.
    if let Some(bars) = get(model, "bars").and_then(Value::as_array) {
        for (index, bar) in bars.iter().enumerate() {
            let prefix = format!("bars.{index}");
            let horizontal = matches!(
                bar.get("edge").and_then(Value::as_str),
                Some("top" | "bottom")
            );
            let width_max = if horizontal {
                MAX_LOGICAL_DIMENSION_PX as f64
            } else {
                MAX_BAR_THICKNESS_PX as f64
            };
            let height_max = if horizontal {
                MAX_BAR_THICKNESS_PX as f64
            } else {
                MAX_LOGICAL_DIMENSION_PX as f64
            };
            for (field, min, max) in [("width", 1.0, width_max), ("height", 1.0, height_max)] {
                if let Some(value) = bar.get(field).and_then(Value::as_f64)
                    && (!value.is_finite() || !(min..=max).contains(&value))
                {
                    push_unique(
                        &mut errors,
                        FieldError::new(
                            format!("{prefix}.{field}"),
                            format!(
                                "bars[{index}].{field} must be between {min} and {max}; got {value}"
                            ),
                        ),
                    );
                }
            }
            for (field, min, max) in [
                ("margin", 0.0, MAX_LOGICAL_DIMENSION_PX as f64),
                (
                    "offset",
                    -(MAX_LOGICAL_DIMENSION_PX as f64),
                    MAX_LOGICAL_DIMENSION_PX as f64,
                ),
            ] {
                if let Some(value) = bar.get(field).and_then(Value::as_f64)
                    && (!value.is_finite() || !(min..=max).contains(&value))
                {
                    push_unique(
                        &mut errors,
                        FieldError::new(
                            format!("{prefix}.{field}"),
                            format!(
                                "bars[{index}].{field} is outside the allowed range; got {value}"
                            ),
                        ),
                    );
                }
            }
        }
    }

    if let Some(value) = get(model, "animation.open_scale").and_then(Value::as_f64)
        && (!value.is_finite() || !(0.1..=2.0).contains(&value))
    {
        push_unique(
            &mut errors,
            FieldError::new(
                "animation.open_scale",
                format!("animation.open_scale must be between 0.1 and 2.0; got {value}"),
            ),
        );
    }

    // Theme: empty is the only free-text failure; a missing/null theme is fine.
    if let Some(theme) = get(model, "theme").and_then(Value::as_str)
        && theme.trim().is_empty()
    {
        push_unique(
            &mut errors,
            FieldError::new("theme", "theme must not be empty"),
        );
    }

    // Colours.
    for (path, _) in COLOR_FIELDS {
        if let Some(text) = get(model, path).and_then(Value::as_str)
            && let Err(reason) = StyleColor::parse(text)
        {
            push_unique(
                &mut errors,
                FieldError::new(*path, format!("style colour {reason}")),
            );
        }
    }

    // Lengths.
    for (path, kind) in LENGTH_PATHS {
        if let Some(value) = get(model, path)
            && let Some(message) = length_error(path, *kind, value)
        {
            push_unique(&mut errors, FieldError::new(*path, message));
        }
    }

    // Preserve typed numeric text in the model so it remains visible while
    // editing, but attribute parse and range failures to the exact field.
    // This keeps the global banner for model-wide failures only.
    for (path, kind, min, max) in NUMERIC_RANGES {
        let Some(value) = get(model, path) else {
            continue;
        };
        let Some(text) = value.as_str() else { continue };
        let parsed = match kind {
            NumericKind::Unsigned => text.trim().parse::<u64>().ok().map(|n| n as f64),
            NumericKind::Float => text.trim().parse::<f64>().ok(),
        };
        match parsed {
            Some(number) if number.is_finite() && (*min..=*max).contains(&number) => {}
            Some(number) => push_unique(
                &mut errors,
                FieldError::new(
                    *path,
                    format!("{path} must be between {min} and {max}; got {number}"),
                ),
            ),
            None => push_unique(
                &mut errors,
                FieldError::new(*path, format!("{path} must be a number; got {text:?}")),
            ),
        }
    }
    if let Some(items) = get(model, "popup.placements").and_then(Value::as_array) {
        for index in 0..items.len() {
            let path = format!("popup.placements.{index}.margin");
            if let Some(value) = get(model, &path)
                && let Some(message) = length_error(&path, ConfigLengthKind::Margin, value)
            {
                push_unique(&mut errors, FieldError::new(path, message));
            }
        }
    }

    // Devices: each entry must be a nonempty absolute path.
    if let Some(devices) = get(model, "gamepad.devices").and_then(Value::as_array) {
        for (index, device) in devices.iter().enumerate() {
            let text = device.as_str().unwrap_or("");
            if text.trim().is_empty() {
                push_unique(
                    &mut errors,
                    FieldError::new(
                        "gamepad.devices",
                        format!("gamepad.devices[{index}] must not be empty"),
                    ),
                );
            } else if !text.trim().starts_with('/') {
                push_unique(
                    &mut errors,
                    FieldError::new(
                        "gamepad.devices",
                        format!(
                            "gamepad.devices[{index}] must be an absolute path: {}",
                            text.trim()
                        ),
                    ),
                );
            }
        }
    }

    // Hold inputs: free-text buttons and trigger axes. The daemon accepts at
    // most two distinct inputs per hold and rejects equal hold sets.
    if let Some(layers) = get(model, "gamepad.navi.layers").and_then(Value::as_object) {
        let mut holds: Vec<(String, HashSet<niri_xmb::config::GamepadHoldInput>)> = Vec::new();
        for (name, layer) in layers {
            let label = format!("gamepad.navi.layers.{name}");
            let entries = layer.get("hold").and_then(Value::as_array);
            if entries.is_none_or(Vec::is_empty) {
                push_unique(
                    &mut errors,
                    FieldError::new(
                        format!("{label}.hold"),
                        format!("{label}.hold must name at least one button or trigger"),
                    ),
                );
            } else if entries.is_some_and(|entries| entries.len() > 2) {
                push_unique(
                    &mut errors,
                    FieldError::new(
                        format!("{label}.hold"),
                        format!("{label}.hold supports at most two inputs"),
                    ),
                );
            }
            let mut inputs = HashSet::new();
            for input in entries.into_iter().flatten() {
                let text = input.as_str().unwrap_or("");
                match niri_xmb::config::gamepad_hold_input(text) {
                    Ok(code) => {
                        if !inputs.insert(code) {
                            push_unique(
                                &mut errors,
                                FieldError::new(
                                    format!("{label}.hold"),
                                    format!("{label}.hold contains duplicate input {text:?}"),
                                ),
                            );
                        }
                    }
                    Err(error) => push_unique(
                        &mut errors,
                        FieldError::new(
                            format!("{label}.hold.{text}"),
                            format!("{label}.hold.{text}: {error:#}"),
                        ),
                    ),
                }
            }
            if !inputs.is_empty() {
                holds.push((name.clone(), inputs));
            }
        }
        for (index, (name, hold)) in holds.iter().enumerate() {
            for (other, other_hold) in &holds[index + 1..] {
                if hold == other_hold {
                    let message = format!(
                        "gamepad.navi.layers.{name} and gamepad.navi.layers.{other} hold the same inputs"
                    );
                    for layer in [name, other] {
                        push_unique(
                            &mut errors,
                            FieldError::new(
                                format!("gamepad.navi.layers.{layer}"),
                                message.clone(),
                            ),
                        );
                    }
                }
            }
        }
    }

    // Daemon semantic validation, when the model parses at all.
    let resolved = match Config::from_json_value(model, config_dir) {
        Ok(config) => Ok(config),
        Err(_) => serde_json::from_value::<Config>(model.clone()),
    };
    match resolved {
        Ok(config) => {
            for message in config.validate_all() {
                let path = error_path(&message);
                // Free-text checks above already cover these paths with the
                // same wording; keep one copy per path.
                if errors.iter().any(|error| error.path == path) {
                    continue;
                }
                push_unique(&mut errors, FieldError::new(path, message));
            }
        }
        Err(parse_error) => {
            // A field-level check above should explain this; if none does,
            // keep the failure visible instead of letting Save discover it.
            let explained = !errors.is_empty();
            if !explained {
                push_unique(
                    &mut errors,
                    FieldError::new("", format!("invalid configuration: {parse_error}")),
                );
            }
        }
    }
    errors
}

#[derive(Clone, Copy)]
enum NumericKind {
    Unsigned,
    Float,
}

const MAX_DURATION_MS_F64: f64 = MAX_DURATION_MS as f64;

const NUMERIC_RANGES: &[(&str, NumericKind, f64, f64)] = &[
    (
        "gamepad.navi.xhb.double_tap_ms",
        NumericKind::Unsigned,
        niri_xmb::config::XHB_DOUBLE_TAP_MIN_MS as f64,
        niri_xmb::config::XHB_DOUBLE_TAP_MAX_MS as f64,
    ),
    (
        "popup.follow_delay_ms",
        NumericKind::Unsigned,
        0.0,
        MAX_DURATION_MS_F64,
    ),
    (
        "peek.duration_ms",
        NumericKind::Unsigned,
        0.0,
        MAX_DURATION_MS_F64,
    ),
    (
        "peek.arm_grace_ms",
        NumericKind::Unsigned,
        0.0,
        MAX_DURATION_MS_F64,
    ),
    (
        "peek.demote_ms",
        NumericKind::Unsigned,
        0.0,
        MAX_DURATION_MS_F64,
    ),
    (
        "animation.panel_ms",
        NumericKind::Float,
        0.0,
        MAX_DURATION_MS_F64,
    ),
    (
        "animation.emphasis_ms",
        NumericKind::Float,
        0.0,
        MAX_DURATION_MS_F64,
    ),
    (
        "animation.scroll_ms",
        NumericKind::Float,
        0.0,
        MAX_DURATION_MS_F64,
    ),
    ("animation.open_scale", NumericKind::Float, 0.1, 2.0),
];

const LENGTH_PATHS: &[(&str, ConfigLengthKind)] = &[
    ("popup.width", ConfigLengthKind::Dimension),
    ("popup.height", ConfigLengthKind::Dimension),
    ("popup.canvas_width", ConfigLengthKind::Dimension),
    ("popup.canvas_height", ConfigLengthKind::Dimension),
    ("popup.fixed_x", ConfigLengthKind::Offset),
    ("popup.fixed_y", ConfigLengthKind::Offset),
];

/// First live output not already used, else the first unused conventional
/// connector name. New bars/placements are seeded with this so they are
/// valid on creation instead of failing at save time.
pub fn output_seed(used: &[String], live_outputs: &[String]) -> String {
    for candidate in live_outputs {
        if !used.iter().any(|existing| existing == candidate) {
            return candidate.clone();
        }
    }
    for candidate in ["eDP-1", "HDMI-A-1", "DP-1", "HDMI-A-2", "DP-2"] {
        if !used.iter().any(|existing| existing == candidate) {
            return candidate.to_string();
        }
    }
    let mut index = 1;
    loop {
        let candidate = format!("eDP-{index}");
        if !used.contains(&candidate) {
            return candidate;
        }
        index += 1;
    }
}

/// Validate a referenced theme with the daemon parser and semantic checks.
pub fn theme_error(theme: &str, config_path: &str) -> Option<String> {
    Config::validate_theme_reference(theme, Path::new(config_path))
        .err()
        .map(|error| format!("theme: {error:#}"))
}

pub fn default_bar(output: String) -> Value {
    json!({
        "output": output,
        "edge": "top",
        "align": "start",
        "width": 420,
        "height": 38,
        "margin": 4,
        "offset": 8,
        "allow_column_join": false,
        "show_workspace_labels": false,
        "hide_empty_workspaces": false,
        "show_capsule": true,
        "show_active_indicator": true,
        "scroll_to_switch": true,
        "scroll_wrap": true,
        "scroll_reverse": false,
        "scroll_repeat_ms": 75
    })
}

pub fn default_placement(output: String) -> Value {
    json!({"output": output, "x": "center", "y": "center", "margin": 48})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::set_json_path;

    fn errors_for(model: Value) -> Vec<FieldError> {
        field_errors(&model)
    }

    fn paths(errors: &[FieldError]) -> Vec<&str> {
        errors.iter().map(|error| error.path.as_str()).collect()
    }

    #[test]
    fn empty_bar_output_is_flagged_on_its_own_field() {
        let model = json!({"bars": [default_bar(String::new())]});
        let errors = errors_for(model);
        assert!(
            errors.iter().any(|error| error.path == "bars.0.output"
                && error.message.contains("nonempty output name")),
            "{errors:?}"
        );
    }

    #[test]
    fn trigger_axis_remap_is_valid_and_bad_names_flag_their_field() {
        let mut model = serde_json::to_value(Config::default()).unwrap();
        set_json_path(
            &mut model,
            "gamepad.navi.pointer.decel_axis",
            json!("ABS_RZ"),
        );
        set_json_path(
            &mut model,
            "gamepad.navi.pointer.accel_axis",
            json!("ABS_Z"),
        );
        assert!(
            errors_for(model.clone()).is_empty(),
            "{:?}",
            errors_for(model)
        );

        set_json_path(
            &mut model,
            "gamepad.navi.pointer.decel_axis",
            json!("ABS_X"),
        );
        let errors = errors_for(model);
        assert!(
            errors.iter().any(|error| {
                error.path == "gamepad.navi.pointer.decel_axis"
                    && error.message.contains("trigger axis")
            }),
            "{errors:?}"
        );
    }

    #[test]
    fn zero_brake_floor_is_valid_and_out_of_range_flags_its_field() {
        let mut model = serde_json::to_value(Config::default()).unwrap();
        set_json_path(
            &mut model,
            "gamepad.navi.pointer.scroll_accel.boost_cap",
            json!(100.0),
        );
        for floor in [0.0, 1.0] {
            set_json_path(
                &mut model,
                "gamepad.navi.pointer.scroll_accel.decel_floor",
                json!(floor),
            );
            let errors = errors_for(model.clone());
            assert!(errors.is_empty(), "{floor}: {errors:?}");
        }
        for floor in [-0.1, 1.1] {
            set_json_path(
                &mut model,
                "gamepad.navi.pointer.scroll_accel.decel_floor",
                json!(floor),
            );
            let errors = errors_for(model.clone());
            assert!(
                errors.iter().any(|error| {
                    error.path == "gamepad.navi.pointer.scroll_accel.decel_floor"
                        && error.message.contains("between 0 and 1")
                }),
                "{floor}: {errors:?}"
            );
        }
    }

    #[test]
    fn seeded_bar_and_placement_are_valid() {
        let model = json!({
            "bars": [default_bar(output_seed(&[], &["HDMI-A-1".into()]))],
            "popup": {"placements": [default_placement(output_seed(&[], &[]))]}
        });
        let errors = errors_for(model);
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn duplicate_outputs_are_flagged_on_the_second_item() {
        let model = json!({"bars": [default_bar("eDP-1".into()), default_bar("eDP-1".into())]});
        let errors = errors_for(model);
        assert!(paths(&errors).contains(&"bars.1.output"), "{errors:?}");
    }

    #[test]
    fn every_bad_field_is_reported_not_just_the_first() {
        let mut bar = default_bar(String::new());
        bar["width"] = json!(9000);
        let model = json!({
            "bars": [bar],
            "popup": {"width": "mostly"},
            "style": {"background": "red"},
            "animation": {"open_scale": 0.0}
        });
        let errors = errors_for(model);
        for expected in [
            "bars.0.output",
            "bars.0.width",
            "popup.width",
            "style.background",
            "animation.open_scale",
        ] {
            assert!(
                paths(&errors).contains(&expected),
                "missing {expected}: {errors:?}"
            );
        }
    }

    #[test]
    fn invalid_colour_does_not_hide_output_error() {
        let model = json!({
            "bars": [default_bar(String::new())],
            "style": {"background": "red"}
        });
        let errors = errors_for(model);
        assert!(paths(&errors).contains(&"bars.0.output"), "{errors:?}");
        assert!(paths(&errors).contains(&"style.background"), "{errors:?}");
    }

    #[test]
    fn length_kinds_use_their_daemon_ranges() {
        let model = json!({"popup": {"width": "0%", "fixed_x": "-100%", "placements": [{"output": "eDP-1", "margin": "101%"}]}});
        let errors = errors_for(model);
        assert!(paths(&errors).contains(&"popup.width"), "{errors:?}");
        assert!(!paths(&errors).contains(&"popup.fixed_x"), "{errors:?}");
        assert!(
            paths(&errors).contains(&"popup.placements.0.margin"),
            "{errors:?}"
        );
    }

    #[test]
    fn typed_numeric_text_is_reported_on_its_field() {
        let errors = errors_for(json!({
            "animation": {"panel_ms": "."},
            "peek": {"duration_ms": "70000"}
        }));
        assert!(paths(&errors).contains(&"animation.panel_ms"), "{errors:?}");
        assert!(paths(&errors).contains(&"peek.duration_ms"), "{errors:?}");
        assert!(
            errors.iter().all(|error| !error.path.is_empty()),
            "{errors:?}"
        );
    }

    #[test]
    fn output_seed_skips_used_names() {
        assert_eq!(output_seed(&["eDP-1".into()], &[]), "HDMI-A-1");
        assert_eq!(
            output_seed(&["HDMI-A-1".into()], &["HDMI-A-1".into(), "DP-3".into()]),
            "DP-3"
        );
    }

    #[test]
    fn invalid_theme_files_are_flagged() {
        assert!(
            theme_error("does-not-exist.toml", "/tmp/niri-xmb-test/config.toml")
                .is_some_and(|message| message.contains("failed to read theme"))
        );
        assert!(theme_error("", "/tmp/config.toml").is_some());

        let dir = std::env::temp_dir().join(format!("niri-xmb-theme-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.toml");
        let malformed = dir.join("malformed.toml");
        std::fs::write(&malformed, "not = [valid").unwrap();
        assert!(theme_error("malformed.toml", config_path.to_str().unwrap()).is_some());
        std::fs::write(&malformed, "title = \"missing style\"\n").unwrap();
        assert!(theme_error("malformed.toml", config_path.to_str().unwrap()).is_some());
        std::fs::write(&malformed, "[style]\nbackground = \"red\"\n").unwrap();
        assert!(theme_error("malformed.toml", config_path.to_str().unwrap()).is_some());
        std::fs::write(&malformed, "[style]\nunknown = 1\n").unwrap();
        assert!(theme_error("malformed.toml", config_path.to_str().unwrap()).is_some());
        assert!(theme_error(".", config_path.to_str().unwrap()).is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn relative_device_and_bad_hold_are_flagged() {
        let model = json!({
            "gamepad": {
                "devices": ["relative/path"],
                "navi": {"layers": {"x": {"hold": ["ABS_Y"], "bindings": {}}}}
            }
        });
        let errors = errors_for(model);
        assert!(paths(&errors).contains(&"gamepad.devices"), "{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.path == "gamepad.navi.layers.x.hold.ABS_Y"
                    && error.message.contains("only ABS_Z and ABS_RZ can be held")),
            "{errors:?}"
        );
    }

    #[test]
    fn equal_holds_are_flagged_once() {
        let model = json!({
            "gamepad": {"navi": {"layers": {
                "one": {"hold": ["BTN_TL"], "bindings": {}},
                "two": {"hold": ["BTN_TL"], "bindings": {}}
            }}}
        });
        let errors = errors_for(model);
        for layer in ["one", "two"] {
            assert!(
                errors
                    .iter()
                    .any(|error| error.path == format!("gamepad.navi.layers.{layer}")
                        && error.message.contains("hold the same inputs")),
                "{errors:?}"
            );
        }
    }
}
