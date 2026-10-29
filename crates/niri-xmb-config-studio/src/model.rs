//! Pure config-value helpers used by the editor; `StudioApp` remains their state owner.

use anyhow::{Context, Result};
use niri_xmb::config::ConfigLengthBounds;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LengthUnit {
    Pixels,
    Percent,
}

impl LengthUnit {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Pixels => "px",
            Self::Percent => "%",
        }
    }
}

pub(super) fn parse_length_value(value: &Value) -> (LengthUnit, String, Option<f64>) {
    match value {
        Value::String(text) if text.trim_end().ends_with('%') => {
            let number = text.trim_end().trim_end_matches('%').trim().to_string();
            (LengthUnit::Percent, number.clone(), number.parse().ok())
        }
        Value::String(text) => {
            let number = text.clone();
            (
                LengthUnit::Pixels,
                number.clone(),
                number.trim().parse().ok(),
            )
        }
        Value::Number(number) => {
            let number = format_numeric_number(number);
            (LengthUnit::Pixels, number.clone(), number.parse().ok())
        }
        _ => (LengthUnit::Pixels, String::new(), None),
    }
}

pub(super) fn format_length_value(unit: LengthUnit, number: &str) -> Value {
    match unit {
        LengthUnit::Pixels => number
            .trim()
            .parse::<f64>()
            .map_or_else(|_| Value::String(number.to_string()), |value| json!(value)),
        LengthUnit::Percent => Value::String(format!("{}%", number.trim())),
    }
}

pub(super) fn format_numeric_number(number: &serde_json::Number) -> String {
    if let Some(integer) = number.as_i64() {
        return integer.to_string();
    }
    if let Some(integer) = number.as_u64() {
        return integer.to_string();
    }
    if let Some(value) = number.as_f64()
        && value.is_finite()
        && value.fract() == 0.0
    {
        return format!("{value:.0}");
    }
    number.to_string()
}

pub(super) fn numeric_value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => format_numeric_number(number),
        _ => "0".to_string(),
    }
}

pub(super) fn format_f64_editor_value(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

pub(super) fn toggle_length_value(
    unit: LengthUnit,
    value: f64,
    reference_extent: Option<f64>,
    bounds: ConfigLengthBounds,
) -> (LengthUnit, f64) {
    let next = match unit {
        LengthUnit::Pixels => LengthUnit::Percent,
        LengthUnit::Percent => LengthUnit::Pixels,
    };
    let converted = reference_extent
        .filter(|extent| extent.is_finite() && *extent > 0.0)
        .map_or(value, |extent| match (unit, next) {
            (LengthUnit::Pixels, LengthUnit::Percent) => value / extent * 100.0,
            (LengthUnit::Percent, LengthUnit::Pixels) => value * extent / 100.0,
            _ => value,
        });
    let (min, max) = match next {
        LengthUnit::Pixels => (bounds.min_pixels as f64, bounds.max_pixels as f64),
        LengthUnit::Percent => (bounds.min_percent as f64, bounds.max_percent as f64),
    };
    let value = if reference_extent.is_some() {
        converted.clamp(min, max)
    } else {
        converted
    };
    (next, value)
}

pub(super) fn length_slider_bounds(bounds: ConfigLengthBounds, unit: LengthUnit) -> (f64, f64) {
    let (min, max) = match unit {
        LengthUnit::Pixels => (bounds.min_pixels as f64, bounds.max_pixels as f64),
        LengthUnit::Percent => (bounds.min_percent as f64, bounds.max_percent as f64),
    };
    // Keep the common range easy to scan while retaining the complete daemon
    // range in the editable DragValue.
    let min = if min < 0.0 { min.max(-1200.0) } else { min };
    let max = if max > 1200.0 { max.min(1200.0) } else { max };
    (min.min(max), max.max(min))
}

#[cfg(test)]
mod tests {
    use super::*;
    use niri_xmb::config::config_length_bounds;
    #[test]
    fn length_values_parse_pixels_and_percent() {
        assert_eq!(
            parse_length_value(&json!(320)),
            (LengthUnit::Pixels, "320".to_string(), Some(320.0))
        );
        assert_eq!(
            parse_length_value(&json!("25%")),
            (LengthUnit::Percent, "25".to_string(), Some(25.0))
        );
    }

    #[test]
    fn length_values_format_without_changing_static_pixel_fields() {
        assert_eq!(format_length_value(LengthUnit::Pixels, "320"), json!(320.0));
        assert_eq!(format_length_value(LengthUnit::Percent, "25"), json!("25%"));
    }

    #[test]
    fn length_unit_toggle_round_trips_with_live_extent() {
        let bounds = config_length_bounds("popup.width").unwrap();
        let (unit, percent) = toggle_length_value(LengthUnit::Pixels, 960.0, Some(1920.0), bounds);
        assert_eq!(unit, LengthUnit::Percent);
        assert!((percent - 50.0).abs() < f64::EPSILON);
        let (unit, pixels) = toggle_length_value(unit, percent, Some(1920.0), bounds);
        assert_eq!(unit, LengthUnit::Pixels);
        assert!((pixels - 960.0).abs() < f64::EPSILON);
    }

    #[test]
    fn length_unit_toggle_without_extent_keeps_the_magnitude() {
        let bounds = config_length_bounds("popup.width").unwrap();
        let (unit, value) = toggle_length_value(LengthUnit::Pixels, 320.0, None, bounds);
        assert_eq!(unit, LengthUnit::Percent);
        assert_eq!(value, 320.0);
    }
}

pub(super) fn map_len(value: &Value) -> usize {
    value.as_object().map_or(0, |map| map.len())
}

pub(super) fn array_len(value: &Value) -> usize {
    value.as_array().map_or(0, Vec::len)
}

/// Colour fields edited by the studio and validated by `validation`. One
/// list keeps the editor and the validator from drifting apart.
pub(super) const COLOR_FIELDS: &[(&str, &str)] = &[
    ("style.background", "Background"),
    ("style.background_end", "Background end"),
    ("style.surface", "Surface"),
    ("style.surface_hover", "Surface hover"),
    ("style.border", "Border"),
    ("style.border_soft", "Soft border"),
    ("style.accent", "Accent"),
    ("style.selection_border", "Selection"),
    ("style.text", "Text"),
    ("style.muted", "Muted"),
    ("style.urgent", "Urgent"),
    ("style.shadow", "Shadow"),
    ("style.floating_backing", "Floating backing"),
];

pub(super) fn get_path<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = value;
    for part in path.split('.') {
        if let Ok(index) = part.parse::<usize>() {
            current = current.as_array()?.get(index)?;
        } else {
            current = current.as_object()?.get(part)?;
        }
    }
    Some(current)
}

pub(super) fn set_json_path(value: &mut Value, path: &str, next: Value) {
    let parts = path.split('.').collect::<Vec<_>>();
    let mut current = value;
    for part in &parts[..parts.len().saturating_sub(1)] {
        if let Ok(index) = part.parse::<usize>() {
            let Some(array) = current.as_array_mut() else {
                return;
            };
            if array.len() <= index {
                array.resize(index + 1, Value::Null);
            }
            current = &mut array[index];
        } else {
            let Some(object) = current.as_object_mut() else {
                return;
            };
            current = object
                .entry((*part).to_string())
                .or_insert_with(|| Value::Object(Map::new()));
        }
    }
    if let Some(last) = parts.last() {
        if let Ok(index) = last.parse::<usize>() {
            if let Some(array) = current.as_array_mut() {
                if array.len() <= index {
                    array.resize(index + 1, Value::Null);
                }
                array[index] = next;
            }
        } else if let Some(object) = current.as_object_mut() {
            object.insert((*last).to_string(), next);
        }
    }
}

pub(super) fn parse_number_value(text: &str) -> Value {
    text.trim()
        .parse::<f64>()
        .map_or_else(|_| Value::String(text.to_string()), |value| json!(value))
}

pub(super) fn parse_unsigned_value(text: &str) -> Value {
    text.trim()
        .parse::<u64>()
        .map_or_else(|_| Value::String(text.to_string()), |value| json!(value))
}

pub(super) fn parse_signed_value(text: &str) -> Value {
    text.trim()
        .parse::<i64>()
        .map_or_else(|_| Value::String(text.to_string()), |value| json!(value))
}

#[derive(Default)]
pub(super) struct Patch {
    pub(super) set: Map<String, Value>,
    pub(super) remove: Vec<String>,
}

impl Patch {
    pub(super) fn is_empty(&self) -> bool {
        self.set.is_empty() && self.remove.is_empty()
    }

    pub(super) fn to_json(&self) -> Value {
        json!({"set": self.set, "remove": self.remove})
    }
}

pub(super) fn compute_patch(before: &Value, after: &Value) -> Patch {
    let mut patch = Patch::default();
    diff(before, after, "", &mut patch);
    patch
}

fn diff(before: &Value, after: &Value, path: &str, patch: &mut Patch) {
    if before == after {
        return;
    }
    if after.is_null() {
        if !path.is_empty() {
            patch.remove.push(path.to_string());
        }
        return;
    }
    if before.is_array() || after.is_array() {
        patch.set.insert(path.to_string(), after.clone());
        return;
    }
    if let (Some(before), Some(after)) = (before.as_object(), after.as_object()) {
        let keys = before
            .keys()
            .chain(after.keys())
            .cloned()
            .collect::<BTreeSet<_>>();
        for key in keys {
            let child = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            let old = before.get(&key);
            let new = after.get(&key);
            if path == "gamepad.navi.layers"
                || path == "gamepad.buttons"
                || path == "gamepad.navi.bindings"
                || path.ends_with(".bindings")
            {
                if new.is_none() {
                    patch.remove.push(child);
                } else if old != new {
                    patch.set.insert(child, new.cloned().unwrap_or(Value::Null));
                }
            } else {
                diff(
                    old.unwrap_or(&Value::Null),
                    new.unwrap_or(&Value::Null),
                    &child,
                    patch,
                );
            }
        }
        return;
    }
    patch.set.insert(path.to_string(), after.clone());
}

/// Expand a leading `~` against `$HOME` for filesystem access. A bare `~`,
/// `~/x` and `~x` all expand; anything else is returned unchanged.
pub(super) fn expand_home(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    let value = path.to_string_lossy();
    if let Some(rest) = value.strip_prefix('~') {
        dirs_home().join(rest.trim_start_matches('/'))
    } else {
        path.to_path_buf()
    }
}

/// Fallbacks taken from the daemon's own `Default` impls, so the studio
/// never keeps a second copy of a trigger or pointer tuning default.
pub(crate) mod defaults {
    use niri_xmb::config::{GamepadPointerAccelConfig, GamepadPointerConfig};

    pub(crate) fn trigger_deadzone() -> f64 {
        f64::from(GamepadPointerConfig::default().trigger_deadzone)
    }

    pub(crate) fn trigger_curve() -> f64 {
        f64::from(GamepadPointerConfig::default().trigger_curve)
    }

    /// Analog axis threshold used when a layer or new hold axis is seeded.
    pub(crate) fn trigger_threshold() -> f64 {
        f64::from(GamepadPointerConfig::default().trigger_threshold)
    }

    pub(crate) fn pointer_accel() -> GamepadPointerAccelConfig {
        GamepadPointerAccelConfig::default()
    }

    pub(crate) fn scroll_accel() -> GamepadPointerAccelConfig {
        GamepadPointerConfig::default().scroll_accel
    }
}

pub(super) fn dirs_home() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub(super) fn default_niri_xmb() -> String {
    let installed = dirs_home().join(".local/bin/niri-xmb");
    if installed.is_file() {
        installed.display().to_string()
    } else {
        "target/debug/niri-xmb".into()
    }
}

pub(super) fn get_path_mut<'a>(value: &'a mut Value, path: &str) -> Option<&'a mut Value> {
    let mut current = value;
    for part in path.split('.') {
        current = current.as_object_mut()?.get_mut(part)?;
    }
    Some(current)
}

pub(super) fn remove_map_key(model: &mut Value, path: &str, code: &str) {
    if let Some(map) = get_path_mut(model, path).and_then(Value::as_object_mut) {
        map.remove(code);
    }
}

pub(super) fn set_map_value(model: &mut Value, path: &str, code: &str, action: &str) {
    ensure_object_path(model, path).insert(code.to_string(), Value::String(action.to_string()));
}

pub(super) fn binding_path(context: &str) -> String {
    match context {
        "base" => "gamepad.navi.bindings".to_string(),
        "xmb" => "gamepad.buttons".to_string(),
        layer => format!("gamepad.navi.layers.{layer}.bindings"),
    }
}

pub(super) fn ensure_object_path<'a>(
    value: &'a mut Value,
    path: &str,
) -> &'a mut Map<String, Value> {
    let mut current = value;
    for part in path.split('.') {
        if current.as_object().is_none() {
            *current = Value::Object(Map::new());
        }
        current = current
            .as_object_mut()
            .expect("object")
            .entry(part.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
    }
    current.as_object_mut().expect("object")
}

pub(super) fn load_config(niri_xmb: &Path, payload: &Value) -> Value {
    let path = payload.get("path").and_then(Value::as_str).unwrap_or("");
    let path = expand_home(path);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            return json!({"ok": false, "error": format!("{}: {error}", path.display())});
        }
    };
    match run_niri(
        niri_xmb,
        &["--config", &path.to_string_lossy(), "config-json"],
    ) {
        Ok(output) => match serde_json::from_str::<Value>(&output) {
            Ok(config) => json!({
                "ok": true,
                "path": path.display().to_string(),
                "text": text,
                "sha256": sha256(&text),
                "config": config,
            }),
            Err(error) => {
                json!({"ok": false, "error": format!("config-json returned invalid JSON: {error}")})
            }
        },
        Err(error) => json!({"ok": false, "error": error}),
    }
}

pub(super) fn validate_patch(niri_xmb: &Path, payload: &Value, save: bool) -> Value {
    let Some(path) = payload.get("path").and_then(Value::as_str) else {
        return json!({"ok": false, "error": "missing path"});
    };
    let path = expand_home(path);
    let current = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            return json!({"ok": false, "error": format!("{}: {error}", path.display())});
        }
    };
    if let Some(expected) = payload.get("sha256").and_then(Value::as_str)
        && sha256(&current) != expected
    {
        return json!({
            "ok": false,
            "conflict": true,
            "error": "config changed on disk since it was loaded; reload before saving",
        });
    }
    let Some(patch) = payload.get("patch") else {
        return json!({"ok": false, "error": "missing patch"});
    };
    let candidate = match apply_patch(&current, patch) {
        Ok(candidate) => candidate,
        Err(error) => return json!({"ok": false, "error": error.to_string()}),
    };
    let temp = temp_path(&path);
    let _ = fs::remove_file(&temp);
    if let Err(error) = write_and_validate(niri_xmb, &temp, &candidate) {
        let _ = fs::remove_file(&temp);
        return json!({"ok": false, "error": error, "candidate": candidate});
    }
    if !save {
        let _ = fs::remove_file(&temp);
        return json!({"ok": true, "candidate": candidate, "sha256": sha256(&candidate)});
    }
    match replace_atomically(&path, &temp) {
        Ok(()) => json!({
            "ok": true,
            "path": path.display().to_string(),
            "sha256": sha256(&candidate),
            "candidate": candidate,
        }),
        Err(error) => {
            let _ = fs::remove_file(&temp);
            json!({"ok": false, "error": error.to_string()})
        }
    }
}

pub(super) fn restart(niri_xmb: &Path, payload: &Value) -> Value {
    let Some(path) = payload.get("path").and_then(Value::as_str) else {
        return json!({"ok": false, "error": "missing path"});
    };
    let path = expand_home(path);
    match run_niri(niri_xmb, &["--config", &path.to_string_lossy(), "restart"]) {
        Ok(output) => json!({"ok": true, "output": output}),
        Err(error) => json!({"ok": false, "error": error}),
    }
}

pub(super) fn run_niri(niri_xmb: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new(niri_xmb)
        .args(args)
        .output()
        .map_err(|error| format!("{}: {error}", niri_xmb.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if output.status.success() {
        Ok(stdout)
    } else {
        Err(if stderr.is_empty() { stdout } else { stderr })
    }
}

fn write_and_validate(niri_xmb: &Path, temp: &Path, text: &str) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp)
        .map_err(|error| format!("{}: {error}", temp.display()))?;
    use std::io::Write;
    file.write_all(text.as_bytes())
        .map_err(|error| format!("{}: {error}", temp.display()))?;
    file.sync_all()
        .map_err(|error| format!("{}: {error}", temp.display()))?;
    run_niri(
        niri_xmb,
        &["--config", &temp.to_string_lossy(), "config-check"],
    )?;
    Ok(())
}

pub(super) fn replace_atomically(path: &Path, temp: &Path) -> Result<()> {
    let metadata = fs::metadata(path).with_context(|| format!("{}", path.display()))?;
    fs::set_permissions(temp, metadata.permissions())
        .with_context(|| format!("{}", temp.display()))?;
    fs::rename(temp, path).with_context(|| format!("{}", path.display()))?;
    if let Some(parent) = path.parent()
        && let Ok(dir) = fs::File::open(parent)
    {
        let _ = dir.sync_all();
    }
    Ok(())
}

pub(super) fn temp_path(path: &Path) -> PathBuf {
    let file = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config.toml");
    path.with_file_name(format!(".{file}.studio-{}.tmp", std::process::id()))
}

pub(super) fn sha256(text: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub(super) fn apply_patch(source: &str, patch: &Value) -> Result<String> {
    let mut document = source.parse::<toml_edit::DocumentMut>()?;
    if let Some(remove) = patch.get("remove").and_then(Value::as_array) {
        for path in remove.iter().filter_map(Value::as_str) {
            remove_path(&mut document, path);
        }
    }
    let Some(set) = patch.get("set").and_then(Value::as_object) else {
        return Ok(document.to_string());
    };
    for (path, value) in set {
        set_path(&mut document, path, value)?;
    }
    Ok(document.to_string())
}

fn set_path(document: &mut toml_edit::DocumentMut, path: &str, value: &Value) -> Result<()> {
    let (parent, key) = split_path(path)?;
    if path == "bars" || path == "popup.placements" {
        let item = array_of_tables(value)?;
        set_table_item(document.as_table_mut(), &parent, key, item)?;
        return Ok(());
    }
    let item = json_item(value)?;
    set_table_item(document.as_table_mut(), &parent, key, item)
}

fn split_path(path: &str) -> Result<(Vec<&str>, &str)> {
    let mut parts = path.split('.').collect::<Vec<_>>();
    let key = parts.pop().context("empty patch path")?;
    if key.is_empty() || parts.iter().any(|part| part.is_empty()) {
        anyhow::bail!("invalid patch path {path:?}");
    }
    Ok((parts, key))
}

fn table_mut<'a>(
    table: &'a mut toml_edit::Table,
    parts: &[&str],
) -> Result<&'a mut toml_edit::Table> {
    let mut current = table;
    for part in parts {
        if !current.contains_key(part) {
            current.insert(part, toml_edit::Item::Table(toml_edit::Table::new()));
        }
        let item = current
            .get_mut(part)
            .with_context(|| format!("missing table {part}"))?;
        current = item
            .as_table_mut()
            .with_context(|| format!("{part} is not a table"))?;
    }
    Ok(current)
}

fn set_table_item(
    root: &mut toml_edit::Table,
    parent: &[&str],
    key: &str,
    item: toml_edit::Item,
) -> Result<()> {
    table_mut(root, parent)?.insert(key, item);
    Ok(())
}

fn remove_path(document: &mut toml_edit::DocumentMut, path: &str) {
    let Ok((parent, key)) = split_path(path) else {
        return;
    };
    let Some(root) = find_table_mut(document.as_table_mut(), &parent) else {
        return;
    };
    root.remove(key);
}

fn find_table_mut<'a>(
    table: &'a mut toml_edit::Table,
    parts: &[&str],
) -> Option<&'a mut toml_edit::Table> {
    let mut current = table;
    for part in parts {
        current = current.get_mut(part)?.as_table_mut()?;
    }
    Some(current)
}

fn json_item(value: &Value) -> Result<toml_edit::Item> {
    Ok(match value {
        Value::Object(_) => toml_edit::Item::Table(json_table(value)?),
        Value::Array(_) => toml_edit::Item::Value(json_value(value)?),
        _ => toml_edit::Item::Value(json_value(value)?),
    })
}

fn json_table(value: &Value) -> Result<toml_edit::Table> {
    let object = value.as_object().context("expected object")?;
    let mut table = toml_edit::Table::new();
    for (key, value) in object {
        if value.is_object() {
            table.insert(key, toml_edit::Item::Table(json_table(value)?));
        } else {
            table.insert(key, toml_edit::Item::Value(json_value(value)?));
        }
    }
    Ok(table)
}

fn json_value(value: &Value) -> Result<toml_edit::Value> {
    Ok(match value {
        Value::Null => anyhow::bail!("null is not a TOML value"),
        Value::Bool(value) => (*value).into(),
        Value::Number(value) => {
            if let Some(integer) = value.as_i64() {
                integer.into()
            } else {
                value.as_f64().context("invalid number")?.into()
            }
        }
        Value::String(value) => value.as_str().into(),
        Value::Array(values) => {
            let mut array = toml_edit::Array::new();
            for value in values {
                if value.is_object() {
                    array.push(toml_edit::Value::InlineTable(json_inline_table(value)?));
                } else {
                    array.push(json_value(value)?);
                }
            }
            toml_edit::Value::Array(array)
        }
        Value::Object(_) => toml_edit::Value::InlineTable(json_inline_table(value)?),
    })
}

fn json_inline_table(value: &Value) -> Result<toml_edit::InlineTable> {
    let object = value.as_object().context("expected object")?;
    let mut table = toml_edit::InlineTable::new();
    for (key, value) in object {
        table.insert(key, json_value(value)?);
    }
    Ok(table)
}

fn array_of_tables(value: &Value) -> Result<toml_edit::Item> {
    let values = value.as_array().context("expected array")?;
    let mut tables = toml_edit::ArrayOfTables::new();
    for value in values {
        tables.push(json_table(value)?);
    }
    Ok(toml_edit::Item::ArrayOfTables(tables))
}

pub(super) fn is_intermediate_numeric(text: &str) -> bool {
    matches!(text.trim(), "" | "." | "-" | "+" | "-.")
}

#[cfg(test)]
mod persistence_tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn numeric_editor_values_keep_precision_and_invalid_text() {
        assert_eq!(parse_number_value("0.0"), json!(0.0));
        assert_eq!(parse_number_value("0.125"), json!(0.125));
        assert_eq!(parse_number_value("not-a-number"), json!("not-a-number"));
        assert_eq!(parse_unsigned_value("-1"), json!("-1"));
        assert_eq!(parse_signed_value("-1"), json!(-1));
    }
    #[test]
    fn numeric_model_and_slider_values_use_compact_integer_text() {
        assert_eq!(numeric_value_text(&json!(1.0)), "1");
        assert_eq!(numeric_value_text(&json!(1)), "1");
        assert_eq!(numeric_value_text(&json!(1.25)), "1.25");
        assert_eq!(format_f64_editor_value(1.0), "1");
        assert_eq!(format_f64_editor_value(1.25), "1.25");
    }
    #[test]
    fn numeric_editor_preserves_intermediate_decimal_text() {
        assert_eq!(parse_number_value("."), json!("."));
        assert_eq!(parse_number_value("1."), json!(1.0));
        assert_eq!(numeric_value_text(&Value::String("1.".into())), "1.");
        assert!(is_intermediate_numeric("."));
        assert!(!is_intermediate_numeric("1."));
        assert!(!is_intermediate_numeric(".1"));
    }
    #[test]
    fn patch_only_changes_edited_leaves_and_binding_entries() {
        let before = json!({
            "popup": {"width": 920, "height": 250},
            "gamepad": {"preset": "auto", "navi": {"bindings": {"BTN_SOUTH": "pointer.left"}}}
        });
        let mut after = before.clone();
        after["popup"]["width"] = json!("15%");
        after["gamepad"]["preset"] = json!("xbox");
        after["gamepad"]["navi"]["bindings"]["BTN_EAST"] = json!("pointer.right");
        after["gamepad"]["navi"]["bindings"]
            .as_object_mut()
            .unwrap()
            .remove("BTN_SOUTH");
        let patch = compute_patch(&before, &after);
        assert_eq!(patch.set["popup.width"], "15%");
        assert_eq!(patch.set["gamepad.preset"], "xbox");
        assert_eq!(patch.set["gamepad.navi.bindings.BTN_EAST"], "pointer.right");
        assert_eq!(patch.remove, vec!["gamepad.navi.bindings.BTN_SOUTH"]);
        assert!(!patch.set.contains_key("popup.height"));
    }
    #[test]
    fn patch_sets_arrays_and_layers_as_whole_values() {
        let before =
            json!({"bars": [], "popup": {"placements": []}, "gamepad": {"navi": {"layers": {}}}});
        let mut after = before.clone();
        after["bars"] = json!([{"output": "eDP-1", "width": 420}]);
        after["popup"]["placements"] =
            json!([{"output": "DP-1", "x": "center", "y": "top", "margin": "4%"}]);
        after["gamepad"]["navi"]["layers"]["workspace"] = json!({"hold": ["BTN_TL"], "hold_axes": [], "bindings": {"BTN_DPAD_LEFT": "niri.focus-workspace-prev"}});
        let patch = compute_patch(&before, &after);
        assert_eq!(patch.set["bars"], after["bars"]);
        assert_eq!(patch.set["popup.placements"], after["popup"]["placements"]);
        assert_eq!(
            patch.set["gamepad.navi.layers.workspace"],
            after["gamepad"]["navi"]["layers"]["workspace"]
        );
    }
    #[test]
    fn patch_is_empty_for_unchanged_model_and_removes_nulls() {
        let before = json!({"theme": "theme.toml", "gamepad": {"enabled": true}});
        assert!(compute_patch(&before, &before).is_empty());
        let mut after = before.clone();
        after["theme"] = Value::Null;
        let patch = compute_patch(&before, &after);
        assert_eq!(patch.remove, vec!["theme"]);
        assert!(patch.set.is_empty());
    }
    #[test]
    fn patch_preserves_comments_unknown_fields_and_unrelated_tables() {
        let source = r#"# top comment
[popup]
width = 920 # keep this comment
height = 250
unknown_popup_field = "keep me"

[peek]
on_window_focus = true # unknown to the current Rust schema

[gamepad]
enabled = true
preset = "auto"
unknown_gamepad_field = 7
"#;
        let patch = json!({"set": {"popup.width": "15%", "gamepad.preset": "xbox"}, "remove": []});
        let output = apply_patch(source, &patch).unwrap();
        assert!(output.contains("unknown_popup_field = \"keep me\""));
        assert!(output.contains("on_window_focus = true"));
        assert!(output.contains("unknown_gamepad_field = 7"));
        assert!(output.contains("width = \"15%\""));
        assert!(output.contains("preset = \"xbox\""));
        assert!(output.contains("# top comment"));
    }
    #[test]
    fn patch_sets_bars_and_placements_as_tables() {
        let source = "[popup]\nwidth = 920\n";
        let patch = json!({
            "set": {
                "bars": [{"output": "eDP-1", "edge": "top", "align": "start", "width": 420, "height": 38}],
                "popup.placements": [{"output": "HDMI-A-1", "x": "center", "y": "top", "margin": "4%"}]
            },
            "remove": []
        });
        let output = apply_patch(source, &patch).unwrap();
        assert!(output.contains("[[bars]]"));
        assert!(output.contains("[[popup.placements]]"));
        assert!(output.contains("margin = \"4%\""));
    }
    #[test]
    fn patch_removes_binding_without_creating_parent_tables() {
        let source = "[gamepad.navi.bindings]\nBTN_SOUTH = \"pointer.left\"\n";
        let patch =
            json!({"set": {}, "remove": ["gamepad.navi.bindings.BTN_SOUTH", "missing.table.key"]});
        let output = apply_patch(source, &patch).unwrap();
        assert!(!output.contains("BTN_SOUTH"));
        assert!(!output.contains("[missing.table]"));
    }
    #[test]
    fn real_schema_accepts_a_patched_example() {
        let niri = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/niri-xmb");
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/niri-xmb-studio-real-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, include_str!("../../../config/niri-xmb.toml.example")).unwrap();
        let loaded = load_config(&niri, &json!({"path": path.display().to_string()}));
        assert_eq!(loaded["ok"], true, "{loaded}");
        let before = fs::read_to_string(&path).unwrap();
        let result = validate_patch(
            &niri,
            &json!({
                "path": path.display().to_string(),
                "sha256": sha256(&before),
                "patch": {"set": {"popup.width": "15%", "style.accent": "#ff112233"}, "remove": []}
            }),
            true,
        );
        assert_eq!(result["ok"], true, "{result}");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("width = \"15%\""));
        assert!(saved.contains("accent = \"#ff112233\""));
        fs::remove_dir_all(&dir).ok();
    }
    #[test]
    fn atomic_replace_swaps_file_contents() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/niri-xmb-studio-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("config.toml");
        fs::write(&target, "old\n").unwrap();
        let temp = temp_path(&target);
        fs::write(&temp, "new\n").unwrap();
        replace_atomically(&target, &temp).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "new\n");
        assert!(!temp.exists());
        fs::remove_dir_all(&dir).ok();
    }
}
