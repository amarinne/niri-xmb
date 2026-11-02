use super::limits::{MAX_LOGICAL_DIMENSION, MAX_OFFSET};
use serde::{Deserialize, Serialize};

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
