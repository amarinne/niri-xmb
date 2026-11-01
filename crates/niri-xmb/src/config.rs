use crate::draw::StyleColor;
use anyhow::{Context, Result};
use evdev::{AbsoluteAxisCode, KeyCode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// Largest logical-pixel length accepted for popup dimensions and bar lengths.
pub const MAX_LOGICAL_DIMENSION_PX: u32 = 8192;
/// Largest size in logical pixels for compact elements such as bar thickness
/// and font sizes.
const MAX_COMPACT_SIZE_PX: u32 = 512;
/// Largest thickness accepted across a bar that runs along a screen edge.
pub const MAX_BAR_THICKNESS_PX: u32 = MAX_COMPACT_SIZE_PX;
/// Longest timeout, in milliseconds, accepted for delays and animations.
pub const MAX_DURATION_MS: u64 = 60_000;
/// Longest wheel-switch repeat interval accepted for a bar.
pub const MAX_BAR_SCROLL_REPEAT_MS: u64 = 5_000;

/// Pointer and scroll tuning bounds shared with the config studio sliders.
pub const POINTER_CURVE_MIN: f32 = 0.05;
pub const POINTER_CURVE_MAX: f32 = 5.0;
pub const POINTER_SPEED_MAX: f32 = 8000.0;
pub const POINTER_MAX_STEP_MAX: f32 = 512.0;
pub const SCROLL_SPEED_MAX: f32 = 1000.0;
/// Smallest and largest multiplier at full decel.
pub const ACCEL_DECEL_MIN: f32 = 0.0;
pub const ACCEL_DECEL_MAX: f32 = 1.0;
/// Smallest and largest multiplier at full accel.
pub const ACCEL_BOOST_MIN: f32 = 1.0;
pub const ACCEL_BOOST_MAX: f32 = 100.0;
pub const ACCEL_SMOOTHING_MAX: f32 = 500.0;
/// Largest analog pull accepted for a layer hold threshold.
pub const TRIGGER_THRESHOLD_MAX: f32 = 1.0;

/// Largest logical-pixel style length accepted by the daemon.
pub const STYLE_LENGTH_MAX: f32 = 2048.0;
/// Largest style font size in logical pixels.
pub const STYLE_FONT_SIZE_MAX: f32 = MAX_COMPACT_SIZE_PX as f32;
/// Largest style icon size in logical pixels.
pub const STYLE_ICON_SIZE_MAX: u32 = 1024;

/// Typical slider ranges for the config studio, in display units.
///
/// These are soft display ranges only: a slider spans one of them so the
/// matching [`Default`] value sits near the middle of the bar, covering
/// values suited to normal use. Validation still uses the `*_MAX` bounds
/// above, and the studio's value box accepts any value the daemon validates —
/// a value outside the bar parks the knob at that end instead of being
/// clamped. Each range is twice its nonzero default, or the default's
/// natural band where zero is not meaningful; the tests in
/// `niri-xmb-config-studio` check them against the actual defaults.
pub mod slider_typical {
    use std::ops::RangeInclusive;

    // Style defaults live in `StyleConfig::default`.
    /// Panel radius, default 16; up to 48 covers the rounder panels used in
    /// normal layouts without making the default sit near one end.
    pub const STYLE_PANEL_RADIUS: RangeInclusive<f64> = 0.0..=48.0;
    /// Popup border width, default 1.5.
    pub const STYLE_BORDER_WIDTH: RangeInclusive<f64> = 0.0..=3.0;
    /// Panel padding, default 6; up to 16 covers the usual generous insets.
    pub const STYLE_PANEL_PADDING: RangeInclusive<f64> = 0.0..=16.0;
    /// Shadow offset, default 0: centred, since a shadow can fall either way.
    pub const STYLE_SHADOW_OFFSET: RangeInclusive<f64> = -8.0..=8.0;
    /// Shadow spread, default 4.
    pub const STYLE_SHADOW_SPREAD: RangeInclusive<f64> = 0.0..=8.0;
    /// Dim alpha in percent, default 50%.
    pub const STYLE_DIM_ALPHA: RangeInclusive<f64> = 0.0..=100.0;
    /// Small-element radius, default 12.
    pub const STYLE_RADIUS: RangeInclusive<f64> = 0.0..=24.0;
    /// Empty-workspace dot radius, default 1.
    pub const STYLE_EMPTY_DOT_RADIUS: RangeInclusive<f64> = 0.0..=2.0;
    /// Icon size, default 32; icons below 16 px are not a normal size.
    pub const STYLE_ICON_SIZE: RangeInclusive<f64> = 16.0..=64.0;
    /// Focused icon size, default 40.
    pub const STYLE_ICON_SIZE_FOCUSED: RangeInclusive<f64> = 20.0..=80.0;
    /// Label font size, default 12.
    pub const STYLE_LABEL_FONT_SIZE: RangeInclusive<f64> = 8.0..=20.0;
    /// Title font size, default 12.
    pub const STYLE_TITLE_FONT_SIZE: RangeInclusive<f64> = 8.0..=20.0;
    /// Popup item gap, default 10.
    pub const STYLE_GAP: RangeInclusive<f64> = 0.0..=20.0;
    /// Canvas gap, default 12.
    pub const STYLE_CANVAS_GAP: RangeInclusive<f64> = 0.0..=24.0;
    /// Column gap, default 10.
    pub const STYLE_COLUMN_GAP: RangeInclusive<f64> = 0.0..=20.0;
    /// Stack gap, default 15.
    pub const STYLE_STACK_GAP: RangeInclusive<f64> = 0.0..=30.0;
    /// Row gap, default 15.
    pub const STYLE_ROW_GAP: RangeInclusive<f64> = 0.0..=30.0;
    /// Urgent ring width, default 1.5.
    pub const STYLE_URGENT_RING_WIDTH: RangeInclusive<f64> = 0.0..=3.0;
    /// Urgent ring padding, default 4.
    pub const STYLE_URGENT_RING_PADDING: RangeInclusive<f64> = 0.0..=8.0;
    /// Urgent glow spread, default 8.
    pub const STYLE_URGENT_GLOW_SPREAD: RangeInclusive<f64> = 0.0..=16.0;
    /// Urgent glow alpha in percent, default 80%: below 40% the glow is
    /// invisible, so the bar starts there.
    pub const STYLE_URGENT_GLOW_ALPHA: RangeInclusive<f64> = 40.0..=100.0;
    /// Urgent badge radius, default 6.
    pub const STYLE_URGENT_BADGE_RADIUS: RangeInclusive<f64> = 0.0..=12.0;
    /// Background angle in degrees, default 180.
    pub const STYLE_BACKGROUND_ANGLE: RangeInclusive<f64> = 0.0..=360.0;

    // Popup defaults live in `PopupConfig`, `PeekConfig`, and `AnimationConfig`.
    // `ConfigLength` rows (`popup.width`, `fixed_x`, …) derive their bar from
    // the default and the unit shown, because the same field can be edited in
    // pixels or as a percentage of a live output.
    /// Focus follow delay, default 250 ms.
    pub const POPUP_FOLLOW_DELAY: RangeInclusive<f64> = 0.0..=500.0;
    /// Peek linger, default 2000 ms.
    pub const PEEK_DURATION: RangeInclusive<f64> = 0.0..=4000.0;
    /// Peek arm grace, default 500 ms.
    pub const PEEK_ARM_GRACE: RangeInclusive<f64> = 0.0..=1000.0;
    /// Peek demote linger, default 1500 ms.
    pub const PEEK_DEMOTE: RangeInclusive<f64> = 0.0..=3000.0;
    /// Panel transition, default 100 ms.
    pub const ANIMATION_PANEL: RangeInclusive<f64> = 0.0..=200.0;
    /// Selection emphasis, default 30 ms.
    pub const ANIMATION_EMPHASIS: RangeInclusive<f64> = 0.0..=60.0;
    /// Canvas scroll, default 110 ms.
    pub const ANIMATION_SCROLL: RangeInclusive<f64> = 0.0..=220.0;
    /// Open scale, default 0.55.
    pub const ANIMATION_OPEN_SCALE: RangeInclusive<f64> = 0.1..=1.0;
    /// Border grab region, default 96.
    pub const BEHAVIOR_GRAB_REGION: RangeInclusive<f64> = 0.0..=192.0;
    /// Drag threshold, default 5.
    pub const BEHAVIOR_DRAG_THRESHOLD: RangeInclusive<f64> = 0.0..=10.0;

    // Bar defaults live in `BarConfig::default`.
    /// Bar width, default 420.
    pub const BAR_WIDTH: RangeInclusive<f64> = 0.0..=840.0;
    /// Bar height, default 38.
    pub const BAR_HEIGHT: RangeInclusive<f64> = 0.0..=76.0;
    /// Bar margin, default 4.
    pub const BAR_MARGIN: RangeInclusive<f64> = 0.0..=8.0;
    /// Bar offset, default 8.
    pub const BAR_OFFSET: RangeInclusive<f64> = 0.0..=16.0;
    /// Wheel repeat interval, default 75 ms.
    pub const BAR_SCROLL_REPEAT: RangeInclusive<f64> = 0.0..=150.0;

    // Pointer and trigger defaults live in `GamepadPointerConfig` and
    // `GamepadPointerAccelConfig::default`.
    /// Stick deadzone in percent, default 10%.
    pub const NAVI_DEADZONE: RangeInclusive<f64> = 0.0..=20.0;
    /// Stick response exponent, default 3.
    pub const NAVI_CURVE: RangeInclusive<f64> = 1.0..=5.0;
    /// Trigger shape exponent, default 4.
    pub const NAVI_TRIGGER_CURVE: RangeInclusive<f64> = 2.0..=5.0;
    /// Pointer speed in px/s, default 3200.
    pub const NAVI_SPEED: RangeInclusive<f64> = 1600.0..=4800.0;
    /// Largest pointer step, default 96.
    pub const NAVI_MAX_STEP: RangeInclusive<f64> = 0.0..=192.0;
    /// Scroll speed in steps/s, default 250.
    pub const NAVI_SCROLL_SPEED: RangeInclusive<f64> = 0.0..=500.0;
    /// Shared hold trigger threshold in percent, default 50%.
    pub const NAVI_TRIGGER_THRESHOLD: RangeInclusive<f64> = 0.0..=100.0;
    /// Decel floor at full pull, default 0.05: a small multiplier, so the bar
    /// spans the low end where the precision tuning lives.
    pub const NAVI_DECEL_FLOOR: RangeInclusive<f64> = 0.0..=0.10;
    /// Boost cap at full pull, default 3.
    pub const NAVI_BOOST_CAP: RangeInclusive<f64> = 1.0..=5.0;
    /// Multiplier smoothing, default 100 ms.
    pub const NAVI_SMOOTHING: RangeInclusive<f64> = 0.0..=200.0;
    /// Analog hold-axis threshold in percent, default 25%.
    pub const NAVI_HOLD_AXIS_THRESHOLD: RangeInclusive<f64> = 0.0..=50.0;
}

const MAX_LOGICAL_DIMENSION: f32 = MAX_LOGICAL_DIMENSION_PX as f32;
const MAX_OFFSET: f32 = MAX_LOGICAL_DIMENSION;
const MAX_ANIMATION_MS: f32 = MAX_DURATION_MS as f32;

/// Valid ranges for a [`ConfigLength`] field. The studio uses this same
/// schema so its unit controls cannot drift from daemon validation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConfigLengthBounds {
    pub min_pixels: f32,
    pub max_pixels: f32,
    pub min_percent: f32,
    pub max_percent: f32,
}

/// The kind of value a [`ConfigLength`] field holds, which selects its
/// daemon-owned validation bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigLengthKind {
    /// A positive panel or canvas dimension.
    Dimension,
    /// A position that may sit on either side of the output's origin.
    Offset,
    /// A nonnegative gap between an edge and the panel.
    Margin,
}

impl ConfigLengthKind {
    /// Bounds the daemon applies to this kind of length.
    pub const fn bounds(self) -> ConfigLengthBounds {
        match self {
            Self::Dimension => ConfigLengthBounds {
                min_pixels: 1.0,
                max_pixels: MAX_LOGICAL_DIMENSION,
                min_percent: 0.1,
                max_percent: 100.0,
            },
            Self::Offset => ConfigLengthBounds {
                min_pixels: -MAX_OFFSET,
                max_pixels: MAX_OFFSET,
                min_percent: -100.0,
                max_percent: 100.0,
            },
            Self::Margin => ConfigLengthBounds {
                min_pixels: 0.0,
                max_pixels: MAX_OFFSET,
                min_percent: 0.0,
                max_percent: 100.0,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub bars_enabled: bool,
    pub bars: Vec<BarConfig>,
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

impl PopupConfig {
    /// Anchor for `output`, or a centred default when it has no entry.
    pub fn placement(&self, output: &str) -> PopupPlacement {
        self.placements
            .iter()
            .find(|placement| placement.output == output)
            .cloned()
            .unwrap_or_default()
    }
}

impl Config {
    /// Validate a referenced theme with the same parser and semantic checks
    /// used while loading the daemon configuration.
    pub fn validate_theme_reference(theme: &str, config_path: &Path) -> Result<()> {
        let config_dir = config_path.parent().unwrap_or_else(|| Path::new("."));
        load_validated_theme(theme, config_dir).map(|_| ())
    }

    pub fn load(path: &Path) -> Result<Self> {
        Self::load_with_notes(path).map(|(config, _)| config)
    }

    /// Load and validate the daemon configuration and return the migration
    /// notes for `config-check`.
    ///
    /// Migration runs after parsing and before the final validation, so an old
    /// config that still uses `hold_axes` or a Popup `open` action loads with
    /// the current meaning. Notes describe only changes made by this run.
    pub fn load_with_notes(path: &Path) -> Result<(Self, Vec<String>)> {
        if !path.exists() {
            let mut config = Self::default();
            let notes = config.migrate();
            config.validate()?;
            return Ok((config, notes));
        }
        let source = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        let value: toml::Value = toml::from_str(&source).context("failed to parse config")?;
        let config_dir = path.parent().unwrap_or_else(|| Path::new("."));
        let mut config = Self::resolve_toml_value(value, config_dir, false)
            .with_context(|| format!("while loading {}", path.display()))?;
        let notes = config.migrate();
        config
            .validate()
            .context("invalid configuration")
            .with_context(|| format!("while loading {}", path.display()))?;
        Ok((config, notes))
    }

    /// Resolve and validate configuration text without applying the bindings
    /// migration. The directory is used for relative theme references.
    pub fn from_toml_str(source: &str, config_dir: &Path) -> Result<Self> {
        let value: toml::Value = toml::from_str(source).context("failed to parse config")?;
        Self::resolve_toml_value(value, config_dir, true)
    }

    /// Resolve and validate a JSON editor model without applying the bindings
    /// migration. This is used by the config studio preview after edits that
    /// have not yet been written to a TOML file.
    pub fn from_json_value(value: &serde_json::Value, config_dir: &Path) -> Result<Self> {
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

    /// Apply the bindings migration to this config and return its notes.
    ///
    /// The daemon calls this on load; editors can call it on a deserialized
    /// [`Config`] (TOML or JSON) before saving. Running it on an already
    /// migrated config returns no notes.
    pub fn migrate(&mut self) -> Vec<String> {
        self.gamepad.migrate()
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

    /// Every validation error, in the order [`Self::validate`] would report
    /// them. Editors use this to flag each bad field in place instead of
    /// surfacing only the first error at save time.
    pub fn validate_all(&self) -> Vec<String> {
        let mut errors = Vec::new();
        let mut bar_outputs = HashSet::new();
        for (index, bar) in self.bars.iter().enumerate() {
            collect(
                &mut errors,
                validate_output_name(&bar.output, &format!("bars[{index}].output")),
            );
            if !bar.output.is_empty() && !bar_outputs.insert(&bar.output) {
                errors.push(format!(
                    "bars[{index}].output duplicates output {:?}",
                    bar.output
                ));
            }
            let (max_width, max_height) = match bar.edge {
                Edge::Top | Edge::Bottom => (MAX_LOGICAL_DIMENSION_PX, MAX_BAR_THICKNESS_PX),
                Edge::Left | Edge::Right => (MAX_BAR_THICKNESS_PX, MAX_LOGICAL_DIMENSION_PX),
            };
            collect(
                &mut errors,
                validate_range(&format!("bars[{index}].width"), bar.width, 1, max_width),
            );
            collect(
                &mut errors,
                validate_range(&format!("bars[{index}].height"), bar.height, 1, max_height),
            );
            collect(
                &mut errors,
                validate_range(
                    &format!("bars[{index}].margin"),
                    bar.margin,
                    0,
                    MAX_OFFSET as i32,
                ),
            );
            collect(
                &mut errors,
                validate_range(
                    &format!("bars[{index}].offset"),
                    bar.offset,
                    -(MAX_OFFSET as i32),
                    MAX_OFFSET as i32,
                ),
            );
            collect(
                &mut errors,
                validate_range(
                    &format!("bars[{index}].scroll_repeat_ms"),
                    bar.scroll_repeat_ms,
                    0,
                    MAX_BAR_SCROLL_REPEAT_MS,
                ),
            );
        }

        for (field, value, kind) in [
            ("popup.width", self.popup.width, ConfigLengthKind::Dimension),
            (
                "popup.height",
                self.popup.height,
                ConfigLengthKind::Dimension,
            ),
            (
                "popup.canvas_width",
                self.popup.canvas_width,
                ConfigLengthKind::Dimension,
            ),
            (
                "popup.canvas_height",
                self.popup.canvas_height,
                ConfigLengthKind::Dimension,
            ),
            (
                "popup.fixed_x",
                self.popup.fixed_x,
                ConfigLengthKind::Offset,
            ),
            (
                "popup.fixed_y",
                self.popup.fixed_y,
                ConfigLengthKind::Offset,
            ),
        ] {
            collect(&mut errors, validate_length(field, value, kind.bounds()));
        }
        collect(
            &mut errors,
            validate_range(
                "popup.follow_delay_ms",
                self.popup.follow_delay_ms,
                0,
                MAX_DURATION_MS,
            ),
        );

        let mut placement_outputs = HashSet::new();
        for (index, placement) in self.popup.placements.iter().enumerate() {
            collect(
                &mut errors,
                validate_output_name(
                    &placement.output,
                    &format!("popup.placements[{index}].output"),
                ),
            );
            if !placement.output.is_empty() && !placement_outputs.insert(&placement.output) {
                errors.push(format!(
                    "popup.placements[{index}].output duplicates output {:?}",
                    placement.output
                ));
            }
            collect(
                &mut errors,
                validate_length(
                    &format!("popup.placements[{index}].margin"),
                    placement.margin,
                    ConfigLengthKind::Margin.bounds(),
                ),
            );
        }

        for (field, value) in [
            ("peek.duration_ms", self.peek.duration_ms),
            ("peek.arm_grace_ms", self.peek.arm_grace_ms),
            ("peek.demote_ms", self.peek.demote_ms),
        ] {
            collect(
                &mut errors,
                validate_range(field, value, 0, MAX_DURATION_MS),
            );
        }
        for result in [
            validate_range(
                "animation.panel_ms",
                self.animation.panel_ms,
                0.0,
                MAX_ANIMATION_MS,
            ),
            validate_range(
                "animation.emphasis_ms",
                self.animation.emphasis_ms,
                0.0,
                MAX_ANIMATION_MS,
            ),
            validate_range(
                "animation.scroll_ms",
                self.animation.scroll_ms,
                0.0,
                MAX_ANIMATION_MS,
            ),
            validate_range("animation.open_scale", self.animation.open_scale, 0.1, 2.0),
            validate_range(
                "behavior.drag_threshold",
                self.behavior.drag_threshold,
                0.0,
                MAX_LOGICAL_DIMENSION as f64,
            ),
            validate_range(
                "behavior.popup_grab_region",
                self.behavior.popup_grab_region,
                0.0,
                MAX_LOGICAL_DIMENSION as f64,
            ),
        ] {
            collect(&mut errors, result);
        }
        errors.extend(self.gamepad.validate_all());
        errors.extend(self.style.validate_all());
        if let Some(theme) = &self.theme {
            collect(&mut errors, check_theme_reference(theme));
        }
        errors
    }

    pub fn default_path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("niri-xmb/config.toml")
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

    let mut merged = toml::Value::try_from(StyleConfig::default())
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

fn collect(errors: &mut Vec<String>, result: Result<()>) {
    if let Err(error) = result {
        errors.push(format!("{error:#}"));
    }
}

fn validate_output_name(value: &str, field: &str) -> Result<()> {
    if value.is_empty() || value.trim() != value {
        anyhow::bail!("{field} must be a nonempty output name without surrounding whitespace");
    }
    if value.len() > 255 || value.chars().any(char::is_control) {
        anyhow::bail!("{field} must be at most 255 bytes and contain no control characters");
    }
    Ok(())
}

fn validate_length(field: &str, value: ConfigLength, bounds: ConfigLengthBounds) -> Result<()> {
    match value {
        ConfigLength::Pixels(value) => {
            validate_range(field, value, bounds.min_pixels, bounds.max_pixels)
        }
        ConfigLength::Percent(value) => {
            validate_range(field, value, bounds.min_percent, bounds.max_percent)
        }
    }
}

/// A number that a validation range can be expressed over.
trait RangeValue: Copy + PartialOrd + std::fmt::Display {
    /// Whether the type can hold non-finite values; floats must also reject
    /// them, and their message says so.
    const FLOAT: bool;

    fn is_finite_value(self) -> bool;
}

macro_rules! integer_range_value {
    ($($ty:ty),* $(,)?) => {
        $(
            impl RangeValue for $ty {
                const FLOAT: bool = false;

                fn is_finite_value(self) -> bool {
                    true
                }
            }
        )*
    };
}

integer_range_value!(i32, u32, u64);

impl RangeValue for f32 {
    const FLOAT: bool = true;

    fn is_finite_value(self) -> bool {
        self.is_finite()
    }
}

impl RangeValue for f64 {
    const FLOAT: bool = true;

    fn is_finite_value(self) -> bool {
        self.is_finite()
    }
}

fn validate_range<T: RangeValue>(field: &str, value: T, min: T, max: T) -> Result<()> {
    if !value.is_finite_value() || value < min || value > max {
        if T::FLOAT {
            anyhow::bail!("{field} must be finite and between {min} and {max}; got {value}");
        }
        anyhow::bail!("{field} must be between {min} and {max}; got {value}");
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BarConfig {
    /// Niri connector name, for example `eDP-1` or `HDMI-A-1`.
    pub output: String,
    pub edge: Edge,
    pub align: Align,
    pub width: u32,
    pub height: u32,
    pub margin: i32,
    pub offset: i32,
    pub allow_column_join: bool,
    pub show_workspace_labels: bool,
    pub hide_empty_workspaces: bool,
    pub show_capsule: bool,
    pub show_active_indicator: bool,
    pub scroll_to_switch: bool,
    pub scroll_wrap: bool,
    pub scroll_reverse: bool,
    /// Minimum time between workspace moves from one bar's wheel input.
    /// This keeps a free-spinning wheel smooth without losing ratchet clicks.
    pub scroll_repeat_ms: u64,
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            output: String::new(),
            edge: Edge::Top,
            align: Align::Start,
            width: 420,
            height: 38,
            margin: 4,
            offset: 8,
            allow_column_join: false,
            show_workspace_labels: false,
            hide_empty_workspaces: false,
            show_capsule: true,
            show_active_indicator: true,
            scroll_to_switch: true,
            scroll_wrap: true,
            scroll_reverse: false,
            scroll_repeat_ms: 75,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Start,
    Center,
    End,
}

/// A popup spatial value expressed either in logical pixels or as a percentage
/// of the host output's corresponding logical dimension.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ConfigLength {
    Pixels(f32),
    Percent(f32),
}

impl ConfigLength {
    pub const fn pixels(value: f32) -> Self {
        Self::Pixels(value)
    }

    pub fn resolve(self, total: f32) -> f32 {
        match self {
            Self::Pixels(value) => value,
            Self::Percent(value) => total * value / 100.0,
        }
    }
}

impl Serialize for ConfigLength {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Self::Pixels(value)
                if value.fract() == 0.0
                    && *value >= i64::MIN as f32
                    && *value <= i64::MAX as f32 =>
            {
                serializer.serialize_i64(*value as i64)
            }
            Self::Pixels(value) => serializer.serialize_f32(*value),
            Self::Percent(value) => serializer.serialize_str(&format!("{value}%")),
        }
    }
}

impl<'de> Deserialize<'de> for ConfigLength {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Input {
            Integer(i64),
            Float(f64),
            Text(String),
        }

        match Input::deserialize(deserializer)? {
            Input::Integer(value) => Ok(Self::Pixels(value as f32)),
            Input::Float(value) if value.is_finite() => Ok(Self::Pixels(value as f32)),
            Input::Float(_) => Err(serde::de::Error::custom("length must be finite")),
            Input::Text(value) => {
                let Some(percent) = value.trim().strip_suffix('%') else {
                    return Err(serde::de::Error::custom(
                        "length strings must be percentages such as \"25%\"",
                    ));
                };
                let percent = percent.trim().parse::<f32>().map_err(|_| {
                    serde::de::Error::custom("invalid percentage length; expected e.g. \"25%\"")
                })?;
                if !percent.is_finite() {
                    return Err(serde::de::Error::custom("length must be finite"));
                }
                Ok(Self::Percent(percent))
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupConfig {
    pub outputs: PopupOutputs,
    pub surface_mode: PopupSurfaceMode,
    pub follow_delay_ms: u64,
    pub position: PopupPosition,
    pub width: ConfigLength,
    pub height: ConfigLength,
    pub fixed_x: ConfigLength,
    pub fixed_y: ConfigLength,
    /// Per-output anchors, used when `position = "anchored"`. Outputs without an
    /// entry fall back to centred.
    pub placements: Vec<PopupPlacement>,
    /// Size of one monitor's canvas. Each output gets its own canvas and they
    /// are laid out side by side inside the panel.
    pub canvas_width: ConfigLength,
    pub canvas_height: ConfigLength,
    /// Overlay output names in the corner of each monitor canvas. Drawn on top
    /// of the canvas, so toggling it never changes the panel or canvas layout.
    /// Off by default for the icon-only look.
    pub show_labels: bool,
    pub show_titles: bool,
}

impl Default for PopupConfig {
    fn default() -> Self {
        Self {
            outputs: PopupOutputs::Combined,
            surface_mode: PopupSurfaceMode::Mirror,
            follow_delay_ms: 250,
            position: PopupPosition::Anchored,
            width: ConfigLength::Percent(30.0),
            height: ConfigLength::pixels(370.0),
            fixed_x: ConfigLength::pixels(96.0),
            fixed_y: ConfigLength::pixels(80.0),
            placements: Vec::new(),
            canvas_width: ConfigLength::Percent(25.0),
            canvas_height: ConfigLength::Percent(17.0),
            show_labels: false,
            show_titles: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PopupOutputs {
    Focused,
    All,
    Combined,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PopupSurfaceMode {
    Fixed,
    FollowActive,
    Mirror,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PopupPosition {
    Cursor,
    Fixed,
    Center,
    /// Pin the panel to an edge of whichever monitor hosts it, per
    /// [`PopupConfig::placements`].
    Anchored,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AnchorX {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AnchorY {
    Top,
    #[default]
    Center,
    Bottom,
}

/// Where the panel sits on one particular monitor.
///
/// Each popup surface resolves its placement against its own host output.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupPlacement {
    /// Niri connector name, for example `HDMI-A-1`.
    pub output: String,
    pub x: AnchorX,
    pub y: AnchorY,
    /// Gap kept between the panel and the edges it is anchored to.
    /// Percentage values resolve against width for X and height for Y.
    pub margin: ConfigLength,
}

impl Default for PopupPlacement {
    fn default() -> Self {
        Self {
            output: String::new(),
            x: AnchorX::default(),
            y: AnchorY::default(),
            margin: ConfigLength::pixels(48.0),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UrgentIndicator {
    None,
    Ring,
    Glow,
    #[default]
    Badge,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundMode {
    Flat,
    Linear,
    #[default]
    Radial,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StyleConfig {
    pub background: StyleColor,
    /// Bottom stop of the popup's vertical background gradient. Set equal to
    /// `background` for a flat panel.
    pub background_end: StyleColor,
    /// Panel fill mode. Linear preserves the original top-to-bottom gradient.
    pub background_mode: BackgroundMode,
    /// CSS-style angle for a linear panel fill, from 0 through 360 degrees.
    pub background_angle: f32,
    pub surface: StyleColor,
    pub surface_hover: StyleColor,
    pub border: StyleColor,
    pub border_soft: StyleColor,
    pub accent: StyleColor,
    pub selection_border: StyleColor,
    pub text: StyleColor,
    pub muted: StyleColor,
    /// Colour used by urgent window indicators and workspace urgency markers.
    pub urgent: StyleColor,
    /// Preset used to mark urgent window icons.
    pub urgent_indicator: UrgentIndicator,
    /// Deprecated compatibility switch. `urgent_indicator` alone controls
    /// urgency rendering. An explicit `false` combined with the `ring` preset
    /// maps to `urgent_indicator = "none"` during load; every other value is
    /// ignored.
    #[serde(default)]
    pub show_urgent_ring: Option<bool>,
    /// Stroke width of the urgent window ring in logical pixels.
    pub urgent_ring_width: f32,
    /// Gap between an urgent window icon and its ring in logical pixels.
    pub urgent_ring_padding: f32,
    /// Distance that the `glow` preset extends behind an icon.
    pub urgent_glow_spread: f32,
    /// Maximum opacity of the `glow` preset from 0.0 to 1.0.
    pub urgent_glow_alpha: f32,
    /// Radius of the top-right dot used by the `badge` preset.
    pub urgent_badge_radius: f32,
    /// Drop shadow behind the popup panel.
    pub shadow: StyleColor,
    /// Disc drawn behind a floating window's icon so it stays legible.
    pub floating_backing: StyleColor,
    pub radius: f32,
    /// Corner radius of the popup panel. Larger than `radius`, which applies to
    /// smaller elements such as the urgency ring.
    pub panel_radius: f32,
    pub border_width: f32,
    pub icon_size: u32,
    /// Size of the selected icon. Emphasis by scale is what replaces the
    /// selection box.
    pub icon_size_focused: u32,
    /// Opacity applied to icons outside the selected workspace.
    pub dim_alpha: f32,
    pub gap: f32,

    // Primary popup layout controls, so a theme can change the overall
    // proportions without touching the renderer.
    /// Inset between the panel edge and the canvases.
    pub panel_padding: f32,
    /// Space between one monitor's canvas and the next.
    pub canvas_gap: f32,
    /// Added to `icon_size_focused` to get the horizontal step between windows.
    pub column_gap: f32,
    /// Added to `icon_size` to get the vertical step inside a stacked column.
    pub stack_gap: f32,
    /// Added to `icon_size_focused` to get the vertical step between workspaces.
    pub row_gap: f32,
    /// How far the shadow is offset down and out from the panel.
    pub shadow_offset: f32,
    /// Extra spread of the outer, softer shadow pass.
    pub shadow_spread: f32,
    /// Draw the hover outline around the workspace row under the pointer.
    pub workspace_hover_outline: bool,
    /// Draw the hover outline around the window icon under the pointer.
    pub icon_outline: bool,
    /// Radius of the dot standing in for an empty workspace.
    pub empty_dot_radius: f32,
    /// Font size for workspace and output names.
    pub label_font_size: f32,
    /// Font size for the selected window's title.
    pub title_font_size: f32,
}

impl Default for StyleConfig {
    fn default() -> Self {
        Self {
            background: StyleColor::parse("#f21b2530").expect("built-in colour"),
            background_end: StyleColor::parse("#f20d1117").expect("built-in colour"),
            background_mode: BackgroundMode::Radial,
            background_angle: 180.0,
            surface: StyleColor::parse("#661d2022").expect("built-in colour"),
            surface_hover: StyleColor::parse("#266ed2ff").expect("built-in colour"),
            border: StyleColor::parse("#5c8aa5c0").expect("built-in colour"),
            border_soft: StyleColor::parse("#2a8aa5c0").expect("built-in colour"),
            accent: StyleColor::parse("#ff6ed2ff").expect("built-in colour"),
            selection_border: StyleColor::parse("#666ed2ff").expect("built-in colour"),
            text: StyleColor::parse("#ffe1e2e5").expect("built-in colour"),
            muted: StyleColor::parse("#ffc0c7cd").expect("built-in colour"),
            urgent: StyleColor::parse("#ffffb4ab").expect("built-in colour"),
            urgent_indicator: UrgentIndicator::Badge,
            show_urgent_ring: None,
            urgent_ring_width: 1.5,
            urgent_ring_padding: 4.0,
            urgent_glow_spread: 8.0,
            urgent_glow_alpha: 0.8,
            urgent_badge_radius: 6.0,
            shadow: StyleColor::parse("#4e000000").expect("built-in colour"),
            floating_backing: StyleColor::parse("#be0c1016").expect("built-in colour"),
            radius: 12.0,
            panel_radius: 16.0,
            border_width: 1.5,
            icon_size: 32,
            icon_size_focused: 40,
            dim_alpha: 0.5,
            gap: 10.0,
            panel_padding: 6.0,
            canvas_gap: 12.0,
            column_gap: 10.0,
            stack_gap: 15.0,
            row_gap: 15.0,
            shadow_offset: 0.0,
            shadow_spread: 4.0,
            workspace_hover_outline: true,
            icon_outline: true,
            empty_dot_radius: 1.0,
            label_font_size: 12.0,
            title_font_size: 12.0,
        }
    }
}

impl StyleConfig {
    fn validate(&self) -> Result<()> {
        if let Some(error) = self.validate_all().into_iter().next() {
            anyhow::bail!("{error}");
        }
        Ok(())
    }

    fn validate_all(&self) -> Vec<String> {
        let mut errors = Vec::new();
        for (field, value) in [
            ("style.urgent_ring_width", self.urgent_ring_width),
            ("style.urgent_ring_padding", self.urgent_ring_padding),
            ("style.urgent_glow_spread", self.urgent_glow_spread),
            ("style.urgent_badge_radius", self.urgent_badge_radius),
            ("style.radius", self.radius),
            ("style.panel_radius", self.panel_radius),
            ("style.border_width", self.border_width),
            ("style.gap", self.gap),
            ("style.panel_padding", self.panel_padding),
            ("style.canvas_gap", self.canvas_gap),
            ("style.column_gap", self.column_gap),
            ("style.stack_gap", self.stack_gap),
            ("style.row_gap", self.row_gap),
            ("style.shadow_spread", self.shadow_spread),
            ("style.empty_dot_radius", self.empty_dot_radius),
        ] {
            collect(
                &mut errors,
                validate_range(field, value, 0.0, STYLE_LENGTH_MAX),
            );
        }
        for result in [
            validate_range(
                "style.shadow_offset",
                self.shadow_offset,
                -STYLE_LENGTH_MAX,
                STYLE_LENGTH_MAX,
            ),
            validate_range("style.dim_alpha", self.dim_alpha, 0.0, 1.0),
            validate_range("style.urgent_glow_alpha", self.urgent_glow_alpha, 0.0, 1.0),
            validate_range("style.background_angle", self.background_angle, 0.0, 360.0),
            validate_range(
                "style.label_font_size",
                self.label_font_size,
                1.0,
                STYLE_FONT_SIZE_MAX,
            ),
            validate_range(
                "style.title_font_size",
                self.title_font_size,
                1.0,
                STYLE_FONT_SIZE_MAX,
            ),
            validate_range("style.icon_size", self.icon_size, 1, STYLE_ICON_SIZE_MAX),
            validate_range(
                "style.icon_size_focused",
                self.icon_size_focused,
                1,
                STYLE_ICON_SIZE_MAX,
            ),
        ] {
            collect(&mut errors, result);
        }
        errors
    }
}

/// Timing and easing of the popup's transitions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AnimationConfig {
    /// With this off every transition is applied instantly.
    pub enabled: bool,
    /// Panel open and close, in milliseconds.
    pub panel_ms: f32,
    /// Selection and hover emphasis, in milliseconds.
    pub emphasis_ms: f32,
    /// Canvas scrolling under the focal point, in milliseconds.
    pub scroll_ms: f32,
    /// Scale the panel grows from when opening. 1.0 disables the scale.
    pub open_scale: f32,
}

impl Default for AnimationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            panel_ms: 100.0,
            emphasis_ms: 30.0,
            scroll_ms: 110.0,
            open_scale: 0.55,
        }
    }
}

/// Passive overlay shown while navigating Niri with its own keybinds.
///
/// The popup appears by itself, mirrors where focus has moved to, and hides
/// again once navigation stops. It never takes pointer or keyboard input, so
/// the keybinds driving the navigation keep working.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PeekConfig {
    pub enabled: bool,
    /// How long the overlay lingers after the last focus change. Each further
    /// change restarts the countdown, so it stays up while you keep moving.
    pub duration_ms: u64,
    /// Let the pointer take the overlay over instead of it staying click-through.
    ///
    /// The overlay accepts pointer input over the panel rectangle only, and only
    /// while it is on screen. Moving onto it holds it open; clicking it turns it
    /// into a full manual session in place. The keyboard is never taken, so the
    /// keybinds that raised the overlay keep working while the pointer rests on
    /// it.
    ///
    /// On by default: a click on the overlay promotes it in place.
    pub pointer_promote: bool,
    /// Allow moving an armed peek from its border. Off keeps peek passive.
    pub move_popup: bool,
    /// How long the overlay stays click-through after appearing.
    ///
    /// A click already travelling towards whatever the overlay just covered must
    /// still land there, so the pointer region is withheld for this long.
    pub arm_grace_ms: u64,
    /// How long the overlay lingers after the pointer leaves it again.
    ///
    /// Shorter than `duration_ms`: the user just declined it by moving away, and
    /// the full countdown would read as the panel refusing to go.
    pub demote_ms: u64,
}

impl Default for PeekConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            duration_ms: 2000,
            pointer_promote: true,
            move_popup: true,
            arm_grace_ms: 500,
            demote_ms: 1500,
        }
    }
}

/// How keyboard navigation in the popup relates to Niri's real focus.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NavigationMode {
    /// Move a selection inside the popup and apply it only on confirm.
    Deferred,
    /// Move Niri's focus with every step, alt-tab style.
    Live,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BehaviorConfig {
    /// `deferred` queues the move until confirmed; `live` follows immediately.
    pub navigation: NavigationMode,
    pub drag_threshold: f64,
    /// Allow a manual popup to move when its border is pressed and held.
    pub move_popup: bool,
    /// Border inset, in logical pixels, that starts a popup move press.
    pub popup_grab_region: f64,
    pub empty_drop_floats: bool,
    pub floating_drop_tiles: bool,
    pub focus_after_drop: bool,
    pub snap_cursor_after_drop: bool,
    pub close_on_window_click: bool,
    pub close_on_workspace_click: bool,
    pub close_on_drop: bool,
    /// Close when Niri focus changes outside an XMB action.
    pub close_on_external_focus_change: bool,
    /// Close the manual popup when a click lands outside it. When false,
    /// outside clicks pass through without closing; use
    /// `replay_outside_click` to control click replay after dismissal.
    pub close_on_outside_click: bool,
    /// Replay a captured outside click after manual mode closes.
    pub replay_outside_click: bool,
    pub close_on_escape: bool,
}

impl Default for BehaviorConfig {
    fn default() -> Self {
        Self {
            navigation: NavigationMode::Live,
            drag_threshold: 5.0,
            move_popup: true,
            popup_grab_region: 96.0,
            empty_drop_floats: false,
            floating_drop_tiles: false,
            focus_after_drop: false,
            snap_cursor_after_drop: true,
            close_on_window_click: true,
            close_on_workspace_click: false,
            close_on_drop: false,
            close_on_external_focus_change: false,
            close_on_outside_click: true,
            replay_outside_click: false,
            close_on_escape: true,
        }
    }
}

/// Optional built-in controller layout.
///
/// `Auto` detects the layout per device from its name, USB identity, and
/// capabilities. `None` keeps the explicit `buttons` map only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GamepadPreset {
    #[default]
    None,
    Auto,
    Xbox,
    Ds4,
    /// Flydigi native layout, including exposed paddle buttons.
    Flydigi,
}

/// Game or desktop-navigation mode for the controller.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GamepadMode {
    #[default]
    Game,
    Navi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GamepadPointerStick {
    Left,
    Right,
}

/// Which input drives a pointer or scroll consumer.
///
/// `auto` is the legacy additive behaviour: the configured stick and any
/// `pointer.move-*` / `pointer.scroll-*` bindings both contribute. `stick`
/// disables the digital bindings and `dpad` parks the stick, so an explicit
/// choice can never leave two sources moving the same consumer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerSource {
    #[default]
    Auto,
    Stick,
    Dpad,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerButton {
    Left,
    Right,
    Middle,
    Side,
    Extra,
}

impl PointerButton {
    pub fn code(self) -> u16 {
        match self {
            Self::Left => KeyCode::BTN_LEFT.0,
            Self::Right => KeyCode::BTN_RIGHT.0,
            Self::Middle => KeyCode::BTN_MIDDLE.0,
            Self::Side => KeyCode::BTN_SIDE.0,
            Self::Extra => KeyCode::BTN_EXTRA.0,
        }
    }
}

/// Immediate compositor action emitted by a navi binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NaviNiriAction {
    FocusWorkspacePrev,
    FocusWorkspaceNext,
    FocusWindowPrev,
    FocusWindowNext,
    MoveWindowWorkspacePrev,
    MoveWindowWorkspaceNext,
    MoveColumnLeft,
    MoveColumnRight,
    FocusMonitorPrev,
    FocusMonitorNext,
    MoveWindowMonitorPrev,
    MoveWindowMonitorNext,
    ToggleOverview,
    CloseWindow,
}

/// An action resolved from a navi button or layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NaviAction {
    Pointer(PointerButton),
    Scroll(i8),
    /// Horizontal wheel step: negative scrolls left, positive right.
    ScrollH(i8),
    Move(i16, i16),
    Niri(NaviNiriAction),
    XmbOpen,
    /// Emit a Linux input key through the daemon's virtual keyboard device.
    Key(u16),
}

/// Parse a navi action string from the config.
pub fn parse_navi_action(value: &str) -> Result<NaviAction> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(name) = value
        .strip_prefix("key.")
        .or_else(|| value.strip_prefix("keyboard."))
    {
        return Ok(NaviAction::Key(keyboard_key_code(name)?));
    }
    let action = match value.as_str() {
        "pointer.left" => NaviAction::Pointer(PointerButton::Left),
        "pointer.right" => NaviAction::Pointer(PointerButton::Right),
        "pointer.middle" => NaviAction::Pointer(PointerButton::Middle),
        "pointer.back" | "pointer.side" | "pointer.m4" => NaviAction::Pointer(PointerButton::Side),
        "pointer.forward" | "pointer.extra" | "pointer.m5" => {
            NaviAction::Pointer(PointerButton::Extra)
        }
        "pointer.move-up" | "pointer.up" => NaviAction::Move(0, -1),
        "pointer.move-down" | "pointer.down" => NaviAction::Move(0, 1),
        "pointer.move-left" | "pointer.left-move" => NaviAction::Move(-1, 0),
        "pointer.move-right" | "pointer.right-move" => NaviAction::Move(1, 0),
        "pointer.scroll-up" => NaviAction::Scroll(-1),
        "pointer.scroll-down" => NaviAction::Scroll(1),
        "pointer.scroll-left" => NaviAction::ScrollH(-1),
        "pointer.scroll-right" => NaviAction::ScrollH(1),
        "xmb.open" => NaviAction::XmbOpen,
        "niri.focus-workspace-prev" => NaviAction::Niri(NaviNiriAction::FocusWorkspacePrev),
        "niri.focus-workspace-next" => NaviAction::Niri(NaviNiriAction::FocusWorkspaceNext),
        "niri.focus-window-prev" => NaviAction::Niri(NaviNiriAction::FocusWindowPrev),
        "niri.focus-window-next" => NaviAction::Niri(NaviNiriAction::FocusWindowNext),
        "niri.move-window-workspace-prev" => {
            NaviAction::Niri(NaviNiriAction::MoveWindowWorkspacePrev)
        }
        "niri.move-window-workspace-next" => {
            NaviAction::Niri(NaviNiriAction::MoveWindowWorkspaceNext)
        }
        "niri.move-column-left" => NaviAction::Niri(NaviNiriAction::MoveColumnLeft),
        "niri.move-column-right" => NaviAction::Niri(NaviNiriAction::MoveColumnRight),
        "niri.focus-monitor-prev" => NaviAction::Niri(NaviNiriAction::FocusMonitorPrev),
        "niri.focus-monitor-next" => NaviAction::Niri(NaviNiriAction::FocusMonitorNext),
        "niri.move-window-monitor-prev" => NaviAction::Niri(NaviNiriAction::MoveWindowMonitorPrev),
        "niri.move-window-monitor-next" => NaviAction::Niri(NaviNiriAction::MoveWindowMonitorNext),
        "niri.toggle-overview" => NaviAction::Niri(NaviNiriAction::ToggleOverview),
        "niri.close-window" => NaviAction::Niri(NaviNiriAction::CloseWindow),
        _ => anyhow::bail!(
            "unknown gamepad navi action {value:?}; expected a pointer, keyboard, xmb, or niri action"
        ),
    };
    Ok(action)
}

/// Parse a compact keyboard action name such as `key.esc`, `key.enter`, or
/// `key.leftctrl`. Full evdev names (`key.KEY_ESC`) are accepted as well.
fn keyboard_key_code(name: &str) -> Result<u16> {
    let name = name.trim().to_ascii_uppercase();
    let alias = match name.as_str() {
        "ESC" | "ESCAPE" => "ESC",
        "RETURN" => "ENTER",
        "CTRL" => "LEFTCTRL",
        "SHIFT" => "LEFTSHIFT",
        "ALT" => "LEFTALT",
        "SUPER" | "META" | "WIN" => "LEFTMETA",
        "DEL" => "DELETE",
        "BACKSPACE" => "BACKSPACE",
        "SPACE" => "SPACE",
        "TAB" => "TAB",
        "UP" => "UP",
        "DOWN" => "DOWN",
        "LEFT" => "LEFT",
        "RIGHT" => "RIGHT",
        _ => name.as_str(),
    };
    let code_name = if alias.starts_with("KEY_") {
        alias.to_string()
    } else {
        format!("KEY_{alias}")
    };
    KeyCode::from_str(&code_name)
        .map(|code| code.code())
        .with_context(|| format!("unknown keyboard key {name:?}; use key.<name> or key.KEY_<name>"))
}

/// Parse an absolute axis name or 16-bit decimal/hex code.
pub fn gamepad_axis_code(name: &str) -> Result<u16> {
    let name = name.trim();
    if name.is_empty() {
        anyhow::bail!("gamepad axis name must not be empty");
    }
    let code = match name {
        "ABS_X" => AbsoluteAxisCode::ABS_X.0,
        "ABS_Y" => AbsoluteAxisCode::ABS_Y.0,
        "ABS_Z" => AbsoluteAxisCode::ABS_Z.0,
        "ABS_RX" => AbsoluteAxisCode::ABS_RX.0,
        "ABS_RY" => AbsoluteAxisCode::ABS_RY.0,
        "ABS_RZ" => AbsoluteAxisCode::ABS_RZ.0,
        _ => {
            let number =
                if let Some(hex) = name.strip_prefix("0x").or_else(|| name.strip_prefix("0X")) {
                    u16::from_str_radix(hex, 16).ok()
                } else {
                    name.parse::<u16>().ok()
                };
            number.with_context(|| {
                format!("unknown gamepad axis {name:?}; use an ABS name or a 16-bit code")
            })?
        }
    };
    Ok(code)
}

/// Where a speed pedal (brake or gas) reads its pull from: an analog trigger
/// axis, or any button treated as a binary 0/1 pedal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PedalInput {
    Axis(u16),
    Button(u16),
}

/// Parse a pedal input: `ABS_Z` / `ABS_RZ` (or their codes) are the analog
/// triggers; any other evdev button name or code is a binary pedal.
pub fn pedal_input(name: &str) -> Result<PedalInput> {
    let name = name.trim();
    match gamepad_axis_code(name) {
        Ok(code) if code == AbsoluteAxisCode::ABS_Z.0 || code == AbsoluteAxisCode::ABS_RZ.0 => {
            Ok(PedalInput::Axis(code))
        }
        Ok(_) if name.starts_with("ABS_") => {
            anyhow::bail!("must be a trigger axis (ABS_Z or ABS_RZ) or a button, got {name:?}")
        }
        _ => gamepad_button_code(name).map(PedalInput::Button),
    }
}

/// One action a gamepad input can trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GamepadAction {
    Up,
    Down,
    Left,
    Right,
    /// Next output; matches Tab in the popup.
    Tab,
    /// Previous output; matches Shift+Tab in the popup.
    Back,
    /// Activate the selected window or workspace; matches Return.
    Confirm,
    /// Close the manual popup; matches Escape and follows `close_on_escape`.
    Close,
    /// Show the manual popup from hidden or peek. Also emitted by the
    /// configured simultaneous open combo.
    Open,
}

/// Optional evdev gamepad button map.
///
/// Gamepads are read outside the Wayland seat. The daemon only grabs the
/// device while navi mode is active.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GamepadConfig {
    pub enabled: bool,
    /// Built-in layout, automatic detection, or no preset. Explicit
    /// `buttons` entries override preset entries by evdev code.
    pub preset: GamepadPreset,
    /// Absolute evdev event device paths. Empty means discover stable
    /// `/dev/input/by-id/*-event-joystick` and `*-event-gamepad` symlinks.
    pub devices: Vec<String>,
    /// evdev button name such as `BTN_SOUTH`, or a 16-bit decimal/hex code,
    /// mapped to one manual-popup action. These override preset entries.
    pub buttons: BTreeMap<String, GamepadAction>,
    /// At least two unique evdev button names or 16-bit codes held together to
    /// open the manual popup. Empty disables the combo.
    pub open_combo: Vec<String>,
    /// Game/navi mode and capture behavior.
    pub mode: GamepadModeConfig,
    /// Desktop-navigation pointer, bindings, and modifier layers.
    pub navi: GamepadNaviConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadModeConfig {
    pub default: GamepadMode,
    /// At least two unique codes; empty disables the mode toggle.
    pub toggle: Vec<String>,
    /// Grab the device while navi is active so games do not receive nav input.
    pub grab_in_navi: bool,
    /// Return to game mode when the last controller disconnects.
    pub reset_on_disconnect: bool,
}

impl Default for GamepadModeConfig {
    fn default() -> Self {
        Self {
            default: GamepadMode::Game,
            toggle: vec!["BTN_MODE".into(), "BTN_START".into()],
            grab_in_navi: true,
            reset_on_disconnect: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadPointerAccelConfig {
    pub enabled: bool,
    /// Multiplier at full left trigger. 0.0 is a full stop at full pull; short
    /// of it the factor follows the curve toward 0.01.
    pub decel_floor: f32,
    /// Multiplier at full right trigger.
    pub boost_cap: f32,
    /// Time constant for multiplier changes, in milliseconds.
    pub smoothing_ms: f32,
}

/// Decel factor at a shaped pull (0..=1): `floor^shape`. A floor of exactly 0
/// follows the same curve with 0.01 standing in (`0^shape` would stop at the
/// deadzone), and becomes a true 0 only at full pull.
pub fn decel_factor(floor: f32, shape: f32) -> f32 {
    const ZERO_FLOOR_STAND_IN: f32 = 0.01;
    if floor != 0.0 {
        floor.powf(shape)
    } else if shape >= 1.0 {
        0.0
    } else {
        ZERO_FLOOR_STAND_IN.powf(shape)
    }
}

impl Default for GamepadPointerAccelConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            decel_floor: 0.05,
            boost_cap: 3.0,
            smoothing_ms: 100.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GamepadTriggerPoint {
    /// Absolute trigger pull in 0..1, after the trigger deadzone.
    pub pull: f32,
    /// Effective shaped pull in 0..1.
    pub output: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedSocd {
    /// The most recently pressed speed input wins.
    Last,
    /// The earliest still-held speed input wins.
    First,
    /// Both speed inputs cancel: holding both produces no speed change.
    Cancel,
    /// Both speed inputs multiply, preserving the original behavior.
    #[default]
    Multiply,
    /// Deceleration (LT/brake) wins while both are held.
    PrioDecel,
    /// Acceleration (RT/gas) wins while both are held.
    PrioAccel,
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadPointerConfig {
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub scroll_enabled: bool,
    /// Explicit input source for pointer motion. `auto` keeps the legacy
    /// additive stick + `pointer.move-*` behaviour.
    pub source: PointerSource,
    /// Explicit input source for scrolling, same table as [`Self::source`].
    pub scroll_source: PointerSource,
    pub stick: GamepadPointerStick,
    pub deadzone: f32,
    /// Response exponent; 1.0 is linear.
    pub curve: f32,
    /// Logical pixels per second at full deflection.
    pub speed: f32,
    /// Maximum pointer movement emitted in one frame. Zero disables the cap.
    pub max_step: f32,
    pub invert_x: bool,
    pub invert_y: bool,
    pub scroll_stick: GamepadPointerStick,
    pub scroll_deadzone: f32,
    /// Response exponent for the deadzoned scroll axis; 1.0 is linear.
    pub scroll_curve: f32,
    /// Wheel steps per second at full deflection.
    pub scroll_speed: f32,
    /// Flips horizontal scrolling from the scroll stick's X axis.
    pub scroll_invert_x: bool,
    pub scroll_invert_y: bool,
    /// Pull at which a trigger in a layer `hold` list counts as held. One
    /// threshold applies to every hold.
    pub trigger_threshold: f32,
    /// Deadzone for analog trigger speed modulation.
    pub trigger_deadzone: f32,
    /// Pull at which analog trigger speed modulation reaches full effect.
    pub trigger_full_pull: f32,
    /// Response exponent for trigger speed modulation.
    pub trigger_curve: f32,
    /// Optional bounded piecewise-linear response points. Empty uses
    /// `trigger_curve` exactly as before.
    pub trigger_points: Vec<GamepadTriggerPoint>,
    /// Deadzone for analog trigger scroll-speed modulation.
    pub scroll_trigger_deadzone: f32,
    /// Pull at which analog trigger scroll-speed modulation reaches full effect.
    pub scroll_trigger_full_pull: f32,
    /// Response exponent for trigger scroll-speed modulation.
    pub scroll_trigger_curve: f32,
    /// Optional bounded piecewise-linear response points for scroll speed.
    /// Empty uses `scroll_trigger_curve` exactly as before.
    pub scroll_trigger_points: Vec<GamepadTriggerPoint>,
    /// Input that decelerates (brakes) pointer and scroll speed: an analog
    /// trigger axis (`ABS_Z`, the default, or `ABS_RZ`) or any button, which
    /// acts as a binary 0/1 pedal.
    #[serde(default = "default_decel_axis")]
    pub decel_axis: String,
    /// Input that accelerates (boosts) pointer and scroll speed, like
    /// `decel_axis`. Defaults to the right trigger, `ABS_RZ`.
    #[serde(default = "default_accel_axis")]
    pub accel_axis: String,
    /// Simultaneous speed-control resolution: `last`, `first`, `cancel`,
    /// `multiply`, `prio_decel`, or `prio_accel`. Only affects pointer/scroll
    /// speed, not trigger bindings or layers.
    #[serde(alias = "trigger_socd")]
    pub speed_socd: SpeedSocd,
    pub accel: GamepadPointerAccelConfig,
    pub scroll_accel: GamepadPointerAccelConfig,
}

impl Default for GamepadPointerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            scroll_enabled: true,
            source: PointerSource::Auto,
            scroll_source: PointerSource::Auto,
            stick: GamepadPointerStick::Left,
            deadzone: 0.10,
            curve: 3.0,
            speed: 3200.0,
            max_step: 96.0,
            invert_x: false,
            invert_y: false,
            scroll_stick: GamepadPointerStick::Right,
            scroll_deadzone: 0.10,
            scroll_curve: 3.0,
            scroll_speed: 250.0,
            scroll_invert_x: false,
            scroll_invert_y: false,
            trigger_threshold: 0.5,
            trigger_deadzone: 0.10,
            trigger_full_pull: 1.0,
            trigger_curve: 4.0,
            trigger_points: Vec::new(),
            scroll_trigger_deadzone: 0.10,
            scroll_trigger_full_pull: 1.0,
            scroll_trigger_curve: 4.0,
            scroll_trigger_points: Vec::new(),
            decel_axis: default_decel_axis(),
            accel_axis: default_accel_axis(),
            speed_socd: SpeedSocd::Last,
            accel: GamepadPointerAccelConfig::default(),
            scroll_accel: GamepadPointerAccelConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GamepadAxisHold {
    pub axis: String,
    #[serde(default = "default_trigger_threshold")]
    pub threshold: f32,
}

/// One input in a layer `hold` list: an evdev button or a trigger axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GamepadHoldInput {
    Button(u16),
    Axis(u16),
}

/// Parse one `gamepad.navi.layers.*.hold` entry.
///
/// Button names and codes are accepted as buttons. Only `ABS_Z` and `ABS_RZ`
/// can be held as axes; another `ABS_*` name is rejected.
pub fn gamepad_hold_input(name: &str) -> Result<GamepadHoldInput> {
    let name = name.trim();
    if name.is_empty() {
        anyhow::bail!("gamepad hold input name must not be empty");
    }
    if name.starts_with("ABS_") {
        let code = gamepad_axis_code(name)?;
        if code != AbsoluteAxisCode::ABS_Z.0 && code != AbsoluteAxisCode::ABS_RZ.0 {
            anyhow::bail!("only ABS_Z and ABS_RZ can be held");
        }
        return Ok(GamepadHoldInput::Axis(code));
    }
    gamepad_button_code(name).map(GamepadHoldInput::Button)
}

/// Default threshold for the legacy `hold_axes[].threshold` field.
fn default_trigger_threshold() -> f32 {
    0.25
}

fn default_decel_axis() -> String {
    "ABS_Z".to_string()
}

fn default_accel_axis() -> String {
    "ABS_RZ".to_string()
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadLayerConfig {
    /// Inputs that activate this hold layer: evdev buttons and/or `ABS_Z` /
    /// `ABS_RZ`, one or two entries. When several layers match, the one with
    /// the most inputs wins.
    pub hold: Vec<String>,
    /// Legacy per-axis holds. Readable for old configs; migration moves each
    /// axis into `hold`. The daemon never writes this field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hold_axes: Vec<GamepadAxisHold>,
    pub bindings: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadNaviConfig {
    pub pointer: GamepadPointerConfig,
    pub bindings: BTreeMap<String, String>,
    pub layers: BTreeMap<String, GamepadLayerConfig>,
}

impl Default for GamepadNaviConfig {
    fn default() -> Self {
        Self {
            pointer: GamepadPointerConfig::default(),
            bindings: default_navi_bindings(),
            layers: default_navi_layers(),
        }
    }
}

fn default_navi_bindings() -> BTreeMap<String, String> {
    [
        ("BTN_SOUTH", "pointer.left"),
        ("BTN_EAST", "pointer.right"),
        ("BTN_WEST", "pointer.middle"),
        ("BTN_NORTH", "xmb.open"),
        ("BTN_SELECT", "key.esc"),
        ("BTN_START", "key.leftmeta"),
        ("BTN_TL", "pointer.back"),
        ("BTN_TR", "pointer.forward"),
        ("BTN_DPAD_UP", "key.up"),
        ("BTN_DPAD_DOWN", "key.down"),
        ("BTN_DPAD_LEFT", "key.left"),
        ("BTN_DPAD_RIGHT", "key.right"),
    ]
    .into_iter()
    .map(|(button, action)| (button.to_string(), action.to_string()))
    .collect()
}

impl Default for GamepadConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: GamepadPreset::default(),
            devices: Vec::new(),
            buttons: default_xmb_bindings(),
            open_combo: Vec::new(),
            mode: GamepadModeConfig::default(),
            navi: GamepadNaviConfig::default(),
        }
    }
}

/// Default Popup table. Each button has one action: D-pad navigation, both
/// South and North confirm, East and Select close, and the bumpers step to the
/// previous and next output. Start and Guide stay unbound because the open
/// combo and the mode toggle use them.
fn default_xmb_bindings() -> BTreeMap<String, GamepadAction> {
    XBOX_XMB_PRESET
        .iter()
        .map(|(button, action)| ((*button).to_string(), *action))
        .collect()
}

/// Xbox and DS4 Popup tables. Linux exposes both families through the same
/// positional key codes, so the tables are intentionally identical.
pub(crate) const XBOX_XMB_PRESET: &[(&str, GamepadAction)] = &[
    ("BTN_DPAD_UP", GamepadAction::Up),
    ("BTN_DPAD_DOWN", GamepadAction::Down),
    ("BTN_DPAD_LEFT", GamepadAction::Left),
    ("BTN_DPAD_RIGHT", GamepadAction::Right),
    ("BTN_SOUTH", GamepadAction::Confirm),
    ("BTN_NORTH", GamepadAction::Confirm),
    ("BTN_EAST", GamepadAction::Close),
    ("BTN_SELECT", GamepadAction::Close),
    ("BTN_TL", GamepadAction::Back),
    ("BTN_TR", GamepadAction::Tab),
];

pub(crate) const DS4_XMB_PRESET: &[(&str, GamepadAction)] = XBOX_XMB_PRESET;

/// Flydigi table: the Xbox controls plus the native M1-M4 paddles.
pub(crate) const FLYDIGI_XMB_PRESET: &[(&str, GamepadAction)] = &[
    ("BTN_DPAD_UP", GamepadAction::Up),
    ("BTN_DPAD_DOWN", GamepadAction::Down),
    ("BTN_DPAD_LEFT", GamepadAction::Left),
    ("BTN_DPAD_RIGHT", GamepadAction::Right),
    ("BTN_SOUTH", GamepadAction::Confirm),
    ("BTN_NORTH", GamepadAction::Confirm),
    ("BTN_EAST", GamepadAction::Close),
    ("BTN_SELECT", GamepadAction::Close),
    ("BTN_TL", GamepadAction::Back),
    ("BTN_TR", GamepadAction::Tab),
    ("BTN_TRIGGER_HAPPY1", GamepadAction::Left),
    ("BTN_TRIGGER_HAPPY2", GamepadAction::Right),
    ("BTN_TRIGGER_HAPPY3", GamepadAction::Back),
    ("BTN_TRIGGER_HAPPY4", GamepadAction::Confirm),
];

pub(crate) fn preset_xmb_entries(
    preset: GamepadPreset,
) -> &'static [(&'static str, GamepadAction)] {
    match preset {
        GamepadPreset::Xbox | GamepadPreset::Auto => XBOX_XMB_PRESET,
        GamepadPreset::Ds4 => DS4_XMB_PRESET,
        GamepadPreset::Flydigi => FLYDIGI_XMB_PRESET,
        GamepadPreset::None => &[],
    }
}

fn default_navi_layers() -> BTreeMap<String, GamepadLayerConfig> {
    let layer = |hold: &[&str], bindings: &[(&str, &str)]| GamepadLayerConfig {
        hold: hold.iter().map(|input| (*input).to_string()).collect(),
        hold_axes: Vec::new(),
        bindings: bindings
            .iter()
            .map(|(button, action)| (button.to_string(), action.to_string()))
            .collect(),
    };
    BTreeMap::from([
        (
            "monitor".into(),
            layer(
                &["ABS_Z", "ABS_RZ"],
                &[
                    ("BTN_DPAD_LEFT", "niri.focus-monitor-prev"),
                    ("BTN_DPAD_RIGHT", "niri.focus-monitor-next"),
                    ("BTN_DPAD_UP", "niri.move-window-monitor-prev"),
                    ("BTN_DPAD_DOWN", "niri.move-window-monitor-next"),
                    ("BTN_SOUTH", "niri.focus-monitor-next"),
                ],
            ),
        ),
        (
            "window".into(),
            layer(
                &["BTN_TR"],
                &[
                    ("BTN_DPAD_LEFT", "niri.move-window-workspace-prev"),
                    ("BTN_DPAD_RIGHT", "niri.move-window-workspace-next"),
                    ("BTN_DPAD_UP", "niri.move-column-left"),
                    ("BTN_DPAD_DOWN", "niri.move-column-right"),
                ],
            ),
        ),
        (
            "workspace".into(),
            layer(
                &["BTN_TL"],
                &[
                    ("BTN_DPAD_LEFT", "niri.focus-workspace-prev"),
                    ("BTN_DPAD_RIGHT", "niri.focus-workspace-next"),
                    ("BTN_DPAD_UP", "niri.focus-window-prev"),
                    ("BTN_DPAD_DOWN", "niri.focus-window-next"),
                ],
            ),
        ),
    ])
}

impl GamepadConfig {
    fn validate_all(&self) -> Vec<String> {
        let mut errors = Vec::new();
        let navi_has_input = self.navi.pointer.enabled
            || !self.navi.bindings.is_empty()
            || !self.navi.layers.is_empty();
        if self.enabled
            && self.preset == GamepadPreset::None
            && self.buttons.is_empty()
            && self.open_combo.is_empty()
            && !navi_has_input
        {
            errors.push(
                "gamepad must define XMB buttons, an open combo, or navi input when gamepad.enabled is true and gamepad.preset is \"none\""
                    .to_string(),
            );
        }
        for (index, device) in self.devices.iter().enumerate() {
            let device = device.trim();
            if device.is_empty() {
                errors.push(format!("gamepad.devices[{index}] must not be empty"));
            } else if !Path::new(device).is_absolute() {
                errors.push(format!(
                    "gamepad.devices[{index}] must be an absolute path: {device}"
                ));
            }
        }
        let mut codes = HashSet::new();
        for (name, action) in &self.buttons {
            if *action == GamepadAction::Open {
                errors.push(format!(
                    "gamepad.buttons.{name}: \"open\" works only on the desktop; bind xmb.open in gamepad.navi.bindings"
                ));
            }
            match gamepad_button_code(name).with_context(|| format!("gamepad.buttons.{name}")) {
                Ok(code) => {
                    if !codes.insert(code) {
                        errors.push(format!(
                            "gamepad.buttons contains duplicate code {code:#06x} via {name:?}"
                        ));
                    }
                }
                Err(error) => errors.push(format!("{error:#}")),
            }
        }
        let open_combo = match self.open_combo_codes() {
            Ok(codes) => codes,
            Err(error) => {
                errors.push(format!("{error:#}"));
                HashSet::new()
            }
        };
        let mode_toggle = match self.mode_toggle_codes() {
            Ok(codes) => codes,
            Err(error) => {
                errors.push(format!("{error:#}"));
                HashSet::new()
            }
        };
        if !open_combo.is_empty() && open_combo == mode_toggle {
            errors.push("gamepad.mode.toggle must differ from gamepad.open_combo".to_string());
        }
        errors.extend(self.navi.validate_all());
        errors
    }

    /// Apply the bindings migration (M1-M5) and return notes for each change
    /// that affects behaviour.
    ///
    /// The function works on the deserialized struct, so the daemon (TOML) and
    /// the config studio (JSON model) share one implementation. It is
    /// idempotent: once a config has the current shape, a second call returns
    /// no notes and leaves the tables unchanged.
    pub fn migrate(&mut self) -> Vec<String> {
        let mut changed = false;
        changed |= self.migrate_preset_buttons();

        let mut hold_notes = Vec::new();
        changed |= self.migrate_hold_axes(&mut hold_notes);

        // M3 must see the Popup `open` entry and the original Desktop keys.
        let open_buttons: Vec<String> = self
            .buttons
            .iter()
            .filter(|(_, action)| **action == GamepadAction::Open)
            .map(|(button, _)| button.clone())
            .collect();
        let mut passthrough_notes = Vec::new();
        changed |= self.migrate_key_passthrough(&mut passthrough_notes);
        let mut open_notes = Vec::new();
        changed |= self.migrate_open_buttons(&mut open_notes, &open_buttons);

        let mut duplicate_notes = Vec::new();
        changed |= self.migrate_duplicate_holds(&mut duplicate_notes);

        // Notes about keys that used to reach the popup describe the run that
        // removed passthrough. An already migrated config has no changes, so
        // it reports nothing.
        let mut notes = hold_notes;
        if changed {
            notes.append(&mut passthrough_notes);
        }
        notes.append(&mut open_notes);
        notes.append(&mut duplicate_notes);
        notes
    }

    /// M4: write the configured preset's Popup table into `buttons`.
    ///
    /// Names that are already bound stay untouched. A numeric alias for the
    /// same evdev code also counts as bound, so migration never introduces a
    /// duplicate code beside a user's explicit entry.
    fn migrate_preset_buttons(&mut self) -> bool {
        let mut existing_codes = self
            .buttons
            .keys()
            .filter_map(|name| gamepad_button_code(name).ok())
            .collect::<HashSet<_>>();
        let mut changed = false;
        for (name, action) in preset_xmb_entries(self.preset) {
            let Ok(code) = gamepad_button_code(name) else {
                continue;
            };
            if self.buttons.contains_key(*name) || !existing_codes.insert(code) {
                continue;
            }
            self.buttons.insert((*name).to_string(), *action);
            changed = true;
        }
        changed
    }

    /// M1: move `hold_axes` into `hold` and make the shared trigger threshold
    /// the value those axes used.
    fn migrate_hold_axes(&mut self, notes: &mut Vec<String>) -> bool {
        let mut thresholds = Vec::new();
        for (name, layer) in &self.navi.layers {
            for axis in &layer.hold_axes {
                thresholds.push((name.clone(), axis.threshold));
            }
        }
        if thresholds.is_empty() {
            return false;
        }
        let target = thresholds
            .iter()
            .fold(f32::NEG_INFINITY, |max, (_, value)| max.max(*value));
        let first_value = thresholds[0].1;
        let all_equal = thresholds.iter().all(|(_, value)| *value == first_value);
        let old = self.navi.pointer.trigger_threshold;
        if all_equal {
            if old != target {
                self.navi.pointer.trigger_threshold = target;
                notes.push(format!(
                    "Trigger hold threshold set to {} (the {} layer's value; the old {} had no effect).",
                    format_percent(target),
                    thresholds[0].0,
                    format_percent(old)
                ));
            }
        } else {
            self.navi.pointer.trigger_threshold = target;
            let mut noted = HashSet::new();
            for (name, value) in &thresholds {
                if *value != target && noted.insert(name.clone()) {
                    notes.push(format!(
                        "gamepad.navi.layers.{name}.hold_axes threshold {} was dropped; the shared hold threshold is {}",
                        format_percent(*value),
                        format_percent(target)
                    ));
                }
            }
        }
        for layer in self.navi.layers.values_mut() {
            let axes = std::mem::take(&mut layer.hold_axes);
            for axis in axes {
                if !layer.hold.contains(&axis.axis) {
                    layer.hold.push(axis.axis);
                }
            }
        }
        // Any parsed axis means this run rewrote the layer shape.
        true
    }

    /// M3: copy the effect of Desktop `key.*` bindings into the Popup table.
    fn migrate_key_passthrough(&mut self, notes: &mut Vec<String>) -> bool {
        let bindings: Vec<(String, String)> = self
            .navi
            .bindings
            .iter()
            .map(|(button, action)| (button.clone(), action.clone()))
            .collect();
        let mut popup_codes = self
            .buttons
            .iter()
            .filter(|(_, action)| **action != GamepadAction::Open)
            .filter_map(|(name, _)| gamepad_button_code(name).ok())
            .collect::<HashSet<_>>();
        let mut changed = false;
        for (button, action) in bindings {
            let Ok(NaviAction::Key(code)) = parse_navi_action(&action) else {
                continue;
            };
            let Ok(button_code) = gamepad_button_code(&button) else {
                continue;
            };
            // A real Popup action already covers this code, possibly under a
            // numeric alias. `Open` does not: it never acts in the Popup
            // situation.
            if popup_codes.contains(&button_code) {
                continue;
            }
            match popup_action_for_key(code) {
                Some(popup) => {
                    self.buttons.insert(button, popup);
                    popup_codes.insert(button_code);
                    changed = true;
                }
                None => notes.push(format!(
                    "{}: {} no longer reaches the open popup",
                    button_label(&button),
                    key_label(code)
                )),
            }
        }
        changed
    }

    /// M2: move a Popup `open` action to Desktop `xmb.open`.
    fn migrate_open_buttons(&mut self, notes: &mut Vec<String>, open_buttons: &[String]) -> bool {
        let mut changed = false;
        for button in open_buttons {
            match self.navi.bindings.get(button).cloned() {
                Some(desktop) if !desktop.trim().is_empty() => {
                    if desktop != "xmb.open" {
                        self.navi
                            .bindings
                            .insert(button.clone(), "xmb.open".to_string());
                        notes.push(format!(
                            "{}: desktop {desktop} was replaced by xmb.open; open is not a popup action",
                            button_label(button)
                        ));
                        changed = true;
                    }
                }
                _ => {
                    self.navi
                        .bindings
                        .insert(button.clone(), "xmb.open".to_string());
                    changed = true;
                }
            }
            if self.buttons.get(button) == Some(&GamepadAction::Open) {
                self.buttons.remove(button);
                changed = true;
            }
        }
        changed
    }

    /// M5: merge layers with the same hold set into the first by name.
    fn migrate_duplicate_holds(&mut self, notes: &mut Vec<String>) -> bool {
        let mut groups: BTreeMap<Vec<GamepadHoldInput>, Vec<String>> = BTreeMap::new();
        for (name, layer) in &self.navi.layers {
            let mut hold = Vec::new();
            let mut valid = true;
            for input in &layer.hold {
                match gamepad_hold_input(input) {
                    Ok(value) => hold.push(value),
                    Err(_) => {
                        valid = false;
                        break;
                    }
                }
            }
            if !valid || hold.is_empty() {
                continue;
            }
            hold.sort_unstable();
            hold.dedup();
            groups.entry(hold).or_default().push(name.clone());
        }

        let mut changed = false;
        for group in groups.into_values().filter(|group| group.len() > 1) {
            let keep = &group[0];
            for duplicate in &group[1..] {
                let Some(layer) = self.navi.layers.get(duplicate) else {
                    continue;
                };
                let bindings: Vec<(String, String)> = layer
                    .bindings
                    .iter()
                    .map(|(button, action)| (button.clone(), action.clone()))
                    .collect();
                for (button, action) in bindings {
                    let keep_has_button = self
                        .navi
                        .layers
                        .get(keep)
                        .is_some_and(|layer| layer.bindings.contains_key(&button));
                    if keep_has_button {
                        notes.push(format!(
                            "gamepad.navi.layers.{duplicate}.bindings.{button} dropped: {keep} holds the same inputs and already binds it"
                        ));
                    } else if let Some(layer) = self.navi.layers.get_mut(keep) {
                        layer.bindings.insert(button, action);
                    }
                }
                self.navi.layers.remove(duplicate);
                changed = true;
            }
        }
        changed
    }

    /// Parse and validate the simultaneous open-combo codes.
    pub fn open_combo_codes(&self) -> Result<HashSet<u16>> {
        combo_codes(&self.open_combo, "gamepad.open_combo")
    }

    /// Parse and validate the game/navi toggle combo.
    pub fn mode_toggle_codes(&self) -> Result<HashSet<u16>> {
        combo_codes(&self.mode.toggle, "gamepad.mode.toggle")
    }
}

fn combo_codes(names: &[String], label: &str) -> Result<HashSet<u16>> {
    let mut codes = HashSet::new();
    for (index, name) in names.iter().enumerate() {
        let code = gamepad_button_code(name).with_context(|| format!("{label}[{index}]"))?;
        if !codes.insert(code) {
            anyhow::bail!("{label} contains duplicate code {code:#06x} via {name:?}");
        }
    }
    if codes.len() == 1 {
        anyhow::bail!("{label} must contain at least two unique button codes");
    }
    Ok(codes)
}

impl GamepadNaviConfig {
    fn validate_all(&self) -> Vec<String> {
        let mut errors = Vec::new();
        let pointer = &self.pointer;
        for (name, value) in [
            ("deadzone", pointer.deadzone),
            ("scroll_deadzone", pointer.scroll_deadzone),
        ] {
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                errors.push(format!(
                    "gamepad.navi.pointer.{name} must be between 0.0 and 1.0"
                ));
            }
        }
        if !pointer.trigger_threshold.is_finite()
            || !(0.0..=TRIGGER_THRESHOLD_MAX).contains(&pointer.trigger_threshold)
        {
            errors.push(format!(
                "gamepad.navi.pointer.trigger_threshold must be between 0.0 and {TRIGGER_THRESHOLD_MAX}"
            ));
        }
        for (name, value) in [
            ("curve", pointer.curve),
            ("scroll_curve", pointer.scroll_curve),
        ] {
            if !value.is_finite() || !(POINTER_CURVE_MIN..=POINTER_CURVE_MAX).contains(&value) {
                errors.push(format!(
                    "gamepad.navi.pointer.{name} must be between {POINTER_CURVE_MIN} and {POINTER_CURVE_MAX}"
                ));
            }
        }
        for (name, value, max) in [
            ("speed", pointer.speed, POINTER_SPEED_MAX),
            ("max_step", pointer.max_step, POINTER_MAX_STEP_MAX),
            ("scroll_speed", pointer.scroll_speed, SCROLL_SPEED_MAX),
        ] {
            if !value.is_finite() || !(0.0..=max).contains(&value) {
                errors.push(format!(
                    "gamepad.navi.pointer.{name} must be between 0.0 and {max}"
                ));
            }
        }
        errors.extend(validate_trigger_shape(
            pointer.trigger_deadzone,
            pointer.trigger_full_pull,
            pointer.trigger_curve,
            &pointer.trigger_points,
            "gamepad.navi.pointer.trigger",
        ));
        errors.extend(validate_trigger_shape(
            pointer.scroll_trigger_deadzone,
            pointer.scroll_trigger_full_pull,
            pointer.scroll_trigger_curve,
            &pointer.scroll_trigger_points,
            "gamepad.navi.pointer.scroll_trigger",
        ));
        for (name, accel) in [
            ("accel", &pointer.accel),
            ("scroll_accel", &pointer.scroll_accel),
        ] {
            let label = format!("gamepad.navi.pointer.{name}");
            if !accel.decel_floor.is_finite()
                || !(ACCEL_DECEL_MIN..=ACCEL_DECEL_MAX).contains(&accel.decel_floor)
            {
                errors.push(format!(
                    "{label}.decel_floor must be between {ACCEL_DECEL_MIN} and {ACCEL_DECEL_MAX}"
                ));
            }
            if !accel.boost_cap.is_finite()
                || !(ACCEL_BOOST_MIN..=ACCEL_BOOST_MAX).contains(&accel.boost_cap)
            {
                errors.push(format!(
                    "{label}.boost_cap must be between {ACCEL_BOOST_MIN} and {ACCEL_BOOST_MAX}"
                ));
            }
            if !accel.smoothing_ms.is_finite()
                || !(0.0..=ACCEL_SMOOTHING_MAX).contains(&accel.smoothing_ms)
            {
                errors.push(format!(
                    "{label}.smoothing_ms must be between 0 and {ACCEL_SMOOTHING_MAX}"
                ));
            }
        }
        let mut speed_inputs = Vec::new();
        for (name, value) in [
            ("decel_axis", &pointer.decel_axis),
            ("accel_axis", &pointer.accel_axis),
        ] {
            let field = format!("gamepad.navi.pointer.{name}");
            match pedal_input(value) {
                Ok(input) => speed_inputs.push(input),
                Err(error) => errors.push(format!("{field}: {error:#}")),
            }
        }
        if speed_inputs.len() == 2 && speed_inputs[0] == speed_inputs[1] {
            errors.push(
                "gamepad.navi.pointer.decel_axis and accel_axis must name different inputs"
                    .to_string(),
            );
        }

        collect(
            &mut errors,
            validate_navi_bindings(&self.bindings, "gamepad.navi.bindings"),
        );
        let mut holds: Vec<(String, HashSet<GamepadHoldInput>)> = Vec::new();
        for (name, layer) in &self.layers {
            let label = format!("gamepad.navi.layers.{name}");
            if layer.hold.is_empty() {
                errors.push(format!(
                    "{label}.hold must name at least one button or trigger"
                ));
            }
            if layer.hold.len() > 2 {
                errors.push(format!("{label}.hold supports at most two inputs"));
            }
            let mut hold_inputs = HashSet::new();
            for input in &layer.hold {
                match gamepad_hold_input(input).with_context(|| format!("{label}.hold.{input}")) {
                    Ok(code) => {
                        if !hold_inputs.insert(code) {
                            errors.push(format!("{label}.hold contains duplicate input {input:?}"));
                        }
                    }
                    Err(error) => errors.push(format!("{error:#}")),
                }
            }
            if !hold_inputs.is_empty() {
                holds.push((name.clone(), hold_inputs));
            }
            collect(
                &mut errors,
                validate_navi_bindings(&layer.bindings, &format!("{label}.bindings")),
            );
        }
        for (index, (name, hold)) in holds.iter().enumerate() {
            for (other_name, other_hold) in &holds[index + 1..] {
                if hold == other_hold {
                    errors.push(format!(
                        "gamepad.navi.layers.{name} and gamepad.navi.layers.{other_name} hold the same inputs"
                    ));
                }
            }
        }
        errors
    }
}

fn validate_trigger_shape(
    deadzone: f32,
    full_pull: f32,
    curve: f32,
    points: &[GamepadTriggerPoint],
    label: &str,
) -> Vec<String> {
    let mut errors = Vec::new();
    let deadzone_key = format!("{label}_deadzone");
    let full_pull_key = format!("{label}_full_pull");
    let curve_key = format!("{label}_curve");
    let points_key = format!("{label}_points");
    if !(0.0..=0.9).contains(&deadzone) {
        errors.push(format!("{deadzone_key} must be between 0.0 and 0.9"));
    }
    if !full_pull.is_finite() || !(0.5..=1.0).contains(&full_pull) {
        errors.push(format!(
            "{full_pull_key} must be finite and between 0.5 and 1.0"
        ));
    }
    if full_pull <= deadzone + 0.10 {
        errors.push(format!(
            "{full_pull_key} must be greater than {deadzone_key} + 0.10"
        ));
    }
    if !curve.is_finite() || !(POINTER_CURVE_MIN..=POINTER_CURVE_MAX).contains(&curve) {
        errors.push(format!(
            "{curve_key} must be between {POINTER_CURVE_MIN} and {POINTER_CURVE_MAX}"
        ));
    }
    if points.len() > 5 {
        errors.push(format!("{points_key} supports at most 5 interior points"));
    }
    let mut previous_pull = deadzone;
    let mut previous_output = 0.0_f32;
    for (index, point) in points.iter().enumerate() {
        let point_key = format!("{points_key}[{index}]");
        if !point.pull.is_finite() || !point.output.is_finite() {
            errors.push(format!("{point_key} must be finite"));
        }
        if point.pull <= deadzone || point.pull >= full_pull {
            errors.push(format!(
                "{point_key}.pull must be greater than {deadzone_key} and less than {full_pull_key}"
            ));
        }
        if point.pull - previous_pull < 0.10 {
            errors.push(format!(
                "{point_key}.pull must be at least 0.10 after the previous point"
            ));
        }
        if !(0.0..=1.0).contains(&point.output) || point.output < previous_output {
            errors.push(format!(
                "{point_key}.output must be non-decreasing and between 0.0 and 1.0"
            ));
        }
        previous_pull = point.pull;
        previous_output = point.output;
    }
    errors
}

fn validate_navi_bindings(bindings: &BTreeMap<String, String>, label: &str) -> Result<()> {
    let mut codes = HashSet::new();
    for (button, action) in bindings {
        let code = gamepad_button_code(button).with_context(|| format!("{label}.{button}"))?;
        if !codes.insert(code) {
            anyhow::bail!("{label} contains duplicate code {code:#06x} via {button:?}");
        }
        parse_navi_action(action).with_context(|| format!("{label}.{button}"))?;
    }
    Ok(())
}

/// Parse an evdev button name or a 16-bit numeric code.
pub fn gamepad_button_code(name: &str) -> Result<u16> {
    let name = name.trim();
    if name.is_empty() {
        anyhow::bail!("gamepad button name must not be empty");
    }
    if let Ok(code) = KeyCode::from_str(name) {
        return Ok(code.code());
    }
    let number = if let Some(hex) = name.strip_prefix("0x").or_else(|| name.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16).ok()
    } else {
        name.parse::<u16>().ok()
    };
    number.with_context(|| {
        format!("unknown gamepad button {name:?}; use an evdev name or a 16-bit code")
    })
}

fn format_percent(value: f32) -> String {
    format!("{}%", (value * 100.0).round() as i32)
}

/// Popup action that matches the old key passthrough for a Desktop key.
fn popup_action_for_key(code: u16) -> Option<GamepadAction> {
    match code {
        code if code == KeyCode::KEY_ESC.0 => Some(GamepadAction::Close),
        code if code == KeyCode::KEY_ENTER.0 => Some(GamepadAction::Confirm),
        code if code == KeyCode::KEY_UP.0 => Some(GamepadAction::Up),
        code if code == KeyCode::KEY_DOWN.0 => Some(GamepadAction::Down),
        code if code == KeyCode::KEY_LEFT.0 => Some(GamepadAction::Left),
        code if code == KeyCode::KEY_RIGHT.0 => Some(GamepadAction::Right),
        code if code == KeyCode::KEY_TAB.0 => Some(GamepadAction::Tab),
        _ => None,
    }
}

/// Printed controller label used in migration notes.
fn button_label(button: &str) -> String {
    match button {
        "BTN_SOUTH" => "A".to_string(),
        "BTN_EAST" => "B".to_string(),
        "BTN_WEST" => "X".to_string(),
        "BTN_NORTH" => "Y".to_string(),
        "BTN_TL" => "LB".to_string(),
        "BTN_TR" => "RB".to_string(),
        "BTN_SELECT" => "Select".to_string(),
        "BTN_START" => "Start".to_string(),
        "BTN_MODE" => "Guide".to_string(),
        other => other.to_string(),
    }
}

/// Key name used in migration notes.
fn key_label(code: u16) -> String {
    match code {
        code if code == KeyCode::KEY_ESC.0 => "Esc".to_string(),
        code if code == KeyCode::KEY_ENTER.0 => "Enter".to_string(),
        code if code == KeyCode::KEY_LEFTMETA.0 => "Super".to_string(),
        code if code == KeyCode::KEY_LEFTCTRL.0 => "Ctrl".to_string(),
        code if code == KeyCode::KEY_LEFTALT.0 => "Alt".to_string(),
        code if code == KeyCode::KEY_LEFTSHIFT.0 => "Shift".to_string(),
        code if code == KeyCode::KEY_TAB.0 => "Tab".to_string(),
        code if code == KeyCode::KEY_SPACE.0 => "Space".to_string(),
        other => format!("key {other:#06x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_kinds_accept_and_reject_their_boundaries() {
        let cases = [
            (ConfigLengthKind::Dimension, ConfigLength::pixels(1.0), true),
            (
                ConfigLengthKind::Dimension,
                ConfigLength::pixels(0.9),
                false,
            ),
            (
                ConfigLengthKind::Dimension,
                ConfigLength::pixels(MAX_LOGICAL_DIMENSION),
                true,
            ),
            (
                ConfigLengthKind::Dimension,
                ConfigLength::pixels(MAX_LOGICAL_DIMENSION + 0.5),
                false,
            ),
            (
                ConfigLengthKind::Dimension,
                ConfigLength::Percent(0.1),
                true,
            ),
            (
                ConfigLengthKind::Dimension,
                ConfigLength::Percent(0.09),
                false,
            ),
            (
                ConfigLengthKind::Dimension,
                ConfigLength::Percent(100.0),
                true,
            ),
            (
                ConfigLengthKind::Dimension,
                ConfigLength::Percent(100.1),
                false,
            ),
            (
                ConfigLengthKind::Dimension,
                ConfigLength::Percent(f32::NAN),
                false,
            ),
            (
                ConfigLengthKind::Offset,
                ConfigLength::pixels(-MAX_OFFSET),
                true,
            ),
            (
                ConfigLengthKind::Offset,
                ConfigLength::pixels(-MAX_OFFSET - 0.5),
                false,
            ),
            (
                ConfigLengthKind::Offset,
                ConfigLength::pixels(MAX_OFFSET),
                true,
            ),
            (
                ConfigLengthKind::Offset,
                ConfigLength::pixels(MAX_OFFSET + 0.5),
                false,
            ),
            (
                ConfigLengthKind::Offset,
                ConfigLength::Percent(-100.0),
                true,
            ),
            (
                ConfigLengthKind::Offset,
                ConfigLength::Percent(-100.1),
                false,
            ),
            (ConfigLengthKind::Offset, ConfigLength::Percent(100.0), true),
            (
                ConfigLengthKind::Offset,
                ConfigLength::Percent(100.1),
                false,
            ),
            (ConfigLengthKind::Margin, ConfigLength::pixels(0.0), true),
            (ConfigLengthKind::Margin, ConfigLength::pixels(-0.5), false),
            (
                ConfigLengthKind::Margin,
                ConfigLength::pixels(MAX_OFFSET),
                true,
            ),
            (
                ConfigLengthKind::Margin,
                ConfigLength::pixels(MAX_OFFSET + 0.5),
                false,
            ),
            (ConfigLengthKind::Margin, ConfigLength::Percent(0.0), true),
            (ConfigLengthKind::Margin, ConfigLength::Percent(-0.1), false),
            (ConfigLengthKind::Margin, ConfigLength::Percent(100.0), true),
            (
                ConfigLengthKind::Margin,
                ConfigLength::Percent(100.1),
                false,
            ),
        ];
        for (kind, value, accepted) in cases {
            assert_eq!(
                validate_length("field", value, kind.bounds()).is_ok(),
                accepted,
                "{kind:?} should {} {value:?}",
                if accepted { "accept" } else { "reject" }
            );
        }
    }

    #[test]
    fn bar_margin_accepts_only_its_daemon_range() {
        for (margin, accepted) in [(-1, false), (0, true), (8192, true), (8193, false)] {
            let config = Config {
                bars: vec![BarConfig {
                    output: "eDP-1".to_string(),
                    margin,
                    ..BarConfig::default()
                }],
                ..Config::default()
            };
            assert_eq!(config.validate().is_ok(), accepted, "margin {margin}");
        }
    }

    #[test]
    fn range_validation_pins_integer_and_float_boundaries() {
        for (value, accepted) in [(0_u32, true), (10, true), (11, false)] {
            assert_eq!(
                validate_range("field", value, 0, 10).is_ok(),
                accepted,
                "u32 {value}"
            );
        }
        for (value, accepted) in [(0_u64, true), (10, true), (11, false)] {
            assert_eq!(
                validate_range("field", value, 0, 10).is_ok(),
                accepted,
                "u64 {value}"
            );
        }
        for (value, accepted) in [(-1_i32, false), (0, true), (10, true), (11, false)] {
            assert_eq!(
                validate_range("field", value, 0, 10).is_ok(),
                accepted,
                "i32 {value}"
            );
        }
        for value in [0.0_f32, 10.0] {
            assert!(validate_range("field", value, 0.0, 10.0).is_ok());
        }
        for value in [-0.1_f32, 10.1, f32::NAN, f32::INFINITY] {
            assert!(validate_range("field", value, 0.0, 10.0).is_err());
        }
        for value in [0.0_f64, 10.0] {
            assert!(validate_range("field", value, 0.0, 10.0).is_ok());
        }
        for value in [-0.1_f64, 10.1, f64::NAN, f64::INFINITY] {
            assert!(validate_range("field", value, 0.0, 10.0).is_err());
        }

        assert_eq!(
            validate_range("field", 11_u32, 0, 10)
                .unwrap_err()
                .to_string(),
            "field must be between 0 and 10; got 11"
        );
        assert_eq!(
            validate_range("field", f32::NAN, 0.0, 10.0)
                .unwrap_err()
                .to_string(),
            "field must be finite and between 0 and 10; got NaN"
        );
    }

    /// Format a TOML number without float width or precision noise, so a
    /// default such as `0.94` matches the example's `0.94`.
    fn number_text(value: f64) -> String {
        let rounded = (value * 1_000_000.0).round() / 1_000_000.0;
        if rounded == 0.0 {
            "0".to_string()
        } else {
            format!("{rounded}")
        }
    }

    fn flatten_toml(value: &toml::Value, prefix: &str, out: &mut BTreeMap<String, String>) {
        match value {
            toml::Value::Table(table) => {
                for (key, value) in table {
                    let path = if prefix.is_empty() {
                        key.clone()
                    } else {
                        format!("{prefix}.{key}")
                    };
                    flatten_toml(value, &path, out);
                }
            }
            toml::Value::Array(items) if items.is_empty() => {
                out.insert(prefix.to_string(), "[]".to_string());
            }
            toml::Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    flatten_toml(item, &format!("{prefix}.{index}"), out);
                }
            }
            toml::Value::String(text) if text.starts_with('#') => {
                // Colours are case-insensitive; the parser normalises them.
                out.insert(prefix.to_string(), text.to_ascii_uppercase());
            }
            toml::Value::String(text) => {
                out.insert(prefix.to_string(), text.clone());
            }
            toml::Value::Integer(value) => {
                out.insert(prefix.to_string(), number_text(*value as f64));
            }
            toml::Value::Float(value) => {
                out.insert(prefix.to_string(), number_text(*value));
            }
            other => {
                out.insert(prefix.to_string(), other.to_string());
            }
        }
    }

    /// Fields the shipped example deliberately sets away from
    /// [`Config::default`], as `(path, example value, default value)`.
    const EXAMPLE_DIFFERENCES: &[(&str, &str, &str)] = &[
        ("gamepad.open_combo.0", "BTN_SELECT", "<unset>"),
        ("gamepad.open_combo.1", "BTN_START", "<unset>"),
        ("gamepad.preset", "auto", "none"),
        ("popup.placements.0.margin", "48", "<unset>"),
        ("popup.placements.0.output", "HDMI-A-1", "<unset>"),
        ("popup.placements.0.x", "right", "<unset>"),
        ("popup.placements.0.y", "center", "<unset>"),
        ("popup.placements.1.margin", "48", "<unset>"),
        ("popup.placements.1.output", "HDMI-A-2", "<unset>"),
        ("popup.placements.1.x", "left", "<unset>"),
        ("popup.placements.1.y", "center", "<unset>"),
    ];

    #[test]
    fn shipped_example_config_matches_defaults_except_documented_fields() {
        let source = include_str!("../../../config/niri-xmb.toml.example");
        let example: toml::Value = toml::from_str(source).unwrap();
        let defaults = toml::Value::try_from(Config::default()).unwrap();
        let mut example_fields = BTreeMap::new();
        flatten_toml(&example, "", &mut example_fields);
        let mut default_fields = BTreeMap::new();
        flatten_toml(&defaults, "", &mut default_fields);

        let differences = example_fields
            .iter()
            .filter_map(|(path, value)| {
                let default = default_fields
                    .get(path)
                    .map(String::as_str)
                    .unwrap_or("<unset>");
                (default != value).then_some((path.as_str(), value.as_str(), default))
            })
            .collect::<Vec<_>>();
        assert_eq!(
            differences, EXAMPLE_DIFFERENCES,
            "shipped example drifted from Config::default; update the example or its documented differences"
        );
    }

    fn load_source(config_source: &str, theme_source: Option<&str>) -> Result<Config> {
        load_source_with_notes(config_source, theme_source).map(|(config, _)| config)
    }

    fn load_source_with_notes(
        config_source: &str,
        theme_source: Option<&str>,
    ) -> Result<(Config, Vec<String>)> {
        static TEMP_DIR_COUNTER: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(0);
        let sequence = TEMP_DIR_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "niri-xmb-config-test-{}-{sequence}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.toml");
        std::fs::write(&config_path, config_source).unwrap();
        if let Some(theme_source) = theme_source {
            std::fs::write(dir.join("theme.toml"), theme_source).unwrap();
        }
        let result = Config::load_with_notes(&config_path);
        std::fs::remove_dir_all(&dir).ok();
        result
    }

    #[test]
    fn default_config_round_trips() {
        let encoded = toml::to_string_pretty(&Config::default()).unwrap();
        toml::from_str::<Config>(&encoded).unwrap();
    }

    #[test]
    fn background_mode_defaults_to_radial() {
        let config = Config::default();
        assert_eq!(config.style.background_mode, BackgroundMode::Radial);
        assert_eq!(config.style.background_angle, 180.0);
        let parsed = toml::from_str::<Config>("[style]\n").unwrap();
        assert_eq!(parsed.style.background_mode, BackgroundMode::Radial);
        assert_eq!(parsed.style.background_angle, 180.0);
    }

    #[test]
    fn background_angle_is_validated_at_the_config_boundary() {
        for angle in [-0.1, 360.1, f32::NAN, f32::INFINITY] {
            let mut config = Config::default();
            config.style.background_angle = angle;
            assert!(
                config.validate().is_err(),
                "angle {angle:?} must be rejected"
            );
        }
        for angle in [0.0, 180.0, 360.0] {
            let mut config = Config::default();
            config.style.background_angle = angle;
            config.validate().unwrap();
        }
    }

    #[test]
    fn background_mode_theme_keys_merge_with_the_base_style() {
        let config = load_source(
            "theme = \"theme.toml\"\n[style]\nbackground_mode = \"flat\"\nbackground_angle = 90\n",
            Some("[style]\nbackground_mode = \"radial\"\nbackground_angle = 270\n"),
        )
        .unwrap();
        assert_eq!(config.style.background_mode, BackgroundMode::Radial);
        assert_eq!(config.style.background_angle, 270.0);
    }

    #[test]
    fn shipped_example_config_parses() {
        let source = include_str!("../../../config/niri-xmb.toml.example");
        let config = toml::from_str::<Config>(source).unwrap();
        config.validate().unwrap();
        // The example must not name this developer's connectors: a copied
        // config has to auto-detect bars on whatever monitors the user has.
        assert!(config.bars_enabled);
        assert!(
            config.bars.is_empty(),
            "shipped example must not pin [[bars]] to specific connectors"
        );
    }

    #[test]
    fn shipped_example_config_migrates_to_itself() {
        let source = include_str!("../../../config/niri-xmb.toml.example");
        let mut config = toml::from_str::<Config>(source).unwrap();
        let before = toml::to_string_pretty(&config).unwrap();
        let notes = config.migrate();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(before, toml::to_string_pretty(&config).unwrap());
    }

    #[test]
    fn migration_uses_the_largest_hold_axis_threshold_and_notes_dropped_ones() {
        let (config, notes) = load_source_with_notes(
            r#"
            [gamepad]
            enabled = true
            preset = "none"
            [gamepad.navi.bindings]
            [gamepad.navi.layers.left]
            hold_axes = [{ axis = "ABS_Z", threshold = 0.2 }]
            [gamepad.navi.layers.right]
            hold_axes = [{ axis = "ABS_RZ", threshold = 0.6 }]
            "#,
            None,
        )
        .unwrap();
        assert_eq!(config.gamepad.navi.pointer.trigger_threshold, 0.6);
        assert_eq!(config.gamepad.navi.layers["left"].hold, ["ABS_Z"]);
        assert_eq!(config.gamepad.navi.layers["right"].hold, ["ABS_RZ"]);
        assert_eq!(
            notes,
            [
                "gamepad.navi.layers.left.hold_axes threshold 20% was dropped; the shared hold threshold is 60%"
            ]
        );
    }

    #[test]
    fn migration_merges_layers_with_equal_holds() {
        let (config, notes) = load_source_with_notes(
            r#"
            [gamepad]
            enabled = true
            preset = "none"
            [gamepad.navi.bindings]
            [gamepad.navi.layers.alpha]
            hold = ["BTN_TL"]
            [gamepad.navi.layers.alpha.bindings]
            BTN_DPAD_LEFT = "niri.focus-window-prev"
            [gamepad.navi.layers.beta]
            hold = ["BTN_TL"]
            [gamepad.navi.layers.beta.bindings]
            BTN_DPAD_LEFT = "niri.focus-workspace-prev"
            BTN_DPAD_UP = "niri.focus-window-next"
            "#,
            None,
        )
        .unwrap();
        assert!(!config.gamepad.navi.layers.contains_key("beta"));
        let alpha = &config.gamepad.navi.layers["alpha"];
        assert_eq!(
            alpha.bindings.get("BTN_DPAD_LEFT"),
            Some(&"niri.focus-window-prev".to_string())
        );
        assert_eq!(
            alpha.bindings.get("BTN_DPAD_UP"),
            Some(&"niri.focus-window-next".to_string())
        );
        assert_eq!(
            notes,
            [
                "gamepad.navi.layers.beta.bindings.BTN_DPAD_LEFT dropped: alpha holds the same inputs and already binds it"
            ]
        );
    }

    #[test]
    fn owner_gamepad_fixture_migrates_to_popup_only_actions() {
        let source = include_str!("../tests/fixtures/owner-gamepad.toml");
        let (mut config, notes) = load_source_with_notes(source, None).unwrap();
        assert_eq!(
            notes,
            [
                "Trigger hold threshold set to 50% (the monitor layer's value; the old 10% had no effect).",
                "Start: Super no longer reaches the open popup",
                "Y: desktop key.enter was replaced by xmb.open; open is not a popup action",
            ]
        );

        assert_eq!(config.gamepad.buttons, default_xmb_bindings());
        assert_eq!(
            config.gamepad.buttons.get("BTN_NORTH"),
            Some(&GamepadAction::Confirm)
        );
        assert_eq!(
            config.gamepad.buttons.get("BTN_SELECT"),
            Some(&GamepadAction::Close)
        );
        assert_eq!(config.gamepad.navi.bindings, default_navi_bindings());
        assert_eq!(
            config.gamepad.navi.bindings.get("BTN_NORTH"),
            Some(&"xmb.open".to_string())
        );

        let monitor = &config.gamepad.navi.layers["monitor"];
        assert_eq!(monitor.hold, ["ABS_Z", "ABS_RZ"]);
        assert!(monitor.hold_axes.is_empty());
        assert_eq!(config.gamepad.navi.pointer.trigger_threshold, 0.5);

        let before = toml::to_string_pretty(&config).unwrap();
        assert!(config.migrate().is_empty());
        assert_eq!(before, toml::to_string_pretty(&config).unwrap());
    }

    #[test]
    fn popup_lengths_accept_pixels_and_percentages() {
        let config = toml::from_str::<Config>(
            r#"
            [popup]
            width = "80%"
            height = 720
            fixed_x = "12.5%"
            fixed_y = -24
            canvas_width = "18%"
            canvas_height = 190.5

            [[popup.placements]]
            output = "HDMI-A-1"
            margin = "3%"
            "#,
        )
        .unwrap();

        assert_eq!(config.popup.width.resolve(1000.0), 800.0);
        assert_eq!(config.popup.height.resolve(1000.0), 720.0);
        assert_eq!(config.popup.fixed_x.resolve(800.0), 100.0);
        assert_eq!(config.popup.fixed_y.resolve(800.0), -24.0);
        assert_eq!(config.popup.canvas_width.resolve(1000.0), 180.0);
        assert_eq!(config.popup.canvas_height.resolve(1000.0), 190.5);
        assert_eq!(config.popup.placements[0].margin.resolve(1000.0), 30.0);
    }

    #[test]
    fn urgent_window_ring_is_configurable() {
        let config = toml::from_str::<Config>(
            r##"
            [style]
            urgent = "#ff112233"
            show_urgent_ring = false
            urgent_ring_width = 3.5
            urgent_ring_padding = 6.0
            "##,
        )
        .unwrap();

        assert_eq!(config.style.urgent.to_string(), "#FF112233");
        assert_eq!(config.style.urgent_ring_width, 3.5);
        assert_eq!(config.style.urgent_ring_padding, 6.0);
    }

    #[test]
    fn legacy_urgent_ring_switch_maps_to_none() {
        // The deprecated switch suppressed the ring preset; that combination
        // keeps its meaning instead of starting to draw a ring.
        let mut config = toml::from_str::<Config>(
            r#"
            [style]
            urgent_indicator = "ring"
            show_urgent_ring = false
            "#,
        )
        .unwrap();
        config.reconcile_legacy_switches();
        assert_eq!(config.style.urgent_indicator, UrgentIndicator::None);

        // An explicit false with any other preset changes nothing, and the
        // switch is consumed either way.
        let mut config = toml::from_str::<Config>(
            r#"
            [style]
            urgent_indicator = "glow"
            show_urgent_ring = false
            "#,
        )
        .unwrap();
        config.reconcile_legacy_switches();
        assert_eq!(config.style.urgent_indicator, UrgentIndicator::Glow);
        assert_eq!(config.style.show_urgent_ring, None);

        // Omitting the switch leaves the ring preset active.
        let mut config =
            toml::from_str::<Config>("[style]\nurgent_indicator = \"ring\"\n").unwrap();
        config.reconcile_legacy_switches();
        assert_eq!(config.style.urgent_indicator, UrgentIndicator::Ring);
    }

    #[test]
    fn urgent_indicator_presets_parse() {
        for (name, expected) in [
            ("none", UrgentIndicator::None),
            ("ring", UrgentIndicator::Ring),
            ("glow", UrgentIndicator::Glow),
            ("badge", UrgentIndicator::Badge),
        ] {
            let config =
                toml::from_str::<Config>(&format!("[style]\nurgent_indicator = \"{name}\"\n"))
                    .unwrap();
            assert_eq!(config.style.urgent_indicator, expected);
        }
    }

    #[test]
    fn invalid_popup_percentage_is_rejected() {
        let error = toml::from_str::<Config>(
            r#"
            [popup]
            width = "mostly"
            "#,
        )
        .expect_err("non-percentage length string should fail");

        assert!(error.to_string().contains("percentage"));
    }

    #[test]
    fn semantic_validation_rejects_unsafe_dimensions_and_invalid_colors() {
        let config = toml::from_str::<Config>(
            r##"
            [[bars]]
            output = "eDP-1"
            width = 9000
            "##,
        )
        .unwrap();

        let error = config.validate().unwrap_err().to_string();
        assert!(error.contains("bars[0].width"), "unexpected error: {error}");

        let config = toml::from_str::<Config>(
            r#"
            [[bars]]
            output = "eDP-1"
            edge = "top"
            height = 513
            "#,
        )
        .unwrap();
        let error = config.validate().unwrap_err().to_string();
        assert!(
            error.contains("bars[0].height"),
            "unexpected error: {error}"
        );

        let config = toml::from_str::<Config>(
            r#"
            [[bars]]
            output = "eDP-1"
            edge = "left"
            width = 513
            "#,
        )
        .unwrap();
        let error = config.validate().unwrap_err().to_string();
        assert!(error.contains("bars[0].width"), "unexpected error: {error}");
    }

    #[test]
    fn validate_all_collects_every_error_and_validate_reports_the_first() {
        let config = Config {
            bars: vec![
                BarConfig {
                    output: String::new(),
                    width: 9000,
                    ..BarConfig::default()
                },
                BarConfig {
                    output: "eDP-1".to_string(),
                    ..BarConfig::default()
                },
                BarConfig {
                    output: "eDP-1".to_string(),
                    ..BarConfig::default()
                },
            ],
            animation: AnimationConfig {
                open_scale: 0.0,
                ..AnimationConfig::default()
            },
            ..Config::default()
        };

        let errors = config.validate_all();
        assert!(
            errors
                .iter()
                .any(|error| error.contains("bars[0].output must be a nonempty output name")),
            "{errors:?}"
        );
        assert!(
            errors.iter().any(|error| error.contains("bars[0].width")),
            "{errors:?}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("bars[2].output duplicates")),
            "{errors:?}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("animation.open_scale")),
            "{errors:?}"
        );
        assert_eq!(config.validate().unwrap_err().to_string(), errors[0]);
    }

    #[test]
    fn semantic_validation_rejects_duplicate_outputs_and_placements() {
        let config = toml::from_str::<Config>(
            r#"
            [[bars]]
            output = "eDP-1"

            [[bars]]
            output = "eDP-1"
            "#,
        )
        .unwrap();
        let error = config.validate().unwrap_err().to_string();
        assert!(
            error.contains("duplicates output"),
            "unexpected error: {error}"
        );

        let config = toml::from_str::<Config>(
            r#"
            [[popup.placements]]
            output = "eDP-1"

            [[popup.placements]]
            output = "eDP-1"
            "#,
        )
        .unwrap();
        let error = config.validate().unwrap_err().to_string();
        assert!(
            error.contains("popup.placements[1].output duplicates"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn semantic_validation_rejects_nonfinite_and_out_of_range_values() {
        let mut config = Config::default();
        config.animation.panel_ms = f32::NAN;
        let error = config.validate().unwrap_err().to_string();
        assert!(error.contains("animation.panel_ms"));

        config = Config::default();
        config.popup.width = ConfigLength::Percent(101.0);
        let error = config.validate().unwrap_err().to_string();
        assert!(error.contains("popup.width"));

        config = Config::default();
        config.popup.fixed_x = ConfigLength::Percent(-25.0);
        config.validate().unwrap();
    }

    #[test]
    fn merge_style_overrides_only_theme_keys() {
        let mut base = toml::Value::try_from(StyleConfig::default()).unwrap();
        let theme: toml::Value = toml::from_str(
            r##"
            accent = "#ff112233"
            text = "#ff445566"
            "##,
        )
        .unwrap();

        merge_style(&mut base, &theme);

        let base_table = base.as_table().unwrap();
        assert_eq!(
            base_table.get("accent").unwrap().as_str().unwrap(),
            "#ff112233"
        );
        assert_eq!(
            base_table.get("text").unwrap().as_str().unwrap(),
            "#ff445566"
        );
        // Untouched fields keep the base's values.
        let defaults = StyleConfig::default();
        assert!(
            base_table
                .get("background")
                .unwrap()
                .as_str()
                .unwrap()
                .eq_ignore_ascii_case(&defaults.background.to_string()),
        );
        assert_eq!(
            base_table.get("radius").unwrap().as_float().unwrap(),
            defaults.radius as f64
        );
    }

    #[test]
    fn absent_theme_field_behaves_as_before() {
        let source = include_str!("../../../config/niri-xmb.toml.example");
        let config = toml::from_str::<Config>(source).unwrap();
        assert!(config.theme.is_none());
    }

    #[test]
    fn resolve_theme_path_handles_tilde_and_relative() {
        let config_dir = Path::new("/home/user/.config/niri-xmb");

        let relative = resolve_theme_path("themes/dank.toml", config_dir);
        assert_eq!(relative, config_dir.join("themes/dank.toml"));

        let absolute = resolve_theme_path("/etc/niri-xmb/theme.toml", config_dir);
        assert_eq!(absolute, PathBuf::from("/etc/niri-xmb/theme.toml"));

        if let Some(home) = std::env::var_os("HOME") {
            let tilde = resolve_theme_path("~/themes/dank.toml", config_dir);
            assert_eq!(tilde, PathBuf::from(home).join("themes/dank.toml"));
        }
    }

    #[test]
    fn missing_theme_file_errors() {
        let dir = std::env::temp_dir().join(format!(
            "niri-xmb-config-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.toml");
        std::fs::write(&config_path, "theme = \"does-not-exist.toml\"\n").unwrap();

        let result = Config::load(&config_path);

        std::fs::remove_dir_all(&dir).ok();

        let err = result.expect_err("missing theme file should error");
        let message = format!("{err:#}");
        assert!(
            message.contains("failed to read theme"),
            "unexpected error message: {message}"
        );
    }

    #[test]
    fn referenced_theme_requires_a_style_table() {
        let error =
            load_source("theme = \"theme.toml\"\n", Some("accent = \"#ff112233\"\n")).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("missing required [style]"), "{message}");
    }

    #[test]
    fn referenced_theme_rejects_wrong_style_type_and_unknown_keys() {
        let error =
            load_source("theme = \"theme.toml\"\n", Some("style = \"dark\"\n")).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("style must be a table"), "{message}");

        let error = load_source(
            "theme = \"theme.toml\"\n",
            Some("[style]\naccent = \"#ff112233\"\naccentt = \"#ff112233\"\n"),
        )
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains("unknown style key style.accentt"),
            "{message}"
        );
    }

    #[test]
    fn referenced_theme_rejects_invalid_color_and_top_level_keys() {
        let error = load_source(
            "theme = \"theme.toml\"\n",
            Some("[style]\naccent = \"blue\"\n"),
        )
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains("invalid") || message.contains("style"),
            "{message}"
        );

        let error = load_source(
            "theme = \"theme.toml\"\n",
            Some("name = \"test\"\n[style]\naccent = \"#ff112233\"\n"),
        )
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("unsupported top-level key"), "{message}");
    }

    #[test]
    fn config_load_runs_semantic_validation() {
        let error = load_source(
            r#"
            [[bars]]
            output = "eDP-1"
            height = 0
            "#,
            None,
        )
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("bars[0].height"), "{message}");
    }

    #[test]
    fn shipped_themes_parse_and_merge() {
        let dank = include_str!("../../../themes/dank.toml");
        let noctalia = include_str!("../../../themes/noctalia.toml");
        let material = include_str!("../../../themes/material-3-expressive.toml");
        let liquid_glass = include_str!("../../../themes/liquid-glass.toml");

        for theme_source in [dank, noctalia, material, liquid_glass] {
            let mut base = toml::Value::try_from(StyleConfig::default()).unwrap();
            let theme_value: toml::Value = toml::from_str(theme_source).unwrap();
            let theme_style = theme_value.get("style").expect("theme has [style] table");
            merge_style(&mut base, theme_style);

            let merged: StyleConfig = base.try_into().unwrap();
            merged.validate().unwrap();
            // A couple of layout fields must survive untouched since the
            // shipped themes only override colours.
            let defaults = StyleConfig::default();
            assert_eq!(merged.radius, defaults.radius);
            assert_eq!(merged.icon_size, defaults.icon_size);
            assert_eq!(merged.panel_padding, defaults.panel_padding);

            // And the theme's own colours must have taken effect.
            let theme_table = theme_style.as_table().unwrap();
            for (key, value) in theme_table {
                let expected = value.as_str().unwrap();
                let actual = match key.as_str() {
                    "background" => &merged.background,
                    "background_end" => &merged.background_end,
                    "surface" => &merged.surface,
                    "surface_hover" => &merged.surface_hover,
                    "border" => &merged.border,
                    "border_soft" => &merged.border_soft,
                    "accent" => &merged.accent,
                    "selection_border" => &merged.selection_border,
                    "text" => &merged.text,
                    "muted" => &merged.muted,
                    "urgent" => &merged.urgent,
                    "shadow" => &merged.shadow,
                    "floating_backing" => &merged.floating_backing,
                    other => panic!("unexpected style key in shipped theme: {other}"),
                };
                assert_eq!(actual.to_string().to_uppercase(), expected.to_uppercase());
            }
        }
    }

    #[test]
    fn json_resolution_matches_daemon_theme_merge() {
        let dir = std::env::temp_dir().join(format!(
            "niri-xmb-config-json-theme-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.toml");
        let theme_path = dir.join("theme.toml");
        std::fs::write(&theme_path, "[style]\nbackground = \"#ff112233\"\n").unwrap();
        let source = "theme = \"theme.toml\"\n[style]\nbackground = \"#ffabcdef\"\n";
        std::fs::write(&config_path, source).unwrap();
        let daemon = Config::load(&config_path).unwrap();
        let json = serde_json::to_value(toml::from_str::<Config>(source).unwrap()).unwrap();
        let preview = Config::from_json_value(&json, &dir).unwrap();
        assert_eq!(preview.style.background, daemon.style.background);
        assert_eq!(
            preview.style.background,
            StyleColor::parse("#ff112233").unwrap()
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Colours are parsed once at load, so an invalid one is refused there
    /// rather than silently becoming black at render time.
    #[test]
    fn invalid_colours_are_refused_at_load() {
        assert!(toml::from_str::<Config>("[style]\naccent = \"1e1e2e\"\n").is_err());
        assert!(toml::from_str::<Config>("[style]\naccent = \"#12345\"\n").is_err());
        assert!(toml::from_str::<Config>("[style]\naccent = \"#gggggg\"\n").is_err());
        assert!(toml::from_str::<Config>("[style]\naccent = \"#1e1e2e\"\n").is_ok());
        assert!(toml::from_str::<Config>("[style]\naccent = \"#ff1e1e2e\"\n").is_ok());
    }

    #[test]
    fn gamepad_is_disabled_by_default() {
        let config = Config::default();
        assert!(!config.gamepad.enabled);
        assert_eq!(config.gamepad.preset, GamepadPreset::None);
        assert!(config.gamepad.devices.is_empty());
        assert_eq!(config.gamepad.buttons, default_xmb_bindings());
        assert!(!config.gamepad.buttons.is_empty());
        assert!(config.gamepad.open_combo.is_empty());
        assert_eq!(config.gamepad.mode.default, GamepadMode::Game);
        assert!(config.gamepad.navi.pointer.enabled);
        assert_eq!(config.gamepad.navi.pointer.accel.decel_floor, 0.05);
        assert_eq!(config.gamepad.navi.pointer.accel.boost_cap, 3.0);
        assert_eq!(config.gamepad.navi.pointer.scroll_accel.boost_cap, 3.0);
        assert!(config.gamepad.navi.bindings.contains_key("BTN_SOUTH"));
        assert_eq!(
            config.gamepad.navi.bindings.get("BTN_SELECT"),
            Some(&"key.esc".to_string())
        );
        assert!(config.gamepad.navi.layers.contains_key("workspace"));
        config.validate().unwrap();
    }

    #[test]
    fn pointer_source_defaults_to_auto() {
        let pointer = GamepadPointerConfig::default();
        assert_eq!(pointer.source, PointerSource::Auto);
        assert_eq!(pointer.scroll_source, PointerSource::Auto);
        assert_eq!(pointer.scroll_curve, 3.0);

        let parsed = toml::from_str::<Config>("[gamepad.navi.pointer]\nenabled = true\n").unwrap();
        assert_eq!(parsed.gamepad.navi.pointer.source, PointerSource::Auto);
        assert_eq!(
            parsed.gamepad.navi.pointer.scroll_source,
            PointerSource::Auto
        );
        assert_eq!(parsed.gamepad.navi.pointer.scroll_curve, 3.0);
    }

    #[test]
    fn pointer_source_parses_explicit_values_and_rejects_unknown() {
        let parsed = toml::from_str::<Config>(
            r#"
            [gamepad.navi.pointer]
            source = "dpad"
            scroll_source = "stick"
            "#,
        )
        .unwrap();
        assert_eq!(parsed.gamepad.navi.pointer.source, PointerSource::Dpad);
        assert_eq!(
            parsed.gamepad.navi.pointer.scroll_source,
            PointerSource::Stick
        );
        assert!(toml::from_str::<Config>("[gamepad.navi.pointer]\nsource = \"both\"\n").is_err());
    }

    #[test]
    fn scroll_curve_range_is_validated() {
        let mut config = Config::default();
        assert!(config.validate().is_ok());
        for value in [0.0_f32, 0.01, 5.1, f32::NAN] {
            config.gamepad.navi.pointer.scroll_curve = value;
            assert!(
                config.validate().is_err(),
                "scroll_curve {value} must be rejected"
            );
        }
        for value in [0.05_f32, 1.0, 5.0] {
            config.gamepad.navi.pointer.scroll_curve = value;
            config.validate().unwrap();
        }
    }

    #[test]
    fn gamepad_bindings_validate_and_parse() {
        let config = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            devices = ["/dev/input/by-id/usb-test-event-joystick"]
            [gamepad.buttons]
            BTN_SOUTH = "confirm"
            "0x221" = "down"
            "0x131" = "close"
            "#,
            None,
        )
        .unwrap();

        assert!(config.gamepad.enabled);
        assert_eq!(config.gamepad.preset, GamepadPreset::Auto);
        assert_eq!(
            config.gamepad.buttons.get("BTN_SOUTH"),
            Some(&GamepadAction::Confirm)
        );
        assert_eq!(
            config.gamepad.buttons.get("0x221"),
            Some(&GamepadAction::Down)
        );
        assert_eq!(
            config.gamepad.buttons.get("0x131"),
            Some(&GamepadAction::Close)
        );
        assert_eq!(gamepad_button_code("BTN_SOUTH").unwrap(), 0x130);
        assert_eq!(gamepad_button_code("0x221").unwrap(), 0x221);
    }

    #[test]
    fn gamepad_rejects_empty_bindings_when_enabled_without_any_input() {
        let error = load_source(
            r#"
            [gamepad]
            enabled = true
            devices = ["/dev/input/event0"]
            [gamepad.buttons]
            [gamepad.navi]
            pointer = { enabled = false }
            bindings = {}
            layers = {}
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("navi input"), "{error:#}");
    }

    #[test]
    fn gamepad_navi_defaults_allow_enabled_without_xmb_bindings() {
        let config = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "none"
            devices = ["/dev/input/event0"]
            "#,
            None,
        )
        .unwrap();
        assert!(config.gamepad.navi.pointer.enabled);
        assert!(config.gamepad.navi.layers.contains_key("workspace"));
    }

    #[test]
    fn gamepad_presets_fill_empty_tables_during_migration() {
        for (name, preset) in [
            ("auto", GamepadPreset::Auto),
            ("xbox", GamepadPreset::Xbox),
            ("ds4", GamepadPreset::Ds4),
            ("flydigi", GamepadPreset::Flydigi),
        ] {
            let config = load_source(
                &format!(
                    r#"
                    [gamepad]
                    enabled = true
                    preset = "{name}"
                    devices = ["/dev/input/event0"]
                    [gamepad.buttons]
                    "#
                ),
                None,
            )
            .unwrap();
            assert_eq!(config.gamepad.preset, preset);
            assert_eq!(
                config.gamepad.buttons.len(),
                preset_xmb_entries(preset).len(),
                "{name}"
            );
        }
    }

    #[test]
    fn gamepad_open_combo_accepts_names_and_numeric_codes() {
        let config = load_source(
            r#"
            [gamepad]
            enabled = true
            devices = ["/dev/input/event0"]
            open_combo = ["BTN_SELECT", "0x13b"]
            "#,
            None,
        )
        .unwrap();

        assert_eq!(
            config.gamepad.open_combo_codes().unwrap(),
            HashSet::from([0x13a, 0x13b])
        );
    }

    #[test]
    fn gamepad_open_combo_requires_two_unique_codes() {
        let error = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            devices = ["/dev/input/event0"]
            open_combo = ["BTN_SELECT"]
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("at least two"), "{error:#}");

        let error = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            devices = ["/dev/input/event0"]
            open_combo = ["BTN_SELECT", "0x13a"]
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("duplicate code"), "{error:#}");
    }

    #[test]
    fn gamepad_navi_config_parses_and_validates() {
        let config = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.mode]
            default = "navi"
            toggle = ["BTN_MODE", "BTN_START"]
            [gamepad.navi.pointer]
            stick = "right"
            deadzone = 0.2
            [gamepad.navi.bindings]
            BTN_SOUTH = "pointer.left"
            [gamepad.navi.layers.workspace]
            hold = ["BTN_TL"]
            [gamepad.navi.layers.workspace.bindings]
            BTN_DPAD_LEFT = "niri.focus-workspace-prev"
            "#,
            None,
        )
        .unwrap();

        assert_eq!(config.gamepad.mode.default, GamepadMode::Navi);
        assert_eq!(
            config.gamepad.navi.pointer.stick,
            GamepadPointerStick::Right
        );
        assert_eq!(
            parse_navi_action("niri.focus-workspace-prev").unwrap(),
            NaviAction::Niri(NaviNiriAction::FocusWorkspacePrev)
        );
        assert_eq!(
            config.gamepad.navi.bindings.get("BTN_SOUTH"),
            Some(&"pointer.left".to_string())
        );
    }

    #[test]
    fn gamepad_navi_keyboard_actions_parse() {
        assert_eq!(
            parse_navi_action("key.esc").unwrap(),
            NaviAction::Key(KeyCode::KEY_ESC.0)
        );
        assert_eq!(
            parse_navi_action("keyboard.enter").unwrap(),
            NaviAction::Key(KeyCode::KEY_ENTER.0)
        );
        assert_eq!(
            parse_navi_action("key.leftctrl").unwrap(),
            NaviAction::Key(KeyCode::KEY_LEFTCTRL.0)
        );
    }

    #[test]
    fn gamepad_navi_rejects_unknown_actions_and_layers() {
        let error = load_source(
            r#"
            [gamepad.navi.bindings]
            BTN_SOUTH = "jump"
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("jump"), "{error:#}");

        let error = load_source(
            r#"
            [gamepad.navi.layers.workspace.bindings]
            BTN_DPAD_LEFT = "niri.focus-workspace-prev"
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("hold"), "{error:#}");
    }

    #[test]
    fn gamepad_mode_toggle_is_validated() {
        let error = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.mode]
            toggle = ["BTN_MODE"]
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("at least two"), "{error:#}");

        let error = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            open_combo = ["BTN_SELECT", "BTN_START"]
            [gamepad.mode]
            toggle = ["BTN_SELECT", "BTN_START"]
            "#,
            None,
        )
        .unwrap_err();
        assert!(
            format!("{error:#}").contains("must differ from gamepad.open_combo"),
            "{error:#}"
        );
    }

    #[test]
    fn gamepad_navi_rejects_invalid_pointer_ranges() {
        let error = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer]
            deadzone = 1.5
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("deadzone"), "{error:#}");
    }

    #[test]
    fn gamepad_speed_socd_parses_all_modes() {
        for (name, expected) in [
            ("last", SpeedSocd::Last),
            ("first", SpeedSocd::First),
            ("cancel", SpeedSocd::Cancel),
            ("multiply", SpeedSocd::Multiply),
            ("prio_decel", SpeedSocd::PrioDecel),
            ("prio_accel", SpeedSocd::PrioAccel),
        ] {
            let source = format!(
                r#"
                [gamepad]
                enabled = true
                preset = "auto"
                [gamepad.navi.pointer]
                speed_socd = "{name}"
                "#
            );
            let config = load_source(&source, None).unwrap();
            assert_eq!(config.gamepad.navi.pointer.speed_socd, expected);
        }
        assert_eq!(GamepadPointerConfig::default().speed_socd, SpeedSocd::Last);
    }

    #[test]
    fn gamepad_trigger_points_validate() {
        let config = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer]
            trigger_deadzone = 0.08
            trigger_points = [
              { pull = 0.25, output = 0.12 },
              { pull = 0.50, output = 0.35 },
              { pull = 0.75, output = 0.68 },
            ]
            "#,
            None,
        )
        .unwrap();
        assert_eq!(config.gamepad.navi.pointer.trigger_points.len(), 3);

        for points in [
            r#"trigger_points = [{ pull = 0.25, output = 0.12 }, { pull = 0.30, output = 0.20 }]"#,
            r#"trigger_points = [{ pull = 0.25, output = 0.40 }, { pull = 0.50, output = 0.20 }]"#,
            r#"trigger_points = [{ pull = 0.05, output = 0.10 }]"#,
            r#"trigger_points = [
                { pull = 0.20, output = 0.10 },
                { pull = 0.30, output = 0.20 },
                { pull = 0.40, output = 0.30 },
                { pull = 0.50, output = 0.40 },
                { pull = 0.60, output = 0.50 },
                { pull = 0.70, output = 0.60 },
            ]"#,
        ] {
            let error = load_source(
                &format!(
                    r#"
                    [gamepad]
                    enabled = true
                    preset = "auto"
                    [gamepad.navi.pointer]
                    trigger_deadzone = 0.08
                    {points}
                    "#
                ),
                None,
            )
            .unwrap_err();
            assert!(format!("{error:#}").contains("trigger_points"), "{error:#}");
        }
    }

    #[test]
    fn gamepad_trigger_shape_defaults_match_and_scroll_shape_validates() {
        let pointer = GamepadPointerConfig::default();
        assert_eq!(pointer.scroll_trigger_deadzone, pointer.trigger_deadzone);
        assert_eq!(pointer.scroll_trigger_full_pull, pointer.trigger_full_pull);
        assert_eq!(pointer.scroll_trigger_curve, pointer.trigger_curve);
        assert_eq!(pointer.scroll_trigger_points, pointer.trigger_points);

        for (deadzone, full_pull, curve) in [(0.0, 0.5, 0.05), (0.89, 1.0, 5.0)] {
            let config = load_source(
                &format!(
                    r#"
                    [gamepad]
                    enabled = true
                    preset = "auto"
                    [gamepad.navi.pointer]
                    scroll_trigger_deadzone = {deadzone}
                    scroll_trigger_full_pull = {full_pull}
                    scroll_trigger_curve = {curve}
                    "#
                ),
                None,
            )
            .unwrap();
            assert_eq!(
                config.gamepad.navi.pointer.scroll_trigger_deadzone,
                deadzone
            );
            assert_eq!(
                config.gamepad.navi.pointer.scroll_trigger_full_pull,
                full_pull
            );
            assert_eq!(config.gamepad.navi.pointer.scroll_trigger_curve, curve);
        }

        for (field, value) in [
            ("trigger_full_pull", "0.49"),
            ("trigger_full_pull", "0.18"),
            ("trigger_full_pull", "1.01"),
            ("scroll_trigger_deadzone", "-0.01"),
            ("scroll_trigger_deadzone", "0.91"),
            ("scroll_trigger_full_pull", "0.49"),
            ("scroll_trigger_full_pull", "0.18"),
            ("scroll_trigger_full_pull", "1.01"),
            ("scroll_trigger_curve", "0.04"),
            ("scroll_trigger_curve", "5.01"),
        ] {
            let error = load_source(
                &format!(
                    r#"
                    [gamepad]
                    enabled = true
                    preset = "auto"
                    [gamepad.navi.pointer]
                    {field} = {value}
                    "#
                ),
                None,
            )
            .unwrap_err();
            assert!(
                format!("{error:#}").contains(&format!("gamepad.navi.pointer.{field}")),
                "{field}={value}: {error:#}"
            );
        }

        for field in ["trigger_points", "scroll_trigger_points"] {
            for points in [
                r#"[{ pull = 0.25, output = 0.40 }, { pull = 0.50, output = 0.20 }]"#,
                r#"[{ pull = 0.05, output = 0.10 }]"#,
                r#"[{ pull = 0.20, output = 0.10 }, { pull = 0.29, output = 0.20 }]"#,
                r#"[{ pull = 1.0, output = 0.90 }]"#,
            ] {
                let error = load_source(
                    &format!(
                        r#"
                        [gamepad]
                        enabled = true
                        preset = "auto"
                        [gamepad.navi.pointer]
                        trigger_deadzone = 0.08
                        scroll_trigger_deadzone = 0.08
                        {field} = {points}
                        "#
                    ),
                    None,
                )
                .unwrap_err();
                assert!(
                    format!("{error:#}").contains(&format!("gamepad.navi.pointer.{field}")),
                    "{field}={points}: {error:#}"
                );
            }
        }

        for field in ["trigger_points", "scroll_trigger_points"] {
            let error = load_source(
                &format!(
                    r#"
                    [gamepad]
                    enabled = true
                    preset = "auto"
                    [gamepad.navi.pointer]
                    trigger_deadzone = 0.08
                    scroll_trigger_deadzone = 0.08
                    {field} = [
                      {{ pull = 0.20, output = 0.10 }},
                      {{ pull = 0.30, output = 0.20 }},
                      {{ pull = 0.40, output = 0.30 }},
                      {{ pull = 0.50, output = 0.40 }},
                      {{ pull = 0.60, output = 0.50 }},
                      {{ pull = 0.70, output = 0.60 }},
                    ]
                    "#
                ),
                None,
            )
            .unwrap_err();
            assert!(
                format!("{error:#}")
                    .contains(&format!("gamepad.navi.pointer.{field} supports at most 5")),
                "{field}: {error:#}"
            );
        }
    }

    #[test]
    fn gamepad_trigger_axes_default_to_left_and_right() {
        let pointer = GamepadPointerConfig::default();
        assert_eq!(pointer.decel_axis, "ABS_Z");
        assert_eq!(pointer.accel_axis, "ABS_RZ");

        let config = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            "#,
            None,
        )
        .unwrap();
        assert_eq!(config.gamepad.navi.pointer.decel_axis, "ABS_Z");
        assert_eq!(config.gamepad.navi.pointer.accel_axis, "ABS_RZ");
    }

    #[test]
    fn gamepad_trigger_axes_accept_a_swap_and_numeric_codes() {
        let config = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer]
            decel_axis = "ABS_RZ"
            accel_axis = "0x2"
            "#,
            None,
        )
        .unwrap();
        assert_eq!(config.gamepad.navi.pointer.decel_axis, "ABS_RZ");
        assert_eq!(config.gamepad.navi.pointer.accel_axis, "0x2");
    }

    #[test]
    fn gamepad_pedal_inputs_accept_buttons_beside_the_triggers() {
        let config = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer]
            decel_axis = "BTN_TL"
            accel_axis = "ABS_RZ"
            "#,
            None,
        )
        .unwrap();
        let pointer = &config.gamepad.navi.pointer;
        assert_eq!(
            pedal_input(&pointer.decel_axis).unwrap(),
            PedalInput::Button(KeyCode::BTN_TL.code())
        );
        assert_eq!(
            pedal_input(&pointer.accel_axis).unwrap(),
            PedalInput::Axis(AbsoluteAxisCode::ABS_RZ.0)
        );
    }

    #[test]
    fn gamepad_pedal_inputs_reject_unknown_duplicate_and_non_trigger_names() {
        for (decel, accel, expected) in [
            ("ABS_W", "ABS_RZ", "unknown gamepad button"),
            ("ABS_RZ", "ABS_RZ", "must name different inputs"),
            ("BTN_SOUTH", "BTN_SOUTH", "must name different inputs"),
            ("ABS_X", "ABS_RZ", "must be a trigger axis"),
        ] {
            let error = load_source(
                &format!(
                    r#"
                    [gamepad]
                    enabled = true
                    preset = "auto"
                    [gamepad.navi.pointer]
                    decel_axis = "{decel}"
                    accel_axis = "{accel}"
                    "#
                ),
                None,
            )
            .unwrap_err();
            let message = format!("{error:#}");
            assert!(message.contains("decel_axis"), "{message}");
            assert!(message.contains(expected), "{message}");
        }
    }

    #[test]
    fn gamepad_navi_rejects_invalid_accel_settings() {
        let error = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer.accel]
            decel_floor = -0.1
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("decel_floor"), "{error:#}");

        let error = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer.scroll_accel]
            boost_cap = 0.5
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("boost_cap"), "{error:#}");

        let error = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer]
            trigger_curve = 10.0
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("trigger_curve"), "{error:#}");

        let error = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer.accel]
            boost_cap = 100.5
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("boost_cap"), "{error:#}");
    }

    #[test]
    fn gamepad_navi_rejects_out_of_range_brake_floor() {
        for floor in ["-0.1", "1.1"] {
            let error = load_source(
                &format!(
                    r#"
                    [gamepad]
                    enabled = true
                    preset = "auto"
                    [gamepad.navi.pointer.scroll_accel]
                    decel_floor = {floor}
                    "#
                ),
                None,
            )
            .unwrap_err();
            assert!(
                format!("{error:#}").contains(
                    "gamepad.navi.pointer.scroll_accel.decel_floor must be between 0 and 1"
                ),
                "{floor}: {error:#}"
            );
        }
    }

    #[test]
    fn gamepad_navi_accepts_zero_floor_and_large_gas() {
        let config = load_source(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.navi.pointer.accel]
            decel_floor = 0.0
            boost_cap = 100.0
            [gamepad.navi.pointer.scroll_accel]
            decel_floor = 1.0
            boost_cap = 100.0
            "#,
            None,
        )
        .expect("0.0 and 1.0 floors and a 100.0 cap are valid");
        let pointer = &config.gamepad.navi.pointer;
        assert_eq!(pointer.accel.decel_floor, 0.0);
        assert_eq!(pointer.scroll_accel.decel_floor, 1.0);
        assert_eq!(pointer.scroll_accel.boost_cap, 100.0);
    }

    #[test]
    fn gamepad_hold_layers_use_one_bounded_list() {
        let cases = [
            (
                r#"
                [gamepad.navi.layers.empty]
                hold = []
                "#,
                "gamepad.navi.layers.empty.hold must name at least one button or trigger",
            ),
            (
                r#"
                [gamepad.navi.layers.three]
                hold = ["BTN_TL", "BTN_TR", "ABS_Z"]
                "#,
                "gamepad.navi.layers.three.hold supports at most two inputs",
            ),
            (
                r#"
                [gamepad.navi.layers.dupe]
                hold = ["BTN_TL", "BTN_TL"]
                "#,
                "gamepad.navi.layers.dupe.hold contains duplicate input",
            ),
            (
                r#"
                [gamepad.navi.layers.badaxis]
                hold = ["ABS_Y"]
                "#,
                "gamepad.navi.layers.badaxis.hold.ABS_Y: only ABS_Z and ABS_RZ can be held",
            ),
            (
                r#"
                [gamepad.navi.layers.one]
                hold = ["BTN_TL"]
                [gamepad.navi.layers.two]
                hold = ["BTN_TL"]
                "#,
                "gamepad.navi.layers.one and gamepad.navi.layers.two hold the same inputs",
            ),
        ];
        for (layers, expected) in cases {
            let config: Config = toml::from_str(&format!("[gamepad]\n{layers}")).unwrap();
            let errors = config.validate_all().join("\n");
            assert!(errors.contains(expected), "{errors}");
        }
    }

    #[test]
    fn gamepad_rejects_open_in_the_popup_table() {
        let config: Config = toml::from_str(
            r#"
            [gamepad]
            enabled = true
            preset = "auto"
            [gamepad.buttons]
            BTN_NORTH = "open"
            "#,
        )
        .unwrap();
        let errors = config.validate_all().join("\n");
        assert!(
            errors.contains(
                "gamepad.buttons.BTN_NORTH: \"open\" works only on the desktop; bind xmb.open in gamepad.navi.bindings"
            ),
            "{errors}"
        );
    }

    #[test]
    fn gamepad_rejects_unknown_presets() {
        let error = toml::from_str::<Config>(
            r#"
            [gamepad]
            preset = "nope"
            "#,
        )
        .unwrap_err();
        assert!(format!("{error}").contains("nope"), "{error}");
    }

    #[test]
    fn gamepad_rejects_relative_device_paths() {
        let error = load_source(
            r#"
            [gamepad]
            enabled = true
            devices = ["event0"]
            [gamepad.buttons]
            BTN_SOUTH = "confirm"
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("absolute"), "{error:#}");
    }

    #[test]
    fn gamepad_rejects_unknown_buttons() {
        let error = load_source(
            r#"
            [gamepad]
            enabled = true
            devices = ["/dev/input/event0"]
            [gamepad.buttons]
            NOT_A_BUTTON = "confirm"
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("NOT_A_BUTTON"), "{error:#}");
    }

    #[test]
    fn gamepad_rejects_unknown_actions() {
        let error = toml::from_str::<Config>(
            r#"
            [gamepad.buttons]
            BTN_SOUTH = "jump"
            "#,
        )
        .unwrap_err();
        assert!(format!("{error}").contains("jump"), "{error}");
    }

    #[test]
    fn gamepad_rejects_duplicate_button_codes() {
        let error = load_source(
            r#"
            [gamepad]
            enabled = true
            devices = ["/dev/input/event0"]
            [gamepad.buttons]
            BTN_SOUTH = "confirm"
            "0x130" = "close"
            "#,
            None,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("duplicate code"), "{error:#}");
    }

    #[test]
    fn slider_typical_ranges_centre_their_daemon_defaults() {
        use slider_typical as typical;
        use std::ops::RangeInclusive;
        let config = Config::default();
        let style = &config.style;
        let pointer = &config.gamepad.navi.pointer;
        let accel = &pointer.accel;
        let bar = BarConfig::default();
        // A slider's typical range must contain the daemon default and leave
        // it between a quarter and three quarters of the bar, so the studio's
        // soft range cannot drift away from the tuned default.
        let cases: &[(&str, RangeInclusive<f64>, f64)] = &[
            (
                "style.panel_radius",
                typical::STYLE_PANEL_RADIUS,
                f64::from(style.panel_radius),
            ),
            (
                "style.border_width",
                typical::STYLE_BORDER_WIDTH,
                f64::from(style.border_width),
            ),
            (
                "style.panel_padding",
                typical::STYLE_PANEL_PADDING,
                f64::from(style.panel_padding),
            ),
            (
                "style.shadow_offset",
                typical::STYLE_SHADOW_OFFSET,
                f64::from(style.shadow_offset),
            ),
            (
                "style.shadow_spread",
                typical::STYLE_SHADOW_SPREAD,
                f64::from(style.shadow_spread),
            ),
            (
                "style.dim_alpha",
                typical::STYLE_DIM_ALPHA,
                f64::from(style.dim_alpha) * 100.0,
            ),
            (
                "style.radius",
                typical::STYLE_RADIUS,
                f64::from(style.radius),
            ),
            (
                "style.empty_dot_radius",
                typical::STYLE_EMPTY_DOT_RADIUS,
                f64::from(style.empty_dot_radius),
            ),
            (
                "style.icon_size",
                typical::STYLE_ICON_SIZE,
                f64::from(style.icon_size),
            ),
            (
                "style.icon_size_focused",
                typical::STYLE_ICON_SIZE_FOCUSED,
                f64::from(style.icon_size_focused),
            ),
            (
                "style.label_font_size",
                typical::STYLE_LABEL_FONT_SIZE,
                f64::from(style.label_font_size),
            ),
            (
                "style.title_font_size",
                typical::STYLE_TITLE_FONT_SIZE,
                f64::from(style.title_font_size),
            ),
            ("style.gap", typical::STYLE_GAP, f64::from(style.gap)),
            (
                "style.canvas_gap",
                typical::STYLE_CANVAS_GAP,
                f64::from(style.canvas_gap),
            ),
            (
                "style.column_gap",
                typical::STYLE_COLUMN_GAP,
                f64::from(style.column_gap),
            ),
            (
                "style.stack_gap",
                typical::STYLE_STACK_GAP,
                f64::from(style.stack_gap),
            ),
            (
                "style.row_gap",
                typical::STYLE_ROW_GAP,
                f64::from(style.row_gap),
            ),
            (
                "style.urgent_ring_width",
                typical::STYLE_URGENT_RING_WIDTH,
                f64::from(style.urgent_ring_width),
            ),
            (
                "style.urgent_ring_padding",
                typical::STYLE_URGENT_RING_PADDING,
                f64::from(style.urgent_ring_padding),
            ),
            (
                "style.urgent_glow_spread",
                typical::STYLE_URGENT_GLOW_SPREAD,
                f64::from(style.urgent_glow_spread),
            ),
            (
                "style.urgent_glow_alpha",
                typical::STYLE_URGENT_GLOW_ALPHA,
                f64::from(style.urgent_glow_alpha) * 100.0,
            ),
            (
                "style.urgent_badge_radius",
                typical::STYLE_URGENT_BADGE_RADIUS,
                f64::from(style.urgent_badge_radius),
            ),
            (
                "style.background_angle",
                typical::STYLE_BACKGROUND_ANGLE,
                f64::from(style.background_angle),
            ),
            (
                "popup.follow_delay_ms",
                typical::POPUP_FOLLOW_DELAY,
                config.popup.follow_delay_ms as f64,
            ),
            (
                "peek.duration_ms",
                typical::PEEK_DURATION,
                config.peek.duration_ms as f64,
            ),
            (
                "peek.arm_grace_ms",
                typical::PEEK_ARM_GRACE,
                config.peek.arm_grace_ms as f64,
            ),
            (
                "peek.demote_ms",
                typical::PEEK_DEMOTE,
                config.peek.demote_ms as f64,
            ),
            (
                "animation.panel_ms",
                typical::ANIMATION_PANEL,
                f64::from(config.animation.panel_ms),
            ),
            (
                "animation.emphasis_ms",
                typical::ANIMATION_EMPHASIS,
                f64::from(config.animation.emphasis_ms),
            ),
            (
                "animation.scroll_ms",
                typical::ANIMATION_SCROLL,
                f64::from(config.animation.scroll_ms),
            ),
            (
                "animation.open_scale",
                typical::ANIMATION_OPEN_SCALE,
                f64::from(config.animation.open_scale),
            ),
            (
                "behavior.popup_grab_region",
                typical::BEHAVIOR_GRAB_REGION,
                config.behavior.popup_grab_region,
            ),
            (
                "behavior.drag_threshold",
                typical::BEHAVIOR_DRAG_THRESHOLD,
                config.behavior.drag_threshold,
            ),
            ("bars.width", typical::BAR_WIDTH, f64::from(bar.width)),
            ("bars.height", typical::BAR_HEIGHT, f64::from(bar.height)),
            ("bars.margin", typical::BAR_MARGIN, f64::from(bar.margin)),
            ("bars.offset", typical::BAR_OFFSET, f64::from(bar.offset)),
            (
                "bars.scroll_repeat_ms",
                typical::BAR_SCROLL_REPEAT,
                bar.scroll_repeat_ms as f64,
            ),
            (
                "gamepad.navi.pointer.deadzone",
                typical::NAVI_DEADZONE,
                f64::from(pointer.deadzone) * 100.0,
            ),
            (
                "gamepad.navi.pointer.curve",
                typical::NAVI_CURVE,
                f64::from(pointer.curve),
            ),
            (
                "gamepad.navi.pointer.trigger_curve",
                typical::NAVI_TRIGGER_CURVE,
                f64::from(pointer.trigger_curve),
            ),
            (
                "gamepad.navi.pointer.speed",
                typical::NAVI_SPEED,
                f64::from(pointer.speed),
            ),
            (
                "gamepad.navi.pointer.max_step",
                typical::NAVI_MAX_STEP,
                f64::from(pointer.max_step),
            ),
            (
                "gamepad.navi.pointer.scroll_speed",
                typical::NAVI_SCROLL_SPEED,
                f64::from(pointer.scroll_speed),
            ),
            (
                "gamepad.navi.pointer.trigger_threshold",
                typical::NAVI_TRIGGER_THRESHOLD,
                f64::from(pointer.trigger_threshold) * 100.0,
            ),
            (
                "gamepad.navi.pointer.accel.decel_floor",
                typical::NAVI_DECEL_FLOOR,
                f64::from(accel.decel_floor),
            ),
            (
                "gamepad.navi.pointer.accel.boost_cap",
                typical::NAVI_BOOST_CAP,
                f64::from(accel.boost_cap),
            ),
            (
                "gamepad.navi.pointer.accel.smoothing_ms",
                typical::NAVI_SMOOTHING,
                f64::from(accel.smoothing_ms),
            ),
            (
                "hold axis threshold",
                typical::NAVI_HOLD_AXIS_THRESHOLD,
                f64::from(default_trigger_threshold()) * 100.0,
            ),
        ];
        for (name, typical, default) in cases {
            assert!(
                typical.contains(default),
                "{name}: default {default} is outside the typical range {typical:?}"
            );
            let fraction = (default - typical.start()) / (typical.end() - typical.start());
            assert!(
                (0.25..=0.75).contains(&fraction),
                "{name}: default {default} sits at {:.0}% of {typical:?}",
                fraction * 100.0
            );
        }
    }
}
