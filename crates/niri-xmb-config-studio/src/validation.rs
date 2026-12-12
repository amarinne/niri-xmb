//! Inline, per-field validation for the studio model.
//!
//! The daemon is the single source of truth: a model that parses as
//! [`Config`] is checked with `Config::validate_all`, and each daemon
//! message is mapped back to the studio's dotted field path so the error
//! can be shown under the input that caused it. Free-text fields the
//! daemon would reject while parsing (colours, lengths, output names,
//! device paths, axis names) are also checked directly, so a parse
//! failure in one field never hides an error in another.

use crate::model::{COLOR_FIELDS, expand_home, get_path as get};
use niri_xmb::config::{
    ANIMATION_OPEN_SCALE_MAX, ANIMATION_OPEN_SCALE_MIN, AnimationConfig, BarConfig, BehaviorConfig,
    Config, ConfigLengthKind, GamepadConfig, MAX_BAR_SCROLL_REPEAT_MS, MAX_BAR_THICKNESS_PX,
    MAX_DURATION_MS, MAX_LOGICAL_DIMENSION_PX, PeekConfig, PopupConfig, PopupPlacement,
    StyleConfig, validate_length_json, validate_output_name,
};
use niri_xmb::draw::StyleColor;
use serde_json::{Map, Value};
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

fn length_error(path: &str, kind: ConfigLengthKind, value: &Value) -> Option<String> {
    validate_length_json(path, kind, value)
        .err()
        .map(|error| format!("{error:#}"))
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

pub fn field_errors_with_dir(model: &Value, _config_dir: &Path) -> Vec<FieldError> {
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
                if let Err(error) =
                    validate_output_name(output, &format!("{list_path}[{index}].output"))
                {
                    push_unique(&mut errors, FieldError::new(path, format!("{error:#}")));
                }
            }
        }
    }

    // Numeric bar limits are checked here as well as by the daemon. Keeping
    // these checks independent means one malformed output name cannot hide
    // errors in the same bar. Omitted `edge` defaults to `top` (horizontal).
    if let Some(bars) = get(model, "bars").and_then(Value::as_array) {
        for (index, bar) in bars.iter().enumerate() {
            let prefix = format!("bars.{index}");
            let horizontal = matches!(
                bar.get("edge").and_then(Value::as_str),
                None | Some("top" | "bottom")
            );
            let width_max = if horizontal {
                MAX_LOGICAL_DIMENSION_PX as u64
            } else {
                MAX_BAR_THICKNESS_PX as u64
            };
            let height_max = if horizontal {
                MAX_BAR_THICKNESS_PX as u64
            } else {
                MAX_LOGICAL_DIMENSION_PX as u64
            };
            for (field, min, max) in [
                ("width", 1_u64, width_max),
                ("height", 1_u64, height_max),
                ("scroll_repeat_ms", 0_u64, MAX_BAR_SCROLL_REPEAT_MS),
            ] {
                if let Some(value) = bar.get(field) {
                    validate_unsigned_value(
                        &mut errors,
                        &format!("{prefix}.{field}"),
                        &format!("bars[{index}].{field}"),
                        value,
                        min,
                        max,
                    );
                }
            }
            for (field, min, max) in [
                ("margin", 0_i64, MAX_LOGICAL_DIMENSION_PX as i64),
                (
                    "offset",
                    -(MAX_LOGICAL_DIMENSION_PX as i64),
                    MAX_LOGICAL_DIMENSION_PX as i64,
                ),
            ] {
                if let Some(value) = bar.get(field) {
                    validate_signed_value(
                        &mut errors,
                        &format!("{prefix}.{field}"),
                        &format!("bars[{index}].{field}"),
                        value,
                        min,
                        max,
                    );
                }
            }
        }
    }

    if let Some(value) = get(model, "animation.open_scale").and_then(Value::as_f64) {
        let scale = value as f32;
        if !value.is_finite()
            || !scale.is_finite()
            || !(ANIMATION_OPEN_SCALE_MIN..=ANIMATION_OPEN_SCALE_MAX).contains(&scale)
        {
            push_unique(
                &mut errors,
                FieldError::new(
                    "animation.open_scale",
                    format!(
                        "animation.open_scale must be between {ANIMATION_OPEN_SCALE_MIN} and {ANIMATION_OPEN_SCALE_MAX}; got {value}"
                    ),
                ),
            );
        }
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
    // editing, and also validate JSON numbers so an unrelated parse error
    // cannot hide range violations on these fields.
    for (path, range) in NUMERIC_RANGES {
        let Some(value) = get(model, path) else {
            continue;
        };
        match range {
            NumericRange::Unsigned { min, max } => {
                validate_unsigned_value(&mut errors, path, path, value, *min, *max);
            }
            NumericRange::Float32 { min, max } => {
                validate_f32_value(&mut errors, path, path, value, *min, *max);
            }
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

    // Validate this independently so malformed numeric text elsewhere cannot
    // hide an activator or name error while the user edits it.
    if let Some(value) = get(model, "gamepad.navi.modset")
        && let Ok(sets) =
            serde_json::from_value::<Vec<niri_xmb::config::GamepadModsetConfig>>(value.clone())
    {
        for message in niri_xmb::config::validate_modsets(&sets) {
            push_unique(&mut errors, FieldError::new(error_path(&message), message));
        }
    }

    // Daemon semantic validation against the effective draft model without
    // re-merging the old on-disk theme over pending `[style]` edits. Theme
    // reference/file validation stays in `validation::theme_error`.
    let resolved = match Config::from_effective_json_value(model) {
        Ok(config) => Ok(config),
        Err(_) => serde_json::from_value::<Config>(model.clone()).map(|mut config| {
            config.reconcile_legacy_switches();
            config
        }),
    };
    match resolved {
        Ok(config) => {
            collect_daemon_errors(&config, &mut errors);
        }
        Err(parse_error) => {
            recover_partial_config_errors(model, &mut errors, &parse_error);
        }
    }
    errors
}

fn collect_daemon_errors(config: &Config, errors: &mut Vec<FieldError>) {
    for message in config.validate_all() {
        let path = error_path(&message);
        // Free-text checks above already cover these paths with the
        // same wording; keep one copy per path.
        if errors.iter().any(|error| error.path == path) {
            continue;
        }
        push_unique(errors, FieldError::new(path, message));
    }
}

fn validate_unsigned_value(
    errors: &mut Vec<FieldError>,
    studio_path: &str,
    daemon_label: &str,
    value: &Value,
    min: u64,
    max: u64,
) {
    match value {
        Value::String(text) => match text.trim().parse::<u64>() {
            Ok(number) if (min..=max).contains(&number) => {}
            Ok(number) => push_unique(
                errors,
                FieldError::new(
                    studio_path,
                    format!("{daemon_label} must be between {min} and {max}; got {number}"),
                ),
            ),
            Err(_) => push_unique(
                errors,
                FieldError::new(
                    studio_path,
                    format!("{daemon_label} must be a number; got {text:?}"),
                ),
            ),
        },
        Value::Number(number) => {
            if let Some(u) = number.as_u64() {
                if !(min..=max).contains(&u) {
                    push_unique(
                        errors,
                        FieldError::new(
                            studio_path,
                            format!("{daemon_label} must be between {min} and {max}; got {u}"),
                        ),
                    );
                }
            } else {
                push_unique(
                    errors,
                    FieldError::new(
                        studio_path,
                        format!("{daemon_label} must be between {min} and {max}; got {number}"),
                    ),
                );
            }
        }
        _ => {}
    }
}

fn validate_signed_value(
    errors: &mut Vec<FieldError>,
    studio_path: &str,
    daemon_label: &str,
    value: &Value,
    min: i64,
    max: i64,
) {
    match value {
        Value::String(text) => match text.trim().parse::<i64>() {
            Ok(number) if (min..=max).contains(&number) => {}
            Ok(number) => push_unique(
                errors,
                FieldError::new(
                    studio_path,
                    format!("{daemon_label} must be between {min} and {max}; got {number}"),
                ),
            ),
            Err(_) => push_unique(
                errors,
                FieldError::new(
                    studio_path,
                    format!("{daemon_label} must be a number; got {text:?}"),
                ),
            ),
        },
        Value::Number(number) => {
            if let Some(i) = number.as_i64() {
                if !(min..=max).contains(&i) {
                    push_unique(
                        errors,
                        FieldError::new(
                            studio_path,
                            format!("{daemon_label} must be between {min} and {max}; got {i}"),
                        ),
                    );
                }
            } else {
                push_unique(
                    errors,
                    FieldError::new(
                        studio_path,
                        format!("{daemon_label} must be between {min} and {max}; got {number}"),
                    ),
                );
            }
        }
        _ => {}
    }
}

fn validate_f32_value(
    errors: &mut Vec<FieldError>,
    studio_path: &str,
    daemon_label: &str,
    value: &Value,
    min: f32,
    max: f32,
) {
    match value {
        Value::String(text) => match text.trim().parse::<f32>() {
            Ok(number) if number.is_finite() && (min..=max).contains(&number) => {}
            Ok(number) => push_unique(
                errors,
                FieldError::new(
                    studio_path,
                    format!("{daemon_label} must be between {min} and {max}; got {number}"),
                ),
            ),
            Err(_) => push_unique(
                errors,
                FieldError::new(
                    studio_path,
                    format!("{daemon_label} must be a number; got {text:?}"),
                ),
            ),
        },
        Value::Number(number) => {
            let Some(float) = number.as_f64() else {
                return;
            };
            let narrowed = float as f32;
            if !float.is_finite() || !narrowed.is_finite() || !(min..=max).contains(&narrowed) {
                push_unique(
                    errors,
                    FieldError::new(
                        studio_path,
                        format!("{daemon_label} must be between {min} and {max}; got {float}"),
                    ),
                );
            }
        }
        _ => {}
    }
}

fn path_handled_by_direct_checks(path: &str) -> bool {
    NUMERIC_RANGES
        .iter()
        .any(|(candidate, _)| *candidate == path)
        || LENGTH_PATHS.iter().any(|(candidate, _)| *candidate == path)
        || COLOR_FIELDS.iter().any(|(candidate, _)| *candidate == path)
}

fn has_error_under_section(errors: &[FieldError], section: &str) -> bool {
    let prefix = format!("{section}.");
    errors
        .iter()
        .any(|error| error.path == section || error.path.starts_with(&prefix))
}

fn insert_relative_path(root: &mut Value, relative: &str, value: Value) {
    let parts: Vec<&str> = relative.split('.').collect();
    if parts.is_empty() {
        return;
    }
    let mut cursor = root;
    for part in &parts[..parts.len() - 1] {
        if !cursor.is_object() {
            *cursor = Value::Object(Map::new());
        }
        cursor = cursor
            .as_object_mut()
            .expect("object")
            .entry((*part).to_string())
            .or_insert_with(|| Value::Object(Map::new()));
    }
    if !cursor.is_object() {
        *cursor = Value::Object(Map::new());
    }
    cursor
        .as_object_mut()
        .expect("object")
        .insert(parts[parts.len() - 1].to_string(), value);
}

fn collect_object_leaves<'a>(prefix: &str, value: &'a Value, out: &mut Vec<(String, &'a Value)>) {
    if let Some(map) = value.as_object() {
        if map.is_empty() && !prefix.is_empty() {
            out.push((prefix.to_string(), value));
            return;
        }
        for (key, child) in map {
            let next = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            if child.is_object() {
                collect_object_leaves(&next, child, out);
            } else {
                out.push((next, child));
            }
        }
    } else if !prefix.is_empty() {
        out.push((prefix.to_string(), value));
    }
}

/// Deserialize one config section; on parse failure, probe each leaf against a
/// clean default section so invalid fields are attributed to their exact path
/// and valid sibling fields still reach `Config::validate_all()`.
fn recover_section<T: Default>(
    section: &str,
    value: Option<&Value>,
    default_json: Value,
    parse: impl Fn(Value) -> Result<T, serde_json::Error>,
    errors: &mut Vec<FieldError>,
    unexplained: &mut bool,
) -> T {
    let Some(raw) = value else {
        return T::default();
    };
    if let Ok(parsed) = parse(raw.clone()) {
        return parsed;
    }
    let mut sanitized = default_json.clone();
    let mut leaves = Vec::new();
    collect_object_leaves("", raw, &mut leaves);
    let mut attributed_here = false;
    for (relative, leaf) in leaves {
        let full_path = format!("{section}.{relative}");
        if errors.iter().any(|error| error.path == full_path) {
            attributed_here = true;
            continue;
        }
        let mut trial = default_json.clone();
        insert_relative_path(&mut trial, &relative, leaf.clone());
        match parse(trial) {
            Ok(_) => {
                insert_relative_path(&mut sanitized, &relative, leaf.clone());
            }
            Err(leaf_error) => {
                attributed_here = true;
                if !path_handled_by_direct_checks(&full_path) {
                    push_unique(
                        errors,
                        FieldError::new(full_path.clone(), format!("{full_path}: {leaf_error}")),
                    );
                    *unexplained = true;
                }
            }
        }
    }
    if !attributed_here && !has_error_under_section(errors, section) {
        *unexplained = true;
    }
    parse(sanitized).unwrap_or_default()
}

fn recover_partial_config_errors(
    model: &Value,
    errors: &mut Vec<FieldError>,
    parse_error: &serde_json::Error,
) {
    let mut unexplained = false;
    let mut partial = Config::default();

    if let Some(value) = model.get("bars_enabled") {
        match serde_json::from_value::<bool>(value.clone()) {
            Ok(flag) => partial.bars_enabled = flag,
            Err(err) => push_unique(
                errors,
                FieldError::new("bars_enabled", format!("bars_enabled: {err}")),
            ),
        }
    }
    if let Some(value) = model.get("theme") {
        match serde_json::from_value::<Option<String>>(value.clone()) {
            Ok(theme) => partial.theme = theme,
            Err(err) => push_unique(errors, FieldError::new("theme", format!("theme: {err}"))),
        }
    }
    if let Some(bars) = model.get("bars") {
        match serde_json::from_value::<Vec<BarConfig>>(bars.clone()) {
            Ok(parsed) => partial.bars = parsed,
            Err(_) => {
                if let Some(items) = bars.as_array() {
                    let bar_default = serde_json::to_value(BarConfig::default())
                        .unwrap_or_else(|_| Value::Object(Map::new()));
                    let mut parsed_bars = Vec::new();
                    for (index, item) in items.iter().enumerate() {
                        let bar = recover_section(
                            &format!("bars.{index}"),
                            Some(item),
                            bar_default.clone(),
                            serde_json::from_value::<BarConfig>,
                            errors,
                            &mut unexplained,
                        );
                        parsed_bars.push(bar);
                    }
                    partial.bars = parsed_bars;
                } else {
                    unexplained = true;
                }
            }
        }
    }
    partial.popup = recover_section(
        "popup",
        model.get("popup"),
        serde_json::to_value(PopupConfig::default()).unwrap_or_else(|_| Value::Object(Map::new())),
        serde_json::from_value::<PopupConfig>,
        errors,
        &mut unexplained,
    );
    partial.peek = recover_section(
        "peek",
        model.get("peek"),
        serde_json::to_value(PeekConfig::default()).unwrap_or_else(|_| Value::Object(Map::new())),
        serde_json::from_value::<PeekConfig>,
        errors,
        &mut unexplained,
    );
    partial.animation = recover_section(
        "animation",
        model.get("animation"),
        serde_json::to_value(AnimationConfig::default())
            .unwrap_or_else(|_| Value::Object(Map::new())),
        serde_json::from_value::<AnimationConfig>,
        errors,
        &mut unexplained,
    );
    partial.style = recover_section(
        "style",
        model.get("style"),
        serde_json::to_value(StyleConfig::default()).unwrap_or_else(|_| Value::Object(Map::new())),
        serde_json::from_value::<StyleConfig>,
        errors,
        &mut unexplained,
    );
    partial.behavior = recover_section(
        "behavior",
        model.get("behavior"),
        serde_json::to_value(BehaviorConfig::default())
            .unwrap_or_else(|_| Value::Object(Map::new())),
        serde_json::from_value::<BehaviorConfig>,
        errors,
        &mut unexplained,
    );
    partial.gamepad = recover_section(
        "gamepad",
        model.get("gamepad"),
        serde_json::to_value(GamepadConfig::default())
            .unwrap_or_else(|_| Value::Object(Map::new())),
        serde_json::from_value::<GamepadConfig>,
        errors,
        &mut unexplained,
    );

    partial.reconcile_legacy_switches();
    collect_daemon_errors(&partial, errors);

    if unexplained || errors.is_empty() {
        push_unique(
            errors,
            FieldError::new("", format!("invalid configuration: {parse_error}")),
        );
    }
}

#[derive(Clone, Copy)]
enum NumericRange {
    Unsigned { min: u64, max: u64 },
    Float32 { min: f32, max: f32 },
}

const MAX_DURATION_MS_F32: f32 = MAX_DURATION_MS as f32;

const NUMERIC_RANGES: &[(&str, NumericRange)] = &[
    (
        "gamepad.navi.xhb.tap_ms",
        NumericRange::Unsigned {
            min: niri_xmb::config::XHB_TAP_MIN_MS,
            max: niri_xmb::config::XHB_TAP_MAX_MS,
        },
    ),
    (
        "popup.follow_delay_ms",
        NumericRange::Unsigned {
            min: 0,
            max: MAX_DURATION_MS,
        },
    ),
    (
        "peek.duration_ms",
        NumericRange::Unsigned {
            min: 0,
            max: MAX_DURATION_MS,
        },
    ),
    (
        "peek.click_through_delay_ms",
        NumericRange::Unsigned {
            min: 0,
            max: MAX_DURATION_MS,
        },
    ),
    (
        "peek.pointer_leave_delay_ms",
        NumericRange::Unsigned {
            min: 0,
            max: MAX_DURATION_MS,
        },
    ),
    (
        "animation.panel_ms",
        NumericRange::Float32 {
            min: 0.0,
            max: MAX_DURATION_MS_F32,
        },
    ),
    (
        "animation.emphasis_ms",
        NumericRange::Float32 {
            min: 0.0,
            max: MAX_DURATION_MS_F32,
        },
    ),
    (
        "animation.scroll_ms",
        NumericRange::Float32 {
            min: 0.0,
            max: MAX_DURATION_MS_F32,
        },
    ),
    (
        "animation.open_scale",
        NumericRange::Float32 {
            min: ANIMATION_OPEN_SCALE_MIN,
            max: ANIMATION_OPEN_SCALE_MAX,
        },
    ),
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
    let expanded = expand_home(config_path);
    Config::validate_theme_reference(theme, &expanded)
        .err()
        .map(|error| format!("theme: {error:#}"))
}

pub fn default_bar(output: String) -> Value {
    serde_json::to_value(BarConfig {
        output,
        ..BarConfig::default()
    })
    .expect("BarConfig serializes to JSON")
}

pub fn default_placement(output: String) -> Value {
    serde_json::to_value(PopupPlacement {
        output,
        ..PopupPlacement::default()
    })
    .expect("PopupPlacement serializes to JSON")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::set_json_path;
    use serde_json::json;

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
    fn relative_device_and_bad_modset_are_flagged() {
        let model = json!({
            "gamepad": {
                "devices": ["relative/path"],
                "navi": {"modset": [{"name": "Custom", "activator": ["ABS_Y"], "bindings": {}}]}
            }
        });
        let errors = errors_for(model);
        assert!(paths(&errors).contains(&"gamepad.devices"), "{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.path == "gamepad.navi.modset.0.activator"
                    && error.message.contains("only ABS_Z and ABS_RZ can be held")),
            "{errors:?}"
        );
    }

    #[test]
    fn equal_and_multi_modset_activators_are_flagged_at_the_input() {
        let model = json!({"gamepad": {"navi": {"modset": [
            {"name": "One", "activator": ["BTN_TL"], "bindings": {}},
            {"name": "Two", "activator": ["310"], "bindings": {}},
            {"name": "Multi", "activator": ["BTN_TR", "ABS_Z"], "bindings": {}}
        ]}}});
        let errors = errors_for(model);
        assert!(
            errors
                .iter()
                .any(|error| error.path == "gamepad.navi.modset.1.activator"
                    && error.message.contains("activator must be unique")),
            "{errors:?}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.path == "gamepad.navi.modset.2.activator"
                    && error
                        .message
                        .contains("must contain exactly 1 button or trigger axis")),
            "{errors:?}"
        );
    }

    #[test]
    fn invalid_numeric_text_does_not_hide_modset_errors_or_change_daemon_wording() {
        let mut config = Config::default();
        config.gamepad.navi.modset[0].name = "Same".into();
        config.gamepad.navi.modset[1].name = "Same".into();
        config.gamepad.navi.modset[1].activator = vec!["ABS_X".into()];
        let messages = config.validate_all();
        let mut model = serde_json::to_value(config).unwrap();
        model["gamepad"]["navi"]["xhb"]["tap_ms"] = json!("invalid");
        let errors = field_errors(&model);
        for path in [
            "gamepad.navi.modset.1.name",
            "gamepad.navi.modset.1.activator",
        ] {
            assert!(
                errors
                    .iter()
                    .any(|error| error.path == path && messages.contains(&error.message)),
                "{errors:?}"
            );
        }
        assert!(
            errors
                .iter()
                .any(|error| error.path == "gamepad.navi.xhb.tap_ms")
        );
    }

    #[test]
    fn animation_open_scale_validates_bounds_at_daemon_f32_precision() {
        for valid_number in [json!(0.1), json!(2.0)] {
            let mut model = serde_json::to_value(Config::default()).unwrap();
            set_json_path(&mut model, "animation.open_scale", valid_number.clone());
            let errors = field_errors(&model);
            assert!(
                errors.is_empty(),
                "expected {valid_number:?} to pass full validation, got {errors:?}"
            );
        }
        for valid_text in [json!("0.1"), json!("2.0")] {
            let mut model = serde_json::to_value(Config::default()).unwrap();
            set_json_path(&mut model, "animation.open_scale", valid_text.clone());
            let errors = field_errors(&model);
            assert!(
                errors
                    .iter()
                    .all(|error| error.path != "animation.open_scale"),
                "expected {valid_text:?} not to produce a field error, got {errors:?}"
            );
        }
        for invalid in [json!(0.09), json!("0.09"), json!(2.01), json!("2.01")] {
            let mut model = serde_json::to_value(Config::default()).unwrap();
            set_json_path(&mut model, "animation.open_scale", invalid.clone());
            let errors = field_errors(&model);
            assert!(
                errors
                    .iter()
                    .any(|error| error.path == "animation.open_scale"),
                "expected {invalid:?} to fail validation, got {errors:?}"
            );
        }
    }

    #[test]
    fn theme_owned_numeric_style_edits_are_not_masked_by_on_disk_theme() {
        let dir =
            std::env::temp_dir().join(format!("niri-xmb-val-theme-numeric-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("themes")).unwrap();
        std::fs::write(
            dir.join("themes/t.toml"),
            "[style]\ndim_alpha = 0.5\npanel_radius = 16.0\n",
        )
        .unwrap();

        let mut model = serde_json::to_value(Config::default()).unwrap();
        model["theme"] = json!("themes/t.toml");
        model["style"]["dim_alpha"] = json!(5.0);
        model["style"]["panel_radius"] = json!(9999.0);

        let errors = field_errors_with_dir(&model, &dir);
        assert!(
            paths(&errors).contains(&"style.dim_alpha"),
            "invalid theme-owned dim_alpha must be flagged: {errors:?}"
        );
        assert!(
            paths(&errors).contains(&"style.panel_radius"),
            "invalid theme-owned panel_radius must be flagged: {errors:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn omitted_bar_edge_defaults_horizontal_and_scroll_repeat_and_mixed_parse_errors_report() {
        // Bar omitting `edge` defaults to `top` (horizontal): width up to 8192 is valid,
        // height > 512 is invalid; scroll_repeat_ms and string drafts are also checked.
        let model = json!({
            "bars": [{
                "output": "DP-1",
                "width": 1000,
                "height": 600,
                "scroll_repeat_ms": 9999
            }]
        });
        let errors = errors_for(model);
        assert!(!paths(&errors).contains(&"bars.0.width"), "{errors:?}");
        assert!(paths(&errors).contains(&"bars.0.height"), "{errors:?}");
        assert!(
            paths(&errors).contains(&"bars.0.scroll_repeat_ms"),
            "{errors:?}"
        );

        // Mixed invalid inputs: one parse error in animation.panel_ms must not
        // swallow an unrelated parse error in behavior.drag_threshold or a
        // semantic range error in style.panel_radius or peek.duration_ms.
        let mut mixed = serde_json::to_value(Config::default()).unwrap();
        set_json_path(&mut mixed, "animation.panel_ms", json!("."));
        set_json_path(&mut mixed, "behavior.drag_threshold", json!("not-a-number"));
        set_json_path(&mut mixed, "style.panel_radius", json!(9999.0));
        set_json_path(&mut mixed, "peek.duration_ms", json!(999_999));
        let errors = errors_for(mixed);
        for expected in [
            "animation.panel_ms",
            "behavior.drag_threshold",
            "style.panel_radius",
            "peek.duration_ms",
        ] {
            assert!(
                paths(&errors).contains(&expected),
                "missing {expected} in {errors:?}"
            );
        }
    }
}
