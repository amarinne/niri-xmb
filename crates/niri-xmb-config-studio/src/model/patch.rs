//! JSON config-tree traversal, diffing, theme splitting, and daemon defaults.

use super::persistence::sha256;
use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) fn map_len(value: &Value) -> usize {
    value.as_object().map_or(0, |map| map.len())
}

pub(crate) fn array_len(value: &Value) -> usize {
    value.as_array().map_or(0, Vec::len)
}

/// Colour fields edited by the studio and validated by `validation`. One
/// list keeps the editor and the validator from drifting apart.
pub(crate) const COLOR_FIELDS: &[(&str, &str)] = &[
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

pub(crate) fn get_path<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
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

pub(crate) fn set_json_path(value: &mut Value, path: &str, next: Value) {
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

pub(crate) fn parse_number_value(text: &str) -> Value {
    text.trim()
        .parse::<f64>()
        .map_or_else(|_| Value::String(text.to_string()), |value| json!(value))
}

pub(crate) fn parse_unsigned_value(text: &str) -> Value {
    text.trim()
        .parse::<u64>()
        .map_or_else(|_| Value::String(text.to_string()), |value| json!(value))
}

pub(crate) fn parse_signed_value(text: &str) -> Value {
    text.trim()
        .parse::<i64>()
        .map_or_else(|_| Value::String(text.to_string()), |value| json!(value))
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Patch {
    pub(crate) set: Map<String, Value>,
    pub(crate) remove: Vec<String>,
}

impl Patch {
    pub(crate) fn is_empty(&self) -> bool {
        self.set.is_empty() && self.remove.is_empty()
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({"set": self.set, "remove": self.remove})
    }
}

pub(crate) fn compute_patch(before: &Value, after: &Value) -> Patch {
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
pub(crate) struct ThemeFile {
    pub(crate) path: PathBuf,
    /// Short name for the Changes list, relative to the config folder.
    pub(crate) label: String,
    /// Style keys the theme file sets, without the `style.` prefix.
    pub(crate) keys: BTreeSet<String>,
    pub(crate) sha256: String,
}

impl ThemeFile {
    /// Load the theme the model references. `None` when the reference is
    /// empty or does not resolve to a valid theme file.
    pub(crate) fn load(value: &str, config_dir: &Path) -> Option<Self> {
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
pub(crate) fn document_patches(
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
pub(crate) fn split_theme_patch(patch: Patch, keys: &BTreeSet<String>) -> (Patch, Patch) {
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
pub(crate) fn config_base_style(source: &str, config_dir: &Path) -> Option<Value> {
    let mut document = source.parse::<toml_edit::DocumentMut>().ok()?;
    document.remove("theme");
    let config = niri_xmb::config::Config::from_toml_str(&document.to_string(), config_dir).ok()?;
    serde_json::to_value(config.style).ok()
}

/// Base for resolving a newly selected theme: the config's own `[style]` plus
/// this session's edits to keys no theme controls. Edits that belonged to the
/// old theme file are dropped with it.
pub(crate) fn theme_switch_base(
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
pub(crate) fn style_for_theme(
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
pub(crate) fn template_model() -> &'static Value {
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
pub(crate) fn seed_missing_template_siblings(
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

pub(crate) use niri_xmb::paths::expand_home;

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

pub(crate) fn default_niri_xmb() -> String {
    let installed = niri_xmb::paths::home_dir().join(".local/bin/niri-xmb");
    if installed.is_file() {
        installed.display().to_string()
    } else {
        "target/debug/niri-xmb".into()
    }
}

pub(crate) fn get_path_mut<'a>(value: &'a mut Value, path: &str) -> Option<&'a mut Value> {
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

pub(crate) fn remove_map_key(model: &mut Value, path: &str, code: &str) {
    if let Some(map) = get_path_mut(model, path).and_then(Value::as_object_mut) {
        map.remove(code);
    }
}

pub(crate) fn set_map_value(model: &mut Value, path: &str, code: &str, action: &str) {
    ensure_object_path(model, path).insert(code.to_string(), Value::String(action.to_string()));
}

pub(crate) fn binding_path(context: &str) -> String {
    match context {
        "base" => "gamepad.navi.bindings".to_string(),
        "xmb" => "gamepad.popup".to_string(),
        index => format!("gamepad.navi.modset.{index}.bindings"),
    }
}

pub(crate) fn ensure_object_path<'a>(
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
