use super::check_theme_reference;
use super::length::{ConfigLength, ConfigLengthBounds, ConfigLengthKind};
use super::limits::{
    ANIMATION_OPEN_SCALE_MAX, ANIMATION_OPEN_SCALE_MIN, MAX_ANIMATION_MS, MAX_BAR_SCROLL_REPEAT_MS,
    MAX_BAR_THICKNESS_PX, MAX_DURATION_MS, MAX_LOGICAL_DIMENSION, MAX_LOGICAL_DIMENSION_PX,
    MAX_OFFSET,
};
use super::{Config, Edge};
use anyhow::Result;
use std::collections::HashSet;

impl Config {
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
            (
                "peek.click_through_delay_ms",
                self.peek.click_through_delay_ms,
            ),
            (
                "peek.pointer_leave_delay_ms",
                self.peek.pointer_leave_delay_ms,
            ),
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
            validate_range(
                "animation.open_scale",
                self.animation.open_scale,
                ANIMATION_OPEN_SCALE_MIN,
                ANIMATION_OPEN_SCALE_MAX,
            ),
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
}

pub(super) fn collect(errors: &mut Vec<String>, result: Result<()>) {
    if let Err(error) = result {
        errors.push(format!("{error:#}"));
    }
}

/// Whether `value` can name a Niri output.
///
/// Niri reports outputs by connector name, such as `DP-1`. Control commands
/// are split on whitespace, so a name that contains any could not be sent.
pub fn is_output_name(value: &str) -> bool {
    validate_output_name(value, "output").is_ok()
}

pub fn validate_output_name(value: &str, field: &str) -> Result<()> {
    if value.is_empty() || value.chars().any(char::is_whitespace) {
        anyhow::bail!("{field} must be a nonempty output name without whitespace, such as DP-1");
    }
    if value.len() > 255 || value.chars().any(char::is_control) {
        anyhow::bail!("{field} must be at most 255 bytes and contain no control characters");
    }
    Ok(())
}

pub fn validate_length(field: &str, value: ConfigLength, bounds: ConfigLengthBounds) -> Result<()> {
    match value {
        ConfigLength::Pixels(value) => {
            validate_range(field, value, bounds.min_pixels, bounds.max_pixels)
        }
        ConfigLength::Percent(value) => {
            validate_range(field, value, bounds.min_percent, bounds.max_percent)
        }
    }
}

/// Parse and validate a raw JSON [`ConfigLength`] field with the daemon's own
/// syntax and bounds, so editors report field errors even when another field
/// prevents full [`Config`] deserialization.
pub fn validate_length_json(
    field: &str,
    kind: ConfigLengthKind,
    value: &serde_json::Value,
) -> Result<()> {
    let parsed: ConfigLength = serde_json::from_value(value.clone()).map_err(|_| match value {
        serde_json::Value::String(text) => anyhow::anyhow!(
            "{field} must be a number or a percentage such as \"25%\"; got {text:?}"
        ),
        _ => anyhow::anyhow!("{field} must be a number or a percentage such as \"25%\""),
    })?;
    validate_length(field, parsed, kind.bounds())
}

/// A number that a validation range can be expressed over.
pub(super) trait RangeValue: Copy + PartialOrd + std::fmt::Display {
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

pub(super) fn validate_range<T: RangeValue>(field: &str, value: T, min: T, max: T) -> Result<()> {
    if !value.is_finite_value() || value < min || value > max {
        if T::FLOAT {
            anyhow::bail!("{field} must be finite and between {min} and {max}; got {value}");
        }
        anyhow::bail!("{field} must be between {min} and {max}; got {value}");
    }
    Ok(())
}
