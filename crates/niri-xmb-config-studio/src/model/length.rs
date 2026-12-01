//! Length and numeric value formatting helpers for config fields.

use niri_xmb::config::ConfigLengthBounds;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LengthUnit {
    Pixels,
    Percent,
}

impl LengthUnit {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Pixels => "px",
            Self::Percent => "%",
        }
    }
}

pub(crate) fn parse_length_value(value: &Value) -> (LengthUnit, String, Option<f64>) {
    match value {
        Value::String(text) if text.trim_end().ends_with('%') => {
            let number = text.trim_end().trim_end_matches('%').trim().to_string();
            (
                LengthUnit::Percent,
                number.clone(),
                number.parse::<f64>().ok().filter(|v| v.is_finite()),
            )
        }
        Value::String(text) => {
            let number = text.clone();
            (
                LengthUnit::Pixels,
                number.clone(),
                number.trim().parse::<f64>().ok().filter(|v| v.is_finite()),
            )
        }
        Value::Number(number) => {
            let number = format_numeric_number(number);
            (
                LengthUnit::Pixels,
                number.clone(),
                number.parse::<f64>().ok().filter(|v| v.is_finite()),
            )
        }
        _ => (LengthUnit::Pixels, String::new(), None),
    }
}

pub(crate) fn format_length_value(unit: LengthUnit, number: &str) -> Value {
    match unit {
        LengthUnit::Pixels => number
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .map_or_else(
                || Value::String(number.to_string()),
                |value| {
                    if value.fract() == 0.0 && value >= i64::MIN as f64 && value < (i64::MAX as f64)
                    {
                        json!(value as i64)
                    } else {
                        json!(value)
                    }
                },
            ),
        LengthUnit::Percent => Value::String(format!("{}%", number.trim())),
    }
}

pub(crate) fn format_numeric_number(number: &serde_json::Number) -> String {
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

pub(crate) fn numeric_value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => format_numeric_number(number),
        _ => "0".to_string(),
    }
}

pub(crate) fn format_f64_editor_value(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

pub(crate) fn toggle_length_value(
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

pub(crate) fn length_slider_bounds(bounds: ConfigLengthBounds, unit: LengthUnit) -> (f64, f64) {
    match unit {
        LengthUnit::Pixels => (bounds.min_pixels as f64, bounds.max_pixels as f64),
        LengthUnit::Percent => (bounds.min_percent as f64, bounds.max_percent as f64),
    }
}

pub(crate) fn is_intermediate_numeric(text: &str) -> bool {
    matches!(text.trim(), "" | "." | "-" | "+" | "-.")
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
        assert_eq!(format_length_value(LengthUnit::Pixels, "320"), json!(320));
        assert_eq!(
            format_length_value(LengthUnit::Pixels, "320.5"),
            json!(320.5)
        );
        assert_eq!(format_length_value(LengthUnit::Percent, "25"), json!("25%"));
    }

    #[test]
    fn non_finite_pixel_length_stays_string_not_null() {
        for raw in ["inf", "-inf", "NaN", "infinity"] {
            assert_eq!(
                format_length_value(LengthUnit::Pixels, raw),
                Value::String(raw.to_string()),
                "non-finite input {raw} must stay a string"
            );
            assert_eq!(parse_length_value(&Value::String(raw.to_string())).2, None);
        }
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
