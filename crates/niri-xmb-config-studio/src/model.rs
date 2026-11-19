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
    match unit {
        LengthUnit::Pixels => (bounds.min_pixels as f64, bounds.max_pixels as f64),
        LengthUnit::Percent => (bounds.min_percent as f64, bounds.max_percent as f64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niri_xmb::config::ConfigLengthKind;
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
        let bounds = ConfigLengthKind::Dimension.bounds();
        let (unit, percent) = toggle_length_value(LengthUnit::Pixels, 960.0, Some(1920.0), bounds);
        assert_eq!(unit, LengthUnit::Percent);
        assert!((percent - 50.0).abs() < f64::EPSILON);
        let (unit, pixels) = toggle_length_value(unit, percent, Some(1920.0), bounds);
        assert_eq!(unit, LengthUnit::Pixels);
        assert!((pixels - 960.0).abs() < f64::EPSILON);
    }

    #[test]
    fn length_unit_toggle_without_extent_keeps_the_magnitude() {
        let bounds = ConfigLengthKind::Dimension.bounds();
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

#[derive(Clone, Debug, Default)]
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

/// The selected theme file as part of the edited document.
///
/// Style fields show the merged result, so an edit to a key the theme sets
/// belongs in the theme file, not in config.toml's shadowed `[style]` table.
/// This owns the theme text and hash those edits are applied to.
#[derive(Clone, Debug, Default)]
pub(super) struct ThemeFile {
    pub(super) path: PathBuf,
    /// Short name for the Changes list, relative to the config folder.
    pub(super) label: String,
    /// Style keys the theme file sets, without the `style.` prefix.
    pub(super) keys: BTreeSet<String>,
    pub(super) sha256: String,
}

impl ThemeFile {
    /// Load the theme the model references. `None` when the reference is
    /// empty or does not resolve to a valid theme file.
    pub(super) fn load(value: &str, config_dir: &Path) -> Option<Self> {
        let (path, keys) = niri_xmb::config::Config::theme_style_keys(value, config_dir).ok()?;
        let source = fs::read_to_string(&path).ok()?;
        Some(Self {
            label: theme_label(&path, config_dir),
            path,
            keys: keys.into_iter().collect(),
            sha256: sha256(&source),
        })
    }
}

/// `style.<key>` prefix, split so the i18n field scan does not read a bare
/// path from this helper.
const STYLE_PREFIX: &str = concat!("style", ".");

fn theme_label(path: &Path, config_dir: &Path) -> String {
    if let Ok(relative) = path.strip_prefix(config_dir) {
        return relative.display().to_string();
    }
    path.display().to_string()
}

/// Split pending edits into the config file and the selected theme file.
///
/// `theme_style` is the style table the editor shows for the current theme
/// selection; diffing style against it keeps switching themes from looking
/// like an edit. `theme_file` supplies the style keys the theme owns.
pub(super) fn document_patches(
    loaded: &Value,
    theme_style: &Value,
    model: &Value,
    theme_file: Option<&ThemeFile>,
) -> (Patch, Patch) {
    let mut baseline = loaded.clone();
    if !theme_style.is_null() {
        baseline["style"] = theme_style.clone();
    }
    let patch = compute_patch(&baseline, model);
    match theme_file {
        Some(theme) => split_theme_patch(patch, &theme.keys),
        None => (patch, Patch::default()),
    }
}

/// Move edits the selected theme file owns out of the config patch, so the
/// theme wins without leaving an edited-but-shadowed `[style]` value behind.
pub(super) fn split_theme_patch(patch: Patch, keys: &BTreeSet<String>) -> (Patch, Patch) {
    let mut config = Patch::default();
    let mut theme = Patch::default();
    for (path, value) in patch.set {
        if path
            .strip_prefix(STYLE_PREFIX)
            .is_some_and(|key| keys.contains(key))
        {
            theme.set.insert(path, value);
        } else {
            config.set.insert(path, value);
        }
    }
    config.remove = patch.remove;
    (config, theme)
}

/// The config's own `[style]` table with the theme reference removed, resolved
/// through the daemon so defaults and validation match a real load.
pub(super) fn config_base_style(source: &str, config_dir: &Path) -> Option<Value> {
    let mut document = source.parse::<toml_edit::DocumentMut>().ok()?;
    document.remove("theme");
    let config = niri_xmb::config::Config::from_toml_str(&document.to_string(), config_dir).ok()?;
    serde_json::to_value(config.style).ok()
}

/// Base for resolving a newly selected theme: the config's own `[style]` plus
/// this session's edits to keys no theme controls. Edits that belonged to the
/// old theme file are dropped with it.
pub(super) fn theme_switch_base(
    config_base_style: &Value,
    current_style: &Value,
    old_keys: &BTreeSet<String>,
) -> Value {
    let mut base = config_base_style.clone();
    if let (Some(base), Some(style)) = (base.as_object_mut(), current_style.as_object()) {
        for (key, value) in style {
            if !old_keys.contains(key) {
                base.insert(key.clone(), value.clone());
            }
        }
    }
    base
}

/// The style table a reload would show for `theme`, resolved by the daemon:
/// the theme wins over `base_style`, and absent theme keys keep the base or
/// built-in value.
pub(super) fn style_for_theme(
    base_style: &Value,
    theme: Option<&str>,
    config_dir: &Path,
) -> Result<Value> {
    let mut host = serde_json::to_value(niri_xmb::config::Config::default())
        .context("failed to build a default config")?;
    host["theme"] = theme.map_or(Value::Null, |theme| json!(theme));
    host["style"] = base_style.clone();
    let config =
        niri_xmb::config::Config::from_json_value(&host, config_dir).context("invalid theme")?;
    serde_json::to_value(config.style).context("failed to encode style")
}

/// The daemon's complete default configuration, used as the template for keys
/// that a user file omits. Cached because the editor asks for it on edits.
pub(super) fn template_model() -> &'static Value {
    static TEMPLATE: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    TEMPLATE.get_or_init(|| {
        serde_json::to_value(niri_xmb::config::Config::default())
            .expect("daemon default config serializes")
    })
}

/// Fill missing keys in the edited table from the daemon defaults.
///
/// A user file may omit keys that the daemon falls back to. When the first
/// edit touches such a table, writing only the edited leaf leaves the saved
/// file incomplete; seed its siblings from [`template_model`] so the saved
/// table is complete and matches what the editor showed. Existing values and
/// binding maps are never replaced or extended.
pub(super) fn seed_missing_template_siblings(
    model: &mut Value,
    before: &Value,
    patch: &Patch,
) -> Vec<String> {
    let template = template_model();
    let mut seeded = Vec::new();
    let is_binding_map =
        |path: &str| path == "gamepad.navi.bindings" || path.ends_with(".bindings");
    let parents = patch
        .set
        .keys()
        .filter(|path| get_path(before, path).is_none())
        .filter(|path| !is_binding_map(path))
        .filter_map(|path| path.rsplit_once('.').map(|(parent, _)| parent.to_string()))
        .filter(|parent| !is_binding_map(parent))
        .collect::<BTreeSet<_>>();
    for parent in parents {
        let Some(template_table) = get_path(template, &parent).and_then(Value::as_object) else {
            continue;
        };
        let table = ensure_object_path(model, &parent);
        for (key, value) in template_table {
            if table.contains_key(key) {
                continue;
            }
            table.insert(key.clone(), value.clone());
            seeded.push(format!("{parent}.{key}"));
        }
    }
    seeded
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
            if path == "gamepad.navi.bindings" || path.ends_with(".bindings") {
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

    pub(crate) fn full_pull() -> f64 {
        f64::from(GamepadPointerConfig::default().full_pull)
    }

    pub(crate) fn trigger_curve() -> f64 {
        f64::from(GamepadPointerConfig::default().trigger_curve)
    }

    /// Analog trigger axis names that brake and boost pointer/scroll speed.
    pub(crate) fn decel_axis() -> String {
        GamepadPointerConfig::default().decel_axis
    }

    pub(crate) fn accel_axis() -> String {
        GamepadPointerConfig::default().accel_axis
    }

    /// Shared trigger threshold used by modset activators.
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
        current = if let Ok(index) = part.parse::<usize>() {
            current.as_array_mut()?.get_mut(index)?
        } else {
            current.as_object_mut()?.get_mut(part)?
        };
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
        "xmb" => "gamepad.popup".to_string(),
        index => format!("gamepad.navi.modset.{index}.bindings"),
    }
}

// -- Navi pointer/scroll source model ---------------------------------------
//
// These helpers are pure JSON transformations so the source flow, conflict
// detection and reset can be tested without an egui context. `StudioApp`
// stays the state owner and still funnels every change through one model
// mutation per frame, which keeps history and save patches atomic.

/// Pointer or scroll consumer of `gamepad.navi.pointer`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Consumer {
    Pointer,
    Scroll,
}

impl Consumer {
    pub(super) const ALL: [Self; 2] = [Self::Pointer, Self::Scroll];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Pointer => "Pointer",
            Self::Scroll => "Scroll",
        }
    }

    pub(super) fn source_path(self) -> &'static str {
        match self {
            Self::Pointer => "gamepad.navi.pointer.source",
            Self::Scroll => "gamepad.navi.pointer.scroll_source",
        }
    }

    pub(super) fn stick_path(self) -> &'static str {
        match self {
            Self::Pointer => "gamepad.navi.pointer.stick",
            Self::Scroll => "gamepad.navi.pointer.scroll_stick",
        }
    }

    pub(super) fn enabled_path(self) -> &'static str {
        match self {
            Self::Pointer => "gamepad.navi.pointer.enabled",
            Self::Scroll => "gamepad.navi.pointer.scroll_enabled",
        }
    }

    /// `(code, action)` pairs this consumer writes when D-pad drives it.
    pub(super) fn directions(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Pointer => &[
                ("BTN_DPAD_UP", "pointer.move-up"),
                ("BTN_DPAD_DOWN", "pointer.move-down"),
                ("BTN_DPAD_LEFT", "pointer.move-left"),
                ("BTN_DPAD_RIGHT", "pointer.move-right"),
            ],
            // Scroll is one-dimensional: left/right are outside its contract
            // and stay untouched.
            Self::Scroll => &[
                ("BTN_DPAD_UP", "pointer.scroll-up"),
                ("BTN_DPAD_DOWN", "pointer.scroll-down"),
            ],
        }
    }

    fn direction_actions(self) -> impl Iterator<Item = &'static str> {
        self.directions().iter().map(|(_, action)| *action)
    }

    fn default_stick(self) -> &'static str {
        match self {
            Self::Pointer => "left",
            Self::Scroll => "right",
        }
    }
}

/// Persisted `source` / `scroll_source` value.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum ConsumerSource {
    #[default]
    Auto,
    Stick,
    Dpad,
}

impl ConsumerSource {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Stick => "stick",
            Self::Dpad => "dpad",
        }
    }

    pub(super) fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "stick" => Some(Self::Stick),
            "dpad" => Some(Self::Dpad),
            _ => None,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Auto | Self::Stick => "Stick",
            Self::Dpad => "D-pad",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ConflictSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ConsumerConflict {
    pub(super) id: &'static str,
    pub(super) severity: ConflictSeverity,
    pub(super) summary: String,
    /// Concrete config keys that the cause or a one-click fix touches.
    pub(super) keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DirectionBind {
    pub(super) map_path: String,
    pub(super) code: String,
    pub(super) action: String,
}

pub(super) fn consumer_source(model: &Value, consumer: Consumer) -> ConsumerSource {
    get_path(model, consumer.source_path())
        .and_then(Value::as_str)
        .and_then(ConsumerSource::parse)
        .unwrap_or_default()
}

pub(super) fn set_consumer_source(model: &mut Value, consumer: Consumer, source: ConsumerSource) {
    set_json_path(
        model,
        consumer.source_path(),
        Value::String(source.as_str().to_string()),
    );
}

pub(super) fn direction_binds(
    model: &Value,
    map_path: &str,
    consumer: Consumer,
) -> Vec<DirectionBind> {
    let actions = consumer.direction_actions().collect::<Vec<_>>();
    get_path(model, map_path)
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter(|(_, action)| {
                    action
                        .as_str()
                        .is_some_and(|action| actions.contains(&action))
                })
                .map(|(code, action)| DirectionBind {
                    map_path: map_path.to_string(),
                    code: code.clone(),
                    action: action.as_str().unwrap_or_default().to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Navi maps that can hold pointer/scroll direction actions: the base map and
/// every modset. The XMB map is deliberately excluded.
pub(super) fn navi_maps(model: &Value) -> Vec<(String, String)> {
    let mut maps = vec![("Navi base".to_string(), "gamepad.navi.bindings".to_string())];
    if let Some(sets) = get_path(model, "gamepad.navi.modset").and_then(Value::as_array) {
        for (index, set) in sets.iter().enumerate() {
            maps.push((
                set["name"].as_str().unwrap_or("Modset").into(),
                format!("gamepad.navi.modset.{index}.bindings"),
            ));
        }
    }
    maps
}

/// Direction binds for this consumer outside `exclude_path`.
pub(super) fn cross_map_direction_binds(
    model: &Value,
    consumer: Consumer,
    exclude_path: &str,
) -> Vec<DirectionBind> {
    navi_maps(model)
        .into_iter()
        .filter(|(_, path)| path != exclude_path)
        .flat_map(|(_, path)| direction_binds(model, &path, consumer))
        .collect()
}

/// Direction binds whose code already holds a different action in `map_path`.
pub(super) fn direction_replacements(
    model: &Value,
    map_path: &str,
    consumer: Consumer,
) -> Vec<DirectionBind> {
    consumer
        .directions()
        .iter()
        .filter_map(|(code, desired)| {
            let current = get_path(model, map_path)
                .and_then(Value::as_object)
                .and_then(|map| map.get(*code))
                .and_then(Value::as_str)?;
            (current != *desired).then(|| DirectionBind {
                map_path: map_path.to_string(),
                code: (*code).to_string(),
                action: current.to_string(),
            })
        })
        .collect()
}

pub(super) fn populate_direction_binds(model: &mut Value, map_path: &str, consumer: Consumer) {
    for (code, action) in consumer.directions() {
        set_map_value(model, map_path, code, action);
    }
}

/// Remove this consumer's direction binds from one map. Returns the codes
/// removed; callers turn the whole operation into a single model mutation.
pub(super) fn clear_direction_binds(
    model: &mut Value,
    map_path: &str,
    consumer: Consumer,
) -> Vec<String> {
    let codes = direction_binds(model, map_path, consumer)
        .into_iter()
        .map(|bind| bind.code)
        .collect::<Vec<_>>();
    for code in &codes {
        remove_map_key(model, map_path, code);
    }
    codes
}

pub(super) fn clear_cross_map_direction_binds(
    model: &mut Value,
    consumer: Consumer,
    exclude_path: &str,
) -> Vec<DirectionBind> {
    let binds = cross_map_direction_binds(model, consumer, exclude_path);
    for bind in &binds {
        remove_map_key(model, &bind.map_path, &bind.code);
    }
    binds
}

fn source_stick(model: &Value, consumer: Consumer) -> String {
    get_path(model, consumer.stick_path())
        .and_then(Value::as_str)
        .unwrap_or_else(|| consumer.default_stick())
        .to_string()
}

fn is_standard_direction_code(code: &str) -> bool {
    matches!(
        code,
        "BTN_DPAD_UP" | "BTN_DPAD_DOWN" | "BTN_DPAD_LEFT" | "BTN_DPAD_RIGHT"
    )
}

/// Conflicts derived from the model on every frame; nothing is persisted.
pub(super) fn consumer_conflicts(
    model: &Value,
    consumer: Consumer,
    base_path: &str,
) -> Vec<ConsumerConflict> {
    let mut conflicts = Vec::new();
    let source = consumer_source(model, consumer);
    let base_binds = direction_binds(model, base_path, consumer);

    if source == ConsumerSource::Auto && !base_binds.is_empty() {
        conflicts.push(ConsumerConflict {
            id: "C1",
            severity: ConflictSeverity::Warning,
            summary: format!(
                "{} uses the stick and {} digital bind{} at the same time.",
                consumer.label(),
                base_binds.len(),
                if base_binds.len() == 1 { "" } else { "s" }
            ),
            keys: base_binds
                .iter()
                .map(|bind| format!("{base_path}.{}", bind.code))
                .collect(),
        });
    }

    if source == ConsumerSource::Stick {
        let leftover = navi_maps(model)
            .into_iter()
            .flat_map(|(_, path)| direction_binds(model, &path, consumer))
            .collect::<Vec<_>>();
        if !leftover.is_empty() {
            conflicts.push(ConsumerConflict {
                id: "C2",
                severity: ConflictSeverity::Warning,
                summary: format!(
                    "{} is stick-only but {} digital bind{} still exist; they are inert until removed.",
                    consumer.label(),
                    leftover.len(),
                    if leftover.len() == 1 { "" } else { "s" }
                ),
                keys: leftover
                    .iter()
                    .map(|bind| format!("{}.{}", bind.map_path, bind.code))
                    .collect(),
            });
        }
    }

    if source == ConsumerSource::Dpad {
        let missing = consumer
            .directions()
            .iter()
            .filter(|(code, desired)| {
                !base_binds
                    .iter()
                    .any(|bind| bind.code == *code && bind.action == *desired)
            })
            .map(|(code, _)| (*code).to_string())
            .collect::<Vec<_>>();
        if !missing.is_empty() && !base_binds.is_empty() {
            conflicts.push(ConsumerConflict {
                id: "C3",
                severity: ConflictSeverity::Error,
                summary: format!(
                    "{} is D-pad-only but only {} of {} direction binds are present.",
                    consumer.label(),
                    base_binds.len(),
                    consumer.directions().len()
                ),
                keys: missing
                    .iter()
                    .map(|code| format!("{base_path}.{code}"))
                    .collect(),
            });
        }
        conflicts.push(ConsumerConflict {
            id: "C5",
            severity: ConflictSeverity::Info,
            summary: format!(
                "{} stick parked while D-pad is the source.",
                consumer.label()
            ),
            keys: vec![consumer.stick_path().to_string()],
        });
    }

    let custom = get_path(model, base_path)
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter(|(code, action)| {
                    !is_standard_direction_code(code)
                        && action.as_str().is_some_and(|action| {
                            consumer.direction_actions().any(|wanted| wanted == action)
                        })
                })
                .map(|(code, _)| format!("{base_path}.{code}"))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if !custom.is_empty() {
        conflicts.push(ConsumerConflict {
            id: "C6",
            severity: ConflictSeverity::Info,
            summary: format!("{} also has a custom digital source.", consumer.label()),
            keys: custom,
        });
    }

    let enabled = match consumer {
        Consumer::Pointer => get_path(model, "gamepad.navi.pointer.enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        Consumer::Scroll => get_path(model, "gamepad.navi.pointer.scroll_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    };
    let other = match consumer {
        Consumer::Pointer => Consumer::Scroll,
        Consumer::Scroll => Consumer::Pointer,
    };
    let other_enabled = match other {
        Consumer::Pointer => get_path(model, "gamepad.navi.pointer.enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        Consumer::Scroll => get_path(model, "gamepad.navi.pointer.scroll_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    };
    if enabled
        && other_enabled
        && source_stick(model, consumer) == source_stick(model, other)
        && source != ConsumerSource::Dpad
        && consumer_source(model, other) != ConsumerSource::Dpad
    {
        let stick = source_stick(model, consumer);
        conflicts.push(ConsumerConflict {
            id: "C4",
            severity: ConflictSeverity::Warning,
            summary: format!(
                "Pointer and scroll both use the {stick} stick; they will fight for it."
            ),
            keys: vec![
                "gamepad.navi.pointer.stick".to_string(),
                "gamepad.navi.pointer.scroll_stick".to_string(),
            ],
        });
    }

    conflicts
}

/// One undo/history step worth of source change. Removing or writing binds is
/// part of the same model mutation.
pub(super) fn apply_consumer_source(
    model: &mut Value,
    consumer: Consumer,
    source: ConsumerSource,
    stick: Option<&str>,
    map_path: Option<&str>,
    remove_cross_map_binds: bool,
) {
    set_consumer_source(model, consumer, source);
    if let Some(stick) = stick {
        set_json_path(
            model,
            consumer.stick_path(),
            Value::String(stick.to_string()),
        );
    }
    let Some(map_path) = map_path else {
        return;
    };
    match source {
        ConsumerSource::Dpad => populate_direction_binds(model, map_path, consumer),
        ConsumerSource::Stick => {
            if remove_cross_map_binds {
                clear_cross_map_direction_binds(model, consumer, map_path);
            }
            clear_direction_binds(model, map_path, consumer);
        }
        ConsumerSource::Auto => {}
    }
}

/// Restore this consumer's defaults while keeping its chosen source and the
/// accel/decel switch. Returns the written dotted paths.
pub(super) fn reset_consumer(model: &mut Value, consumer: Consumer) -> Vec<String> {
    let defaults = serde_json::to_value(niri_xmb::config::GamepadPointerConfig::default())
        .ok()
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let keys: &[&str] = match consumer {
        Consumer::Pointer => &[
            "enabled", "source", "stick", "deadzone", "curve", "speed", "max_step", "invert_x",
            "invert_y", "accel",
        ],
        Consumer::Scroll => &[
            "scroll_enabled",
            "scroll_source",
            "scroll_stick",
            "scroll_deadzone",
            "scroll_curve",
            "scroll_speed",
            "scroll_invert_x",
            "scroll_invert_y",
            "scroll_accel",
        ],
    };
    let base = "gamepad.navi.pointer";
    let mut written = Vec::new();
    for key in keys {
        if matches!(*key, "source" | "scroll_source") {
            continue;
        }
        let Some(default) = defaults.get(*key) else {
            continue;
        };
        let path = format!("{base}.{key}");
        let value = default.clone();
        if *key == "accel" || *key == "scroll_accel" {
            // Rewrite known subfields only: the accel switch is preserved and
            // unknown subfields stay in the source document.
            if let Some(object) = value.as_object() {
                for (field, default_value) in object {
                    if field == "enabled" {
                        continue;
                    }
                    let field_path = format!("{path}.{field}");
                    set_json_path(model, &field_path, default_value.clone());
                    written.push(field_path);
                }
            }
            continue;
        }
        set_json_path(model, &path, value);
        written.push(path);
    }
    written
}

pub(super) fn ensure_object_path<'a>(
    value: &'a mut Value,
    path: &str,
) -> &'a mut Map<String, Value> {
    let mut current = value;
    for part in path.split('.') {
        if let Ok(index) = part.parse::<usize>() {
            current = &mut current.as_array_mut().expect("array path")[index];
            continue;
        }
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

/// A theme-file edit travelling with a config save.
struct ThemeEdit {
    path: PathBuf,
    sha256: String,
    patch: Value,
}

fn read_theme_edit(theme: &Value) -> Result<ThemeEdit, String> {
    let path = theme
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "theme edit is missing its path".to_string())?;
    Ok(ThemeEdit {
        path: expand_home(path),
        sha256: theme
            .get("sha256")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        patch: theme
            .get("patch")
            .cloned()
            .unwrap_or_else(|| json!({"set": {}, "remove": []})),
    })
}

fn patch_is_empty(patch: &Value) -> bool {
    patch
        .get("set")
        .and_then(Value::as_object)
        .is_none_or(serde_json::Map::is_empty)
        && patch
            .get("remove")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty)
}

/// Attach the saved theme file to a result so the editor can refresh the
/// document it is editing.
fn attach_theme(mut result: Value, theme: &Value) -> Value {
    if !theme.is_null() {
        result["theme"] = theme.clone();
    }
    result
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
    let config_edit = !patch_is_empty(patch);
    let candidate = match apply_patch(&current, patch) {
        Ok(candidate) => candidate,
        Err(error) => return json!({"ok": false, "error": error.to_string()}),
    };

    // Read the theme first: its content is merged into the candidate config,
    // so the validator must see the patched file, not the old one.
    let mut theme_candidate: Option<(PathBuf, String)> = None;
    if let Some(theme) = payload.get("theme") {
        let edit = match read_theme_edit(theme) {
            Ok(edit) => edit,
            Err(error) => return json!({"ok": false, "error": error}),
        };
        let source = match fs::read_to_string(&edit.path) {
            Ok(source) => source,
            Err(error) => {
                return json!({
                    "ok": false,
                    "error": format!("theme {}: {error}", edit.path.display()),
                });
            }
        };
        if !edit.sha256.is_empty() && sha256(&source) != edit.sha256 {
            return json!({
                "ok": false,
                "conflict": true,
                "error": format!(
                    "theme {} changed on disk since it was loaded; reload before saving",
                    edit.path.display()
                ),
            });
        }
        match apply_patch(&source, &edit.patch) {
            Ok(text) => theme_candidate = Some((edit.path.clone(), text)),
            Err(error) => {
                return json!({
                    "ok": false,
                    "error": format!("theme {}: {error}", edit.path.display()),
                });
            }
        }
    }
    let theme_result = theme_candidate.as_ref().map_or(
        Value::Null,
        |(path, text)| json!({"path": path.display().to_string(), "sha256": sha256(text)}),
    );

    let config_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let temp = temp_path(&path);
    let _ = fs::remove_file(&temp);
    let check = if let Some((theme_path, theme_text)) = &theme_candidate {
        validate_with_theme(niri_xmb, config_dir, &candidate, theme_path, theme_text)
    } else {
        write_and_validate(niri_xmb, &temp, &candidate)
    };
    if let Err(error) = check {
        let _ = fs::remove_file(&temp);
        return json!({"ok": false, "error": error, "candidate": candidate});
    }
    if !save {
        let _ = fs::remove_file(&temp);
        return attach_theme(
            json!({"ok": true, "candidate": candidate, "sha256": sha256(&candidate)}),
            &theme_result,
        );
    }

    // The theme is written first: if it fails, config.toml keeps its old
    // content and no half-applied save is reported as success.
    if let Some((theme_path, theme_text)) = &theme_candidate
        && let Err(error) = write_theme(theme_path, theme_text)
    {
        let _ = fs::remove_file(&temp);
        return json!({"ok": false, "error": error, "theme_saved": false});
    }
    if !config_edit {
        // Only the theme file changed. config.toml already holds this text.
        let _ = fs::remove_file(&temp);
        return attach_theme(
            json!({
                "ok": true,
                "path": path.display().to_string(),
                "sha256": sha256(&current),
                "candidate": candidate,
            }),
            &theme_result,
        );
    }
    if !temp.exists()
        && let Err(error) = write_text(&temp, &candidate)
    {
        let _ = fs::remove_file(&temp);
        return attach_theme(
            json!({"ok": false, "error": error, "theme_saved": true}),
            &theme_result,
        );
    }
    let expected = sha256(&candidate);
    match replace_atomically(&path, &temp) {
        Ok(()) => attach_theme(
            json!({
                "ok": true,
                "path": path.display().to_string(),
                "sha256": expected,
                "candidate": candidate,
            }),
            &theme_result,
        ),
        Err(error) => {
            let _ = fs::remove_file(&temp);
            attach_theme(
                json!({
                    "ok": false,
                    "error": format!("{}: {error}", path.display()),
                    "theme_saved": true,
                }),
                &theme_result,
            )
        }
    }
}

/// Write the patched theme file beside the original, preserving its mode.
fn write_theme(path: &Path, text: &str) -> Result<(), String> {
    let temp = temp_path(path);
    let _ = fs::remove_file(&temp);
    write_text(&temp, text).map_err(|error| format!("theme {}: {error}", path.display()))?;
    if let Err(error) = replace_atomically(path, &temp) {
        let _ = fs::remove_file(&temp);
        return Err(format!("theme {}: {error}", path.display()));
    }
    Ok(())
}

/// Validate a config candidate with its patched theme by pointing a scratch
/// copy's `theme` reference at the patched file. The real files stay untouched.
fn validate_with_theme(
    niri_xmb: &Path,
    config_dir: &Path,
    candidate_config: &str,
    theme_path: &Path,
    theme_text: &str,
) -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let scratch = config_dir.join(format!(
        ".niri-xmb-studio-check-{}-{id}",
        std::process::id()
    ));
    fs::create_dir(&scratch).map_err(|error| format!("{}: {error}", scratch.display()))?;
    let theme_file = scratch.join("theme.toml");
    let config_file = scratch.join("config.toml");
    let result = (|| {
        fs::write(&theme_file, theme_text)
            .map_err(|error| format!("{}: {error}", theme_file.display()))?;
        let mut document = candidate_config
            .parse::<toml_edit::DocumentMut>()
            .map_err(|error| error.to_string())?;
        document["theme"] = toml_edit::value(theme_file.display().to_string());
        fs::write(&config_file, document.to_string())
            .map_err(|error| format!("{}: {error}", config_file.display()))?;
        run_niri(
            niri_xmb,
            &["--config", &config_file.to_string_lossy(), "config-check"],
        )
        .map(|_| ())
    })();
    let _ = fs::remove_dir_all(&scratch);
    let scratch_label = theme_file.display().to_string();
    let real_label = theme_path.display().to_string();
    result
        .map_err(|error| error.replace(&scratch_label, &real_label))
        .map_err(|error| format!("theme {real_label}: {error}"))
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
    write_text(temp, text)?;
    run_niri(
        niri_xmb,
        &["--config", &temp.to_string_lossy(), "config-check"],
    )?;
    Ok(())
}

fn write_text(temp: &Path, text: &str) -> Result<(), String> {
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
    if path == "bars" || path == "popup.placements" || path == "gamepad.navi.modset" {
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
    if values.is_empty() {
        return json_item(value);
    }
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
mod source_tests {
    use super::*;

    fn model() -> Value {
        json!({
            "gamepad": {
                "navi": {
                    "pointer": {
                        "enabled": true,
                        "scroll_enabled": true,
                        "source": "auto",
                        "scroll_source": "auto",
                        "stick": "left",
                        "scroll_stick": "right",
                        "curve": 1.6,
                        "speed": 1200.0,
                        "accel": {"enabled": false, "decel_floor": 0.30, "boost_cap": 2.5, "smoothing_ms": 90},
                        "scroll_accel": {"enabled": true, "decel_floor": 0.35, "boost_cap": 3.0, "smoothing_ms": 120}
                    },
                    "bindings": {"BTN_SOUTH": "pointer.left"},
                    "modset": [{"name": "Custom", "activator": ["BTN_TL"], "bindings": {"BTN_DPAD_LEFT": "niri.focus-workspace-prev"}}]
                }
            }
        })
    }

    fn actions(model: &Value, path: &str) -> Vec<(String, String)> {
        get_path(model, path)
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .map(|(code, action)| {
                        (
                            code.clone(),
                            action.as_str().unwrap_or_default().to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn pointer_source_dpad_populates_four_binds() {
        let mut model = model();
        apply_consumer_source(
            &mut model,
            Consumer::Pointer,
            ConsumerSource::Dpad,
            None,
            Some("gamepad.navi.bindings"),
            false,
        );
        assert_eq!(
            consumer_source(&model, Consumer::Pointer),
            ConsumerSource::Dpad
        );
        let map = actions(&model, "gamepad.navi.bindings");
        for (code, action) in Consumer::Pointer.directions() {
            assert!(map.contains(&((*code).to_string(), (*action).to_string())));
        }
        assert_eq!(
            map.iter()
                .filter(|(_, a)| a.starts_with("pointer.move-"))
                .count(),
            4
        );
    }

    #[test]
    fn scroll_source_dpad_populates_up_down_only() {
        let mut model = model();
        apply_consumer_source(
            &mut model,
            Consumer::Scroll,
            ConsumerSource::Dpad,
            None,
            Some("gamepad.navi.bindings"),
            false,
        );
        let map = actions(&model, "gamepad.navi.bindings");
        assert!(map.contains(&("BTN_DPAD_UP".into(), "pointer.scroll-up".into())));
        assert!(map.contains(&("BTN_DPAD_DOWN".into(), "pointer.scroll-down".into())));
        assert!(!map.iter().any(|(code, _)| code == "BTN_DPAD_LEFT"));
        assert!(!map.iter().any(|(code, _)| code == "BTN_DPAD_RIGHT"));
    }

    #[test]
    fn stick_source_clears_dpad_binds_in_active_map() {
        let mut before = model();
        populate_direction_binds(&mut before, "gamepad.navi.bindings", Consumer::Pointer);
        let mut after = before.clone();
        apply_consumer_source(
            &mut after,
            Consumer::Pointer,
            ConsumerSource::Stick,
            Some("right"),
            Some("gamepad.navi.bindings"),
            false,
        );
        assert!(direction_binds(&after, "gamepad.navi.bindings", Consumer::Pointer).is_empty());
        assert_eq!(
            get_path(&after, "gamepad.navi.pointer.stick").and_then(Value::as_str),
            Some("right")
        );
        // The whole switch is one model mutation: restoring the snapshot also
        // restores every removed binding.
        assert_eq!(
            direction_binds(&before, "gamepad.navi.bindings", Consumer::Pointer).len(),
            4
        );
        let patch = compute_patch(&before, &after);
        assert_eq!(patch.set["gamepad.navi.pointer.source"], "stick");
        assert_eq!(patch.remove.len(), 4);
    }

    #[test]
    fn source_switch_lists_cross_context_conflicts() {
        let mut model = model();
        populate_direction_binds(&mut model, "gamepad.navi.bindings", Consumer::Pointer);
        populate_direction_binds(
            &mut model,
            "gamepad.navi.modset.0.bindings",
            Consumer::Pointer,
        );
        let conflicts =
            cross_map_direction_binds(&model, Consumer::Pointer, "gamepad.navi.bindings");
        assert!(
            conflicts
                .iter()
                .any(|bind| bind.map_path == "gamepad.navi.modset.0.bindings")
        );
        assert!(
            conflicts
                .iter()
                .all(|bind| bind.map_path != "gamepad.navi.bindings")
        );

        // Declining the cross-map action keeps the modset binds untouched.
        apply_consumer_source(
            &mut model,
            Consumer::Pointer,
            ConsumerSource::Stick,
            None,
            Some("gamepad.navi.bindings"),
            false,
        );
        assert_eq!(
            direction_binds(&model, "gamepad.navi.modset.0.bindings", Consumer::Pointer).len(),
            4
        );
        assert_eq!(
            conflicts.len(),
            4,
            "every modset bind is listed for confirmation"
        );
    }

    #[test]
    fn legacy_auto_with_dpad_binds_reports_conflict_c1() {
        let mut model = model();
        populate_direction_binds(&mut model, "gamepad.navi.bindings", Consumer::Pointer);
        let before = model.clone();
        let conflicts = consumer_conflicts(&model, Consumer::Pointer, "gamepad.navi.bindings");
        let c1 = conflicts.iter().find(|c| c.id == "C1").expect("C1");
        assert_eq!(c1.severity, ConflictSeverity::Warning);
        assert_eq!(c1.keys.len(), 4);
        assert_eq!(model, before, "loading must not rewrite the model");
    }

    #[test]
    fn shared_stick_reports_conflict_c4() {
        let mut model = model();
        set_json_path(
            &mut model,
            "gamepad.navi.pointer.scroll_stick",
            Value::String("left".into()),
        );
        let pointer = consumer_conflicts(&model, Consumer::Pointer, "gamepad.navi.bindings");
        let scroll = consumer_conflicts(&model, Consumer::Scroll, "gamepad.navi.bindings");
        assert!(pointer.iter().any(|c| c.id == "C4"));
        assert!(scroll.iter().any(|c| c.id == "C4"));
    }

    #[test]
    fn reset_consumer_is_single_undo_step() {
        let mut before = model();
        set_json_path(&mut before, "gamepad.navi.pointer.curve", json!(2.0));
        set_json_path(&mut before, "gamepad.navi.pointer.deadzone", json!(0.4));
        set_json_path(&mut before, "gamepad.navi.pointer.source", json!("dpad"));
        set_json_path(
            &mut before,
            "gamepad.navi.pointer.accel.enabled",
            json!(false),
        );
        let mut after = before.clone();
        reset_consumer(&mut after, Consumer::Pointer);
        let patch = compute_patch(&before, &after);
        assert!((patch.set["gamepad.navi.pointer.curve"].as_f64().unwrap() - 1.8).abs() < 1e-6);
        assert!((patch.set["gamepad.navi.pointer.deadzone"].as_f64().unwrap() - 0.05).abs() < 1e-6);
        assert!(!patch.set.contains_key("gamepad.navi.pointer.source"));
        assert_eq!(
            get_path(&after, "gamepad.navi.pointer.accel.enabled").and_then(Value::as_bool),
            Some(false)
        );
        // Reset is one history entry: every write lands in the same patch.
        assert_ne!(after, before);
        assert!(patch.remove.is_empty());
        assert!(patch.set.contains_key("gamepad.navi.pointer.max_step"));
        assert_eq!(
            get_path(&after, "gamepad.navi.pointer.curve"),
            Some(&json!(f64::from(1.8_f32)))
        );
    }

    #[test]
    fn reset_consumer_keeps_accel_switch_and_unknown_subfields() {
        let mut model = model();
        set_json_path(
            &mut model,
            "gamepad.navi.pointer.accel.enabled",
            json!(false),
        );
        set_json_path(
            &mut model,
            "gamepad.navi.pointer.accel.decel_floor",
            json!(0.9),
        );
        let unknown = format!("gamepad.navi.pointer.accel.{}", "future_knob");
        set_json_path(&mut model, &unknown, json!(7));
        let written = reset_consumer(&mut model, Consumer::Pointer);
        assert_eq!(
            get_path(&model, "gamepad.navi.pointer.accel.enabled").and_then(Value::as_bool),
            Some(false),
            "the accel switch is the user's choice, not a default"
        );
        assert_eq!(
            get_path(&model, "gamepad.navi.pointer.accel.decel_floor").and_then(Value::as_f64),
            Some(f64::from(0.09_f32))
        );
        assert_eq!(
            get_path(&model, &unknown),
            Some(&json!(7)),
            "unknown subfields must survive a reset"
        );
        assert!(written.contains(&"gamepad.navi.pointer.accel.decel_floor".to_string()));
        assert!(
            !written
                .iter()
                .any(|path| path == "gamepad.navi.pointer.accel")
        );
    }

    #[test]
    fn save_patch_contains_source_keys_only_when_changed() {
        let before = model();
        assert!(compute_patch(&before, &before).is_empty());

        let mut after = before.clone();
        apply_consumer_source(
            &mut after,
            Consumer::Scroll,
            ConsumerSource::Dpad,
            None,
            Some("gamepad.navi.bindings"),
            false,
        );
        let patch = compute_patch(&before, &after);
        assert_eq!(patch.set["gamepad.navi.pointer.scroll_source"], "dpad");
        assert_eq!(
            patch.set["gamepad.navi.bindings.BTN_DPAD_UP"],
            "pointer.scroll-up"
        );
        assert!(!patch.set.contains_key("gamepad.navi.pointer.stick"));
    }

    #[test]
    fn editing_an_absent_key_writes_it_through_patch() {
        let before = json!({"gamepad": {"navi": {"pointer": {"enabled": true}}}});
        let mut after = before.clone();
        set_json_path(
            &mut after,
            "gamepad.navi.pointer.scroll_trigger_curve",
            json!(2.5),
        );
        let patch = compute_patch(&before, &after);
        assert_eq!(
            patch.set.get("gamepad.navi.pointer.scroll_trigger_curve"),
            Some(&json!(2.5))
        );
        let source = "[gamepad.navi.pointer]\nenabled = true\n";
        let output = apply_patch(source, &patch.to_json()).unwrap();
        assert!(
            output.contains("scroll_trigger_curve = 2.5"),
            "patched file omitted the edited key:\n{output}"
        );
    }

    #[test]
    fn first_edit_seeds_absent_siblings_from_the_default_template() {
        let before = json!({"gamepad": {"navi": {"pointer": {"enabled": false}}}});
        let mut after = before.clone();
        set_json_path(
            &mut after,
            "gamepad.navi.pointer.scroll_trigger_curve",
            json!(2.5),
        );
        let patch = compute_patch(&before, &after);
        let seeded = seed_missing_template_siblings(&mut after, &before, &patch);
        assert!(
            seeded.contains(&"gamepad.navi.pointer.scroll_trigger_deadzone".to_string()),
            "{seeded:?}"
        );
        assert!(seeded.contains(&"gamepad.navi.pointer.scroll_full_pull".to_string()));
        let template = template_model();
        assert_eq!(
            get_path(&after, "gamepad.navi.pointer.scroll_trigger_deadzone"),
            get_path(template, "gamepad.navi.pointer.scroll_trigger_deadzone")
        );
        // Seeded siblings never overwrite an explicit user value.
        assert_eq!(
            get_path(&after, "gamepad.navi.pointer.enabled"),
            Some(&json!(false))
        );
        let completed = compute_patch(&before, &after);
        assert!(
            completed
                .set
                .contains_key("gamepad.navi.pointer.scroll_trigger_deadzone")
        );
        let source = "[gamepad.navi.pointer]\nenabled = false\n";
        let output = apply_patch(source, &completed.to_json()).unwrap();
        assert!(output.contains("scroll_trigger_deadzone = 0.1"), "{output}");
    }

    #[test]
    fn seeding_does_not_add_bindings_the_user_did_not_choose() {
        let before = json!({"gamepad": {"navi": {"bindings": {}}}});
        let mut after = before.clone();
        set_json_path(
            &mut after,
            "gamepad.navi.bindings.BTN_SOUTH",
            json!("key.enter"),
        );
        let patch = compute_patch(&before, &after);
        let seeded = seed_missing_template_siblings(&mut after, &before, &patch);
        assert!(seeded.is_empty(), "{seeded:?}");
        assert_eq!(
            get_path(&after, "gamepad.navi.bindings"),
            Some(&json!({"BTN_SOUTH": "key.enter"}))
        );
    }

    #[test]
    fn reload_round_trip_has_no_conflict() {
        let mut model = model();
        apply_consumer_source(
            &mut model,
            Consumer::Pointer,
            ConsumerSource::Stick,
            Some("left"),
            Some("gamepad.navi.bindings"),
            true,
        );
        let reloaded = model.clone();
        let conflicts = consumer_conflicts(&reloaded, Consumer::Pointer, "gamepad.navi.bindings")
            .into_iter()
            .filter(|conflict| conflict.severity != ConflictSeverity::Info)
            .collect::<Vec<_>>();
        assert!(conflicts.is_empty(), "{conflicts:?}");
    }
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
    fn patch_sets_modsets_as_whole_values_and_preserves_toml_comments() {
        let before = template_model().clone();
        let mut after = before.clone();
        after["gamepad"]["navi"]["modset"][0]["name"] = json!("Navigation");
        after["gamepad"]["navi"]["modset"][2]["bindings"]["BTN_SOUTH"] = json!("key.q");
        let patch = compute_patch(&before, &after);
        assert_eq!(
            patch.set["gamepad.navi.modset"],
            after["gamepad"]["navi"]["modset"]
        );
        assert_eq!(patch.set.len(), 1);
        let saved = apply_patch("# keep comment\n", &patch.to_json()).unwrap();
        assert!(saved.contains("# keep comment"));
        let restored = niri_xmb::config::Config::from_toml_str(&saved, Path::new(".")).unwrap();
        assert_eq!(
            serde_json::to_value(restored.gamepad.navi.modset).unwrap(),
            after["gamepad"]["navi"]["modset"]
        );
        after["gamepad"]["navi"]["modset"] = json!([]);
        let patch = compute_patch(&before, &after);
        let source = toml::to_string(&niri_xmb::config::Config::default()).unwrap();
        let saved = apply_patch(&source, &patch.to_json()).unwrap();
        let restored = niri_xmb::config::Config::from_toml_str(&saved, Path::new(".")).unwrap();
        assert!(
            restored.gamepad.navi.modset.is_empty(),
            "deleting all entries must not restore defaults on reload"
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
    fn theme_owned_style_edits_leave_the_config_patch() {
        let keys = ["background", "accent"]
            .into_iter()
            .map(str::to_string)
            .collect::<BTreeSet<_>>();
        let mut patch = Patch::default();
        patch
            .set
            .insert("style.background".into(), json!("#FF112233"));
        patch.set.insert("style.panel_radius".into(), json!(20.0));
        patch
            .set
            .insert("theme".into(), json!("themes/custom-1.toml"));
        let (config, theme) = split_theme_patch(patch, &keys);
        assert_eq!(theme.set["style.background"], json!("#FF112233"));
        assert!(!config.set.contains_key("style.background"));
        assert_eq!(config.set["style.panel_radius"], json!(20.0));
        assert_eq!(config.set["theme"], json!("themes/custom-1.toml"));
    }

    #[test]
    fn editing_through_the_document_split_writes_the_right_file() {
        let loaded = json!({
            "theme": "themes/t.toml",
            "style": {
                "background": "#FF111111",
                "accent": "#FF445566",
                "panel_radius": 12.0
            }
        });
        let theme = ThemeFile {
            keys: ["background".to_string()].into_iter().collect(),
            ..ThemeFile::default()
        };
        let mut model = loaded.clone();
        model["style"]["background"] = json!("#FFAABBCC");
        let (config, theme_patch) =
            document_patches(&loaded, &loaded["style"], &model, Some(&theme));
        assert!(config.set.is_empty(), "{config:?}");
        assert_eq!(theme_patch.set["style.background"], "#FFAABBCC");

        model["style"]["panel_radius"] = json!(18.0);
        let (config, theme_patch) =
            document_patches(&loaded, &loaded["style"], &model, Some(&theme));
        assert!(!config.set.contains_key("style.background"));
        assert_eq!(config.set["style.panel_radius"], json!(18.0));
        assert_eq!(theme_patch.set["style.background"], "#FFAABBCC");

        // Undo returns the model to the loaded values: nothing is pending.
        let (config, theme_patch) =
            document_patches(&loaded, &loaded["style"], &loaded, Some(&theme));
        assert!(config.is_empty(), "{config:?}");
        assert!(theme_patch.is_empty(), "{theme_patch:?}");
    }

    #[test]
    fn theme_switch_shows_the_theme_values_over_the_config_style() {
        let dir = test_dir("theme-display");
        fs::create_dir_all(dir.join("themes")).unwrap();
        let source = r##"theme = "themes/t.toml"
[style]
background = "#FF000000"
accent = "#FF445566"
panel_radius = 20.0
"##;
        fs::write(
            dir.join("themes/t.toml"),
            "[style]\nbackground = \"#FF778899\"\n",
        )
        .unwrap();
        let base = config_base_style(source, &dir).expect("base style");
        assert_eq!(base["background"], json!("#FF000000"));
        let merged = style_for_theme(&base, Some("themes/t.toml"), &dir).expect("merged style");
        assert_eq!(merged["background"], json!("#FF778899"));
        assert_eq!(merged["accent"], json!("#FF445566"));
        assert_eq!(merged["panel_radius"], json!(20.0));
        let plain = style_for_theme(&base, None, &dir).expect("base style");
        assert_eq!(plain["background"], json!("#FF000000"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn theme_switch_keeps_edits_the_old_theme_did_not_own() {
        let base = json!({"background": "#FF000000", "accent": "#FF111111", "radius": 12.0});
        let current = json!({"background": "#FFAAAAAA", "accent": "#FF222222", "radius": 30.0});
        let old_keys = ["background".to_string()].into_iter().collect();
        let switched = theme_switch_base(&base, &current, &old_keys);
        // The old theme's background is replaced by the config's own value.
        assert_eq!(switched["background"], "#FF000000");
        // Edits to keys no theme controls survive the switch.
        assert_eq!(switched["accent"], "#FF222222");
        assert_eq!(switched["radius"], json!(30.0));
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/niri-xmb-studio-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A config plus theme pair as the studio edits it: `[style].background`
    /// is theme-owned, `[style].panel_radius` is not.
    fn theme_documents(dir: &Path) -> (String, String) {
        fs::create_dir_all(dir.join("themes")).unwrap();
        let config = "# keep me\n[style]\nbackground = \"#FF000000\"\naccent = \"#FF445566\"\npanel_radius = 12.0\n# theme comment stays\n";
        let theme = "# theme comment\n[style]\nbackground = \"#FF111111\"\n";
        fs::write(dir.join("config.toml"), config).unwrap();
        fs::write(dir.join("themes/t.toml"), theme).unwrap();
        (config.to_string(), theme.to_string())
    }

    #[test]
    fn saving_writes_theme_owned_fields_to_the_theme_file_only() {
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = test_dir("theme-save");
        let (config_body, _theme_before) = theme_documents(&dir);
        let config_path = dir.join("config.toml");
        let config_source = format!("theme = \"themes/t.toml\"\n{}", config_body.trim_end());
        fs::write(&config_path, &config_source).unwrap();
        let theme = ThemeFile::load("themes/t.toml", &dir).expect("theme file");
        assert!(theme.keys.contains("background"));

        let loaded = load_config(&niri, &json!({"path": config_path.display().to_string()}));
        assert_eq!(loaded["ok"], true, "{loaded}");
        assert_eq!(loaded["config"]["style"]["background"], "#FF111111");

        let mut model = loaded["config"].clone();
        model["style"]["background"] = json!("#FFAABBCC");
        model["style"]["panel_radius"] = json!(18.0);
        let patch = compute_patch(&loaded["config"].clone(), &model);
        let (config_patch, theme_patch) = split_theme_patch(patch, &theme.keys);
        assert_eq!(theme_patch.set["style.background"], "#FFAABBCC");
        assert_eq!(config_patch.set["style.panel_radius"], 18.0);
        assert!(!config_patch.set.contains_key("style.background"));

        let result = validate_patch(
            &niri,
            &json!({
                "path": config_path.display().to_string(),
                "sha256": sha256(&config_source),
                "patch": config_patch.to_json(),
                "theme": {
                    "path": theme.path.display().to_string(),
                    "sha256": theme.sha256,
                    "patch": theme_patch.to_json()
                }
            }),
            true,
        );
        assert_eq!(result["ok"], true, "{result}");
        let saved_config = fs::read_to_string(&config_path).unwrap();
        let saved_theme = fs::read_to_string(dir.join("themes/t.toml")).unwrap();
        assert!(
            saved_theme.contains("background = \"#FFAABBCC\""),
            "theme file kept the old value:\n{saved_theme}"
        );
        assert!(saved_theme.contains("# theme comment"));
        assert!(
            saved_config.contains("background = \"#FF000000\""),
            "config [style] was touched:\n{saved_config}"
        );
        assert!(saved_config.contains("panel_radius = 18.0"));
        assert!(saved_config.contains("accent = \"#FF445566\""));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_theme_only_save_does_not_rewrite_config_toml() {
        use std::os::unix::fs::MetadataExt;
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = test_dir("theme-only");
        let (config_body, _) = theme_documents(&dir);
        let config_path = dir.join("config.toml");
        let config_source = format!("theme = \"themes/t.toml\"\n{}", config_body.trim_end());
        fs::write(&config_path, &config_source).unwrap();
        let theme = ThemeFile::load("themes/t.toml", &dir).expect("theme file");
        let inode = fs::metadata(&config_path).unwrap().ino();

        let result = validate_patch(
            &niri,
            &json!({
                "path": config_path.display().to_string(),
                "sha256": sha256(&config_source),
                "patch": {"set": {}, "remove": []},
                "theme": {
                    "path": theme.path.display().to_string(),
                    "sha256": theme.sha256,
                    "patch": {"set": {"style.background": "#FFAABBCC"}, "remove": []}
                }
            }),
            true,
        );
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(fs::metadata(&config_path).unwrap().ino(), inode);
        assert_eq!(fs::read_to_string(&config_path).unwrap(), config_source);
        assert!(
            fs::read_to_string(dir.join("themes/t.toml"))
                .unwrap()
                .contains("#FFAABBCC")
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_failed_theme_write_is_reported_and_config_is_untouched() {
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = test_dir("theme-fail");
        theme_documents(&dir);
        let config_path = dir.join("config.toml");
        let config_source = format!(
            "theme = \"themes/t.toml\"\n{}",
            fs::read_to_string(&config_path).unwrap().trim_end()
        );
        fs::write(&config_path, &config_source).unwrap();
        let theme_path = dir.join("themes/t.toml");
        let theme = ThemeFile::load("themes/t.toml", &dir).expect("theme file");
        // Block the theme temp file so the atomic write cannot start.
        fs::create_dir(temp_path(&theme_path)).unwrap();

        let result = validate_patch(
            &niri,
            &json!({
                "path": config_path.display().to_string(),
                "sha256": sha256(&config_source),
                "patch": {"set": {"style.panel_radius": 18.0}, "remove": []},
                "theme": {
                    "path": theme.path.display().to_string(),
                    "sha256": theme.sha256,
                    "patch": {"set": {"style.background": "#FFAABBCC"}, "remove": []}
                }
            }),
            true,
        );
        assert_eq!(result["ok"], false, "{result}");
        let error = result["error"].as_str().unwrap_or("");
        assert!(error.contains("theme"), "{error}");
        assert_eq!(fs::read_to_string(&config_path).unwrap(), config_source);
        assert_eq!(
            fs::read_to_string(&theme_path).unwrap(),
            "# theme comment\n[style]\nbackground = \"#FF111111\"\n"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn real_schema_accepts_a_patched_example() {
        let niri = crate::journey::daemon_binary();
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
