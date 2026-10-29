//! Pure config-value helpers used by the editor; `StudioApp` remains their state owner.

use niri_xmb::config::ConfigLengthBounds;
use serde_json::{Value, json};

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
