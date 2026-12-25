use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

mod gamepad;
mod length;
mod limits;
mod popup;
mod style;
mod validate;

pub use gamepad::*;
pub use length::*;
pub use limits::*;
pub use popup::*;
pub use style::*;
pub use validate::{is_output_name, validate_length, validate_length_json, validate_output_name};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub bars_enabled: bool,
    pub bars: Vec<BarConfig>,
    #[serde(alias = "panel")]
    pub popup: PopupConfig,
    pub peek: PeekConfig,
    pub animation: AnimationConfig,
    pub style: StyleConfig,
    pub behavior: BehaviorConfig,
    pub gamepad: GamepadConfig,
    /// Path to a theme file whose `[style]` table is merged over this one's,
    /// key by key. A leading `~/` expands to `$HOME`; a relative path is
    /// resolved against the directory containing this config file.
    pub theme: Option<String>,
}

impl Config {
    /// Validate a referenced theme with the same parser and semantic checks
    /// used while loading the daemon configuration.
    pub fn validate_theme_reference(theme: &str, config_path: &Path) -> Result<()> {
        let config_dir = config_path.parent().unwrap_or_else(|| Path::new("."));
        load_validated_theme(theme, config_dir).map(|_| ())
    }

    pub fn load(path: &Path) -> Result<Self> {
        let source = match std::fs::read_to_string(path) {
            Ok(source) => source,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match std::fs::symlink_metadata(path) {
                    Err(meta_err) if meta_err.kind() == std::io::ErrorKind::NotFound => {
                        let config = Self::default();
                        config.validate()?;
                        return Ok(config);
                    }
                    Ok(_) => {
                        return Err(error)
                            .with_context(|| format!("broken symlink at {}", path.display()));
                    }
                    Err(meta_err) => {
                        return Err(meta_err)
                            .with_context(|| format!("failed to inspect {}", path.display()));
                    }
                }
            }
            Err(error) => {
                return Err(error).with_context(|| format!("failed to read {}", path.display()));
            }
        };
        let value: toml::Value = toml::from_str(&source).context("failed to parse config")?;
        let config_dir = path.parent().unwrap_or_else(|| Path::new("."));
        let mut config = Self::resolve_toml_value(value, config_dir, false)
            .with_context(|| format!("while loading {}", path.display()))?;
        config.drop_legacy_multi_activator_modsets(path);
        config.warn_mod_button_base_bindings(path);
        config.drop_spaced_output_names(path);
        config
            .validate()
            .context("invalid configuration")
            .with_context(|| format!("while loading {}", path.display()))?;
        Ok(config)
    }

    /// Resolve and validate configuration text. The directory resolves theme references.
    pub fn from_toml_str(source: &str, config_dir: &Path) -> Result<Self> {
        let value: toml::Value = toml::from_str(source).context("failed to parse config")?;
        Self::resolve_toml_value(value, config_dir, true)
    }

    /// Resolve and validate a JSON editor model for preview after edits that
    /// have not yet been written to a TOML file.
    pub fn from_json_value(value: &serde_json::Value, config_dir: &Path) -> Result<Self> {
        reject_duplicate_popup_panel_json(value)?;
        let mut config: Self =
            serde_json::from_value(value.clone()).context("failed to parse config")?;
        if config.theme.is_none() {
            config.reconcile_legacy_switches();
            config.validate().context("invalid configuration")?;
            return Ok(config);
        }
        let value = toml::Value::try_from(config).context("failed to encode config")?;
        Self::resolve_toml_value(value, config_dir, true)
    }

    /// Validate an already-effective JSON config model without re-merging a
    /// referenced theme file from disk over `style`.
    pub fn from_effective_json_value(value: &serde_json::Value) -> Result<Self> {
        reject_duplicate_popup_panel_json(value)?;
        let mut config: Self =
            serde_json::from_value(value.clone()).context("failed to parse config")?;
        if let Some(theme) = config.theme.as_deref() {
            check_theme_reference(theme)?;
        }
        config.reconcile_legacy_switches();
        config.validate().context("invalid configuration")?;
        Ok(config)
    }

    /// Return the validated theme path and style keys for the active theme.
    /// Theme inspection uses the same loader and validation as [`Self::load`].
    pub fn theme_style_keys(theme: &str, config_dir: &Path) -> Result<(PathBuf, Vec<String>)> {
        let (path, value) = load_validated_theme(theme, config_dir)?;
        let keys = value
            .get("style")
            .and_then(toml::Value::as_table)
            .map(|table| table.keys().cloned().collect())
            .unwrap_or_default();
        Ok((path, keys))
    }

    fn resolve_toml_value(
        mut value: toml::Value,
        config_dir: &Path,
        validate: bool,
    ) -> Result<Self> {
        if let Some(table) = value.as_table()
            && table.contains_key("popup")
            && table.contains_key("panel")
        {
            anyhow::bail!("config cannot contain both [popup] and [panel]; use one section name");
        }
        let theme_path = value
            .get("theme")
            .and_then(toml::Value::as_str)
            .map(str::to_owned);
        if let Some(theme) = theme_path {
            let (_resolved, theme_value) = load_validated_theme(&theme, config_dir)?;
            let table = value
                .as_table_mut()
                .expect("top-level config is always a table");
            let style = table
                .entry("style")
                .or_insert_with(|| toml::Value::Table(toml::value::Table::new()));
            let theme_style = theme_value
                .get("style")
                .expect("validated theme has a style table");
            merge_style(style, theme_style);
        }
        let mut config: Self = value.try_into().context("failed to parse config")?;
        config.reconcile_legacy_switches();
        if validate {
            config.validate().context("invalid configuration")?;
        }
        Ok(config)
    }

    /// A mod button only holds its modset. A Base binding left on one from
    /// an older config never runs; say so once per load.
    fn warn_mod_button_base_bindings(&self, path: &Path) {
        let navi = &self.gamepad.navi;
        for set in navi.modset.iter().filter(|set| set.activator.len() == 1) {
            let Ok(GamepadModsetInput::Button(code)) = gamepad_modset_input(&set.activator[0])
            else {
                continue;
            };
            for (button, action) in &navi.bindings {
                if gamepad_button_code(button).ok() == Some(code) {
                    tracing::warn!(
                        path = %path.display(),
                        button = %button,
                        action = %action,
                        modset = %set.display_name(),
                        "ignoring Base binding on a modset button; remove it from gamepad.navi.bindings"
                    );
                }
            }
        }
    }

    /// Drop bars and placements whose output name contains spaces, such as a
    /// monitor's make and model. v0.4.0 loaded them and never matched them to
    /// an output, so existing configs keep starting. Strict validation still
    /// rejects them.
    fn drop_spaced_output_names(&mut self, path: &Path) {
        let keep = |section: &str, output: &str| {
            // Only what v0.4.0 accepted; it already refused the rest.
            let spaced = output.trim() == output
                && output.len() <= 255
                && !output.contains(char::is_control)
                && output.contains(char::is_whitespace);
            if spaced {
                tracing::warn!(
                    path = %path.display(),
                    section,
                    output,
                    "ignoring an entry whose output is not a connector name such as DP-1"
                );
            }
            !spaced
        };
        self.bars.retain(|bar| keep("bars", &bar.output));
        self.popup
            .placements
            .retain(|placement| keep("popup.placements", &placement.output));
    }

    /// Drop chord modsets whose buttons are not all modset keys (such as
    /// v0.4.0's LT Pull+RT Pull) on disk load, so existing configs keep
    /// starting. Strict validation (`from_toml_str` / Studio patch checks)
    /// still rejects them.
    fn drop_legacy_multi_activator_modsets(&mut self, path: &Path) {
        let all = self.gamepad.navi.modset.clone();
        let mut index = 0usize;
        self.gamepad.navi.modset.retain(|set| {
            let current = index;
            index += 1;
            if set.activator.len() > 1
                && !set.activator.iter().all(|input| is_modset_key(&all, input))
            {
                tracing::warn!(
                    path = %path.display(),
                    modset_index = current,
                    modset = %set.display_name(),
                    activator = ?set.activator,
                    "ignoring chord modset whose buttons are not all modset keys; \
                     give each button its own modset or remove the chord"
                );
                return false;
            }
            true
        });
    }

    /// Apply deprecated switches without silently changing behavior.
    ///
    /// `show_urgent_ring = false` used to suppress the `ring` preset. That
    /// combination keeps its meaning by mapping to `urgent_indicator = "none"`;
    /// every other use of the switch is now ignored.
    pub fn reconcile_legacy_switches(&mut self) {
        if self.style.show_urgent_ring == Some(false)
            && self.style.urgent_indicator == UrgentIndicator::Ring
        {
            tracing::warn!(
                "style.show_urgent_ring is deprecated; replace `urgent_indicator = \"ring\"` \
                 plus `show_urgent_ring = false` with `urgent_indicator = \"none\"`"
            );
            self.style.urgent_indicator = UrgentIndicator::None;
        }
        self.style.show_urgent_ring = None;
    }

    /// Validate values that TOML and Serde cannot constrain by type.
    ///
    /// Logical pixel dimensions are limited to 8192. Durations are limited to
    /// 60 seconds. Percent sizes use 0-100, while signed positions use
    /// -100-100. These limits prevent accidental large buffers and timers.
    pub fn validate(&self) -> Result<()> {
        if let Some(error) = self.validate_all().into_iter().next() {
            anyhow::bail!("{error}");
        }
        Ok(())
    }

    pub fn default_path() -> PathBuf {
        crate::paths::default_config_path()
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bars_enabled: true,
            bars: Vec::new(),
            popup: PopupConfig::default(),
            peek: PeekConfig::default(),
            animation: AnimationConfig::default(),
            style: StyleConfig::default(),
            behavior: BehaviorConfig::default(),
            gamepad: GamepadConfig::default(),
            theme: None,
        }
    }
}

/// Reject configs that specify both `[popup]` and its `[panel]` alias.
fn reject_duplicate_popup_panel_json(value: &serde_json::Value) -> Result<()> {
    if let Some(map) = value.as_object()
        && map.contains_key("popup")
        && map.contains_key("panel")
    {
        anyhow::bail!("config cannot contain both [popup] and [panel]; use one section name");
    }
    Ok(())
}

/// Resolve a theme path relative to the config file that referenced it.
///
/// A leading `~/` expands to `$HOME`; an absolute path is used as-is; anything
/// else is resolved relative to `config_dir`.
fn resolve_theme_path(theme: &str, config_dir: &Path) -> PathBuf {
    if let Some(rest) = theme.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    let candidate = PathBuf::from(theme);
    if candidate.is_absolute() {
        candidate
    } else {
        config_dir.join(candidate)
    }
}

/// Reject an empty theme reference before touching the filesystem.
fn check_theme_reference(theme: &str) -> Result<()> {
    if theme.trim().is_empty() {
        anyhow::bail!("theme must not be empty");
    }
    Ok(())
}

/// Resolve, load, and semantically validate a theme reference.
fn load_validated_theme(theme: &str, config_dir: &Path) -> Result<(PathBuf, toml::Value)> {
    check_theme_reference(theme)?;
    let (resolved, value) = load_theme(theme, config_dir)?;
    validate_theme(&value, &resolved)?;
    Ok((resolved, value))
}

fn load_theme(theme: &str, config_dir: &Path) -> Result<(PathBuf, toml::Value)> {
    let resolved = resolve_theme_path(theme, config_dir);
    let source = std::fs::read_to_string(&resolved)
        .with_context(|| format!("failed to read theme {}", resolved.display()))?;
    let value: toml::Value = toml::from_str(&source)
        .with_context(|| format!("failed to parse theme {}", resolved.display()))?;
    Ok((resolved, value))
}

/// Merge a theme's `[style]` table into the base config's `[style]` table,
/// key by key, with the theme's values winning. Keys the theme does not set
/// are left untouched in `base`, so a theme overriding only a few colours
/// does not reset the rest of the style fields to defaults.
fn merge_style(base: &mut toml::Value, theme: &toml::Value) {
    let (Some(base_table), Some(theme_table)) = (base.as_table_mut(), theme.as_table()) else {
        return;
    };
    for (key, value) in theme_table {
        base_table.insert(key.clone(), value.clone());
    }
}

fn validate_theme(theme: &toml::Value, path: &Path) -> Result<()> {
    let table = theme
        .as_table()
        .with_context(|| format!("theme {} must contain a [style] table", path.display()))?;
    let style = table
        .get("style")
        .with_context(|| format!("theme {} is missing required [style] table", path.display()))?;
    if let Some(key) = table.keys().find(|key| key.as_str() != "style") {
        anyhow::bail!(
            "theme {} has unsupported top-level key {key:?}; only [style] is allowed",
            path.display()
        );
    }
    let style_table = style
        .as_table()
        .with_context(|| format!("theme {} field style must be a table", path.display()))?;

    // An unset optional key is absent from the serialized defaults, which
    // would make it look unknown.
    let mut merged = toml::Value::try_from(StyleConfig {
        show_urgent_ring: Some(true),
        ..StyleConfig::default()
    })
    .context("failed to build default style for theme validation")?;
    let known = merged
        .as_table()
        .expect("serialized StyleConfig is a table")
        .keys()
        .cloned()
        .collect::<HashSet<_>>();
    if let Some(key) = style_table.keys().find(|key| !known.contains(*key)) {
        anyhow::bail!("theme {} has unknown style key style.{key}", path.display());
    }
    merge_style(&mut merged, style);
    let parsed: StyleConfig = merged
        .try_into()
        .with_context(|| format!("theme {} has an invalid [style] field", path.display()))?;
    parsed
        .validate()
        .with_context(|| format!("invalid theme {}", path.display()))
}
