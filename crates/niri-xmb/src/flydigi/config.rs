//! FlyDigi Vader 4 on-device configuration model.
//!
//! The Vader 4 stores one 84-packet blob per profile slot. The layout is the
//! same legacy config format used by the Vader 3 Pro, with a Vader 4 extension
//! area that carries the nine-point stick curves and the profile name.
//!
//! Parsing is deliberately conservative: unknown and reserved bytes survive a
//! round trip through [`ControllerConfig::to_bytes`]. Editing a known field
//! never has to understand the rest of the blob.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Number of profiles exposed by the controller.
pub const PROFILE_SLOTS: usize = 4;
/// Packets in a profile blob. Each packet carries ten bytes.
pub const PROFILE_PACKETS: usize = 84;
/// Bytes in a profile blob.
pub const PROFILE_BYTES: usize = PROFILE_PACKETS * 10;
/// UTF-16 units in the stored profile name, terminator included.
pub const NAME_MAX_UTF16_UNITS: usize = NAME_BYTES / 2;
/// Macros one profile can hold.
pub const MACRO_LIMIT: usize = 5;

const OFF_VERSION: usize = 0;
const OFF_PACKET_COUNT: usize = 2;
const OFF_LED: usize = 3;
const OFF_KEYS: usize = 13;
const OFF_JOY: usize = 109;
const OFF_TRIGGER_CURVES: usize = 123;
const OFF_MOTION: usize = 137;
const OFF_MOTOR: usize = 145;
const OFF_TRIGGER_MOTOR: usize = 154;
const OFF_LUNPAN: usize = 183;
const OFF_AUTO_TRIGGER: usize = 185;
/// Big-endian flash revision. It is metadata, not a macro count or user setting.
pub const PROFILE_REVISION_OFFSET: usize = 225;
const OFF_RESERVED_A: usize = 227;
const OFF_MACRO_REGION: usize = 230;
const MACRO_REGION_BYTES: usize = 540;
const OFF_NAME: usize = 770;
const NAME_BYTES: usize = 20;
const OFF_JOY_EXT: usize = 790;
const OFF_TRIGGER_EXT: usize = 820;
const OFF_MOTION_CURVE: usize = 830;
const OFF_RESERVED_B: usize = 814;
const OFF_RESERVED_C: usize = 836;

/// Physical buttons in the controller's own table order.
pub const KEY_NAMES: [&str; 32] = [
    "UP", "RIGHT", "DOWN", "LEFT", "A", "B", "SELECT", "X", "Y", "START", "LB", "RB", "LT", "RT",
    "THUMBL", "THUMBR", "C", "Z", "M1", "M2", "M3", "M4", "M5", "M6", "MENU", "KEY25", "KEY26",
    "HOME", "BACK", "KEY29", "KEY30", "KEY31",
];

/// Joystick-direction ids that a button can be mapped to.
pub const JOY_TARGETS: [(u8, &str); 9] = [
    (160, "JO"),
    (161, "JU"),
    (162, "JUR"),
    (163, "JR"),
    (164, "JRD"),
    (165, "JD"),
    (166, "JDL"),
    (167, "JL"),
    (168, "JLU"),
];

/// A mapping target: another controller button, a macro trigger (`0x20`), a
/// joystick direction, the host-side keyboard/mouse layer, or the controller's
/// identity mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyTarget {
    Button(u8),
    Macro,
    Joy(u8),
    KeyboardMouse,
    Identity,
    Unknown(u8),
}

impl KeyTarget {
    pub fn id(self) -> u8 {
        match self {
            Self::Button(id) | Self::Joy(id) | Self::Unknown(id) => id,
            Self::Macro => 32,
            Self::KeyboardMouse => 254,
            Self::Identity => 255,
        }
    }

    pub fn from_id(id: u8) -> Self {
        match id {
            0..=31 => Self::Button(id),
            32 => Self::Macro,
            160..=168 => Self::Joy(id),
            254 => Self::KeyboardMouse,
            255 => Self::Identity,
            other => Self::Unknown(other),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Button(id) => KEY_NAMES[id as usize].to_string(),
            Self::Macro => "MACRO".to_string(),
            Self::Joy(id) => JOY_TARGETS
                .iter()
                .find(|(target, _)| *target == id)
                .map(|(_, name)| (*name).to_string())
                .unwrap_or_else(|| format!("JOY{id}")),
            Self::KeyboardMouse => "KEYBOARD_MOUSE".to_string(),
            Self::Identity => "IDENTITY".to_string(),
            Self::Unknown(id) => format!("ID:{id}"),
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        let trimmed = value.trim();
        let upper = trimmed.to_ascii_uppercase();
        if upper == "MACRO" {
            return Ok(Self::Macro);
        }
        if upper == "KEYBOARD_MOUSE" || upper == "KEYBOARD" || upper == "MOUSE" || upper == "KBM" {
            return Ok(Self::KeyboardMouse);
        }
        if upper == "IDENTITY" || upper == "NONE" || upper == "UNMAPPED" {
            return Ok(Self::Identity);
        }
        if let Some(rest) = upper.strip_prefix("ID:") {
            let id: u8 = rest
                .parse()
                .with_context(|| format!("invalid key target id {rest:?}"))?;
            return Ok(Self::from_id(id));
        }
        if let Ok(id) = trimmed.parse::<u8>() {
            return Ok(Self::from_id(id));
        }
        if let Some((id, _)) = JOY_TARGETS.iter().find(|(_, name)| *name == upper) {
            return Ok(Self::Joy(*id));
        }
        // Common shorthand used by Space Station and the controller manual.
        let alias = match upper.as_str() {
            "L3" => Some("THUMBL"),
            "R3" => Some("THUMBR"),
            "PLAYSTATION" | "GUIDE" | "XBOX" => Some("HOME"),
            "VIEW" => Some("BACK"),
            "MENU" => Some("MENU"),
            _ => None,
        };
        let name = alias.unwrap_or(&upper);
        KEY_NAMES
            .iter()
            .position(|key| *key == name)
            .map(|index| Self::Button(index as u8))
            .with_context(|| format!("unknown key target {value:?}"))
    }
}

impl fmt::Display for KeyTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

impl Serialize for KeyTarget {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.label())
    }
}

impl<'de> Deserialize<'de> for KeyTarget {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).map_err(serde::de::Error::custom)
    }
}

/// One physical key's mapping in the on-device table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyMapping {
    /// Physical key name. This is informational; the array position is
    /// authoritative when writing.
    pub key: String,
    pub target: KeyTarget,
    /// Controller's turbo type. Space Station normally writes 1.
    #[serde(default = "default_turbo_type")]
    pub turbo_type: u8,
    /// Burst rate. Zero means a normal mapping.
    #[serde(default)]
    pub turbo: u8,
}

impl KeyMapping {
    fn identity(index: usize) -> Self {
        Self {
            key: KEY_NAMES[index].to_string(),
            target: KeyTarget::Identity,
            turbo_type: 1,
            turbo: 0,
        }
    }
}

fn default_turbo_type() -> u8 {
    1
}

/// Old-style lighting block embedded in each profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedConfig {
    #[serde(default = "default_led_header")]
    pub header: u8,
    pub mode: u8,
    pub period: u8,
    pub light: u8,
    pub rgb0: [u8; 3],
    pub rgb1: [u8; 3],
}

fn default_led_header() -> u8 {
    32
}

/// A seven-byte curve used by sticks and triggers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Curve {
    #[serde(rename = "type")]
    pub type_: u8,
    pub zero: u8,
    pub p0x: u8,
    pub p0y: u8,
    pub p1x: u8,
    pub p1y: u8,
    pub end: u8,
}

impl Curve {
    fn parse(data: &[u8]) -> Self {
        Self {
            type_: data[0],
            zero: data[1],
            p0x: data[2],
            p0y: data[3],
            p1x: data[4],
            p1y: data[5],
            end: data[6],
        }
    }

    fn write(&self, out: &mut [u8]) {
        out[0] = self.type_;
        out[1] = self.zero;
        out[2] = self.p0x;
        out[3] = self.p0y;
        out[4] = self.p1x;
        out[5] = self.p1y;
        out[6] = self.end;
    }
}

/// Stick curve plus the Vader 4 nine-point extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StickCurve {
    #[serde(flatten)]
    pub curve: Curve,
    /// Nine sampled points in the Vader 4 response curve.
    pub points: [u8; 9],
    pub round_type: u8,
    pub edge: u8,
}

/// Trigger curve plus its five extension bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerCurve {
    #[serde(flatten)]
    pub curve: Curve,
    /// Vader 4 extension. Space Station leaves this opaque.
    pub points: [u8; 5],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sticks {
    pub left: StickCurve,
    pub right: StickCurve,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trigger {
    #[serde(flatten)]
    pub curve: TriggerCurve,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Triggers {
    pub left: Trigger,
    pub right: Trigger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotionCurve {
    pub zero: u8,
    pub p0x: u8,
    pub p0y: u8,
    pub p1x: u8,
    pub p1y: u8,
    pub end: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotionConfig {
    pub map_type: u8,
    pub open_key_id: u8,
    pub open_method: u8,
    pub zero: u8,
    pub sensitivity: u8,
    pub sensitivity_y: u8,
    pub mode: u8,
    pub ext_key_id: u8,
    pub curve: MotionCurve,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Motor {
    #[serde(rename = "type")]
    pub type_: u8,
    pub min: u8,
    pub max: u8,
    pub scale: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VibrationConfig {
    pub main_switch: bool,
    pub left: Motor,
    pub right: Motor,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerMotorSet {
    #[serde(rename = "type")]
    pub type_: u8,
    pub min: u8,
    pub max: u8,
    pub filter: u8,
    pub vibr_limit: u8,
    pub scale: u8,
    pub time_limit: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerMotor {
    pub line: TriggerMotorSet,
    pub micro: TriggerMotorSet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerMotors {
    pub main_switch: bool,
    pub left: TriggerMotor,
    pub right: TriggerMotor,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoTrigger {
    pub mode: u8,
    pub vibration_type: u8,
    pub min_filter: u8,
    pub scale: u8,
    pub vibration_params: [u8; 5],
    pub mixed_border: u8,
    pub mixed_params: [u8; 10],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LunpanConfig {
    #[serde(rename = "type")]
    pub type_: u8,
    pub rev: u8,
}

/// One step in a recorded macro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroStep {
    /// Delay from the previous step, in milliseconds. Stored in 10 ms units.
    pub time_ms: u16,
    /// Target key id.
    pub button: u8,
    /// 1 for press, 0 for release.
    pub state: u8,
}

/// A recorded macro assigned to a physical button.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Macro {
    /// Physical button id that triggers the macro.
    pub button: u8,
    /// Space Station's trigger mode byte.
    #[serde(default)]
    pub trigger_type: u8,
    pub steps: Vec<MacroStep>,
}

/// A complete profile.
///
/// The macro area is decoded into [`Macro`] records. It is regenerated from
/// `macros` on write, so the 540-byte region does not need a hex fallback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControllerConfig {
    #[serde(default = "default_version")]
    pub version: [u8; 2],
    pub name: String,
    pub led: LedConfig,
    pub keys: [KeyMapping; 32],
    pub sticks: Sticks,
    pub triggers: Triggers,
    pub motion: MotionConfig,
    pub vibration: VibrationConfig,
    pub trigger_motors: TriggerMotors,
    pub auto_triggers: [AutoTrigger; 2],
    pub lunpan: LunpanConfig,
    pub random: u16,
    #[serde(default)]
    pub macros: Vec<Macro>,
    #[serde(default = "default_reserved_hex")]
    pub reserved_hex: String,
    #[serde(skip)]
    raw: Vec<u8>,
}

#[derive(Deserialize)]
struct TriggerWire {
    #[serde(flatten)]
    curve: TriggerCurve,
    #[serde(default)]
    auto_trigger: Option<AutoTrigger>,
    #[serde(default)]
    motor: Option<TriggerMotor>,
}

#[derive(Deserialize)]
struct TriggersWire {
    left: TriggerWire,
    right: TriggerWire,
}

#[derive(Deserialize)]
struct ControllerConfigWire {
    #[serde(default = "default_version")]
    version: [u8; 2],
    name: String,
    led: LedConfig,
    keys: [KeyMapping; 32],
    sticks: Sticks,
    triggers: TriggersWire,
    motion: MotionConfig,
    vibration: VibrationConfig,
    trigger_motors: TriggerMotors,
    #[serde(default)]
    auto_triggers: Option<[AutoTrigger; 2]>,
    lunpan: LunpanConfig,
    random: u16,
    #[serde(default)]
    macros: Vec<Macro>,
    #[serde(default = "default_reserved_hex")]
    reserved_hex: String,
}

impl<'de> Deserialize<'de> for ControllerConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = ControllerConfigWire::deserialize(deserializer)?;
        let auto_triggers = match wire.auto_triggers {
            Some(auto_triggers) => {
                if let Some(legacy) = wire.triggers.left.auto_trigger
                    && legacy != auto_triggers[0]
                {
                    return Err(serde::de::Error::custom(
                        "conflicting legacy triggers.left.auto_trigger and auto_triggers[0]",
                    ));
                }
                if let Some(legacy) = wire.triggers.right.auto_trigger
                    && legacy != auto_triggers[1]
                {
                    return Err(serde::de::Error::custom(
                        "conflicting legacy triggers.right.auto_trigger and auto_triggers[1]",
                    ));
                }
                auto_triggers
            }
            None => match (
                wire.triggers.left.auto_trigger,
                wire.triggers.right.auto_trigger,
            ) {
                (Some(left), Some(right)) => [left, right],
                _ => return Err(serde::de::Error::missing_field("auto_triggers")),
            },
        };
        if let Some(legacy) = wire.triggers.left.motor
            && legacy != wire.trigger_motors.left
        {
            return Err(serde::de::Error::custom(
                "conflicting legacy triggers.left.motor and trigger_motors.left",
            ));
        }
        if let Some(legacy) = wire.triggers.right.motor
            && legacy != wire.trigger_motors.right
        {
            return Err(serde::de::Error::custom(
                "conflicting legacy triggers.right.motor and trigger_motors.right",
            ));
        }
        Ok(Self {
            version: wire.version,
            name: wire.name,
            led: wire.led,
            keys: wire.keys,
            sticks: wire.sticks,
            triggers: Triggers {
                left: Trigger {
                    curve: wire.triggers.left.curve,
                },
                right: Trigger {
                    curve: wire.triggers.right.curve,
                },
            },
            motion: wire.motion,
            vibration: wire.vibration,
            trigger_motors: wire.trigger_motors,
            auto_triggers,
            lunpan: wire.lunpan,
            random: wire.random,
            macros: wire.macros,
            reserved_hex: wire.reserved_hex,
            raw: Vec::new(),
        })
    }
}

fn default_reserved_hex() -> String {
    "ff".repeat(13)
}

fn default_version() -> [u8; 2] {
    [1, 3]
}

impl ControllerConfig {
    /// Parse a profile blob returned by the controller.
    pub fn parse(input: &[u8]) -> Result<Self> {
        if input.len() < OFF_AUTO_TRIGGER + 40 {
            bail!(
                "profile blob is too short ({} bytes, need at least {})",
                input.len(),
                OFF_AUTO_TRIGGER + 40
            );
        }
        let mut raw = input.to_vec();
        if raw.len() < PROFILE_BYTES {
            raw.resize(PROFILE_BYTES, 0xFF);
        }
        let packet_count = raw[OFF_PACKET_COUNT] as usize;
        if packet_count != PROFILE_PACKETS && input.len() == PROFILE_BYTES {
            bail!(
                "unexpected packet count {packet_count} in {}-byte profile",
                input.len()
            );
        }

        let mut keys = std::array::from_fn(KeyMapping::identity);
        for (index, key) in keys.iter_mut().enumerate() {
            let offset = OFF_KEYS + index * 3;
            key.target = KeyTarget::from_id(raw[offset]);
            key.turbo_type = raw[offset + 1];
            key.turbo = raw[offset + 2];
        }

        let stick = |index: usize| -> StickCurve {
            let base = OFF_JOY + index * 7;
            let ext = OFF_JOY_EXT + index * 12;
            StickCurve {
                curve: Curve::parse(&raw[base..base + 7]),
                points: std::array::from_fn(|point| raw[ext + 1 + point]),
                round_type: raw[ext + 10],
                edge: raw[ext + 11],
            }
        };
        let trigger_curve = |index: usize| -> TriggerCurve {
            let base = OFF_TRIGGER_CURVES + index * 7;
            let ext = OFF_TRIGGER_EXT + index * 5;
            TriggerCurve {
                curve: Curve::parse(&raw[base..base + 7]),
                points: std::array::from_fn(|point| raw[ext + point]),
            }
        };
        let auto_trigger = |index: usize| -> AutoTrigger {
            let base = OFF_AUTO_TRIGGER + index * 20;
            AutoTrigger {
                mode: raw[base],
                vibration_type: raw[base + 1],
                min_filter: raw[base + 2],
                scale: raw[base + 3],
                vibration_params: std::array::from_fn(|i| raw[base + 4 + i]),
                mixed_border: raw[base + 9],
                mixed_params: std::array::from_fn(|i| raw[base + 10 + i]),
            }
        };
        let trigger_motor_set = |offset: usize| -> TriggerMotorSet {
            TriggerMotorSet {
                type_: raw[offset],
                min: raw[offset + 1],
                max: raw[offset + 2],
                filter: raw[offset + 3],
                vibr_limit: raw[offset + 4],
                scale: raw[offset + 5],
                time_limit: raw[offset + 6],
            }
        };
        let trigger = |index: usize| -> Trigger {
            Trigger {
                curve: trigger_curve(index),
            }
        };

        let name = decode_name(&raw[OFF_NAME..OFF_NAME + NAME_BYTES]);
        let macro_region = &raw[OFF_MACRO_REGION..OFF_MACRO_REGION + MACRO_REGION_BYTES];
        let macros = decode_macros(macro_region);
        let reserved = [
            &raw[OFF_RESERVED_A..OFF_MACRO_REGION],
            &raw[OFF_RESERVED_B..OFF_TRIGGER_EXT],
            &raw[OFF_RESERVED_C..PROFILE_BYTES],
        ]
        .concat();

        Ok(Self {
            version: [raw[OFF_VERSION], raw[OFF_VERSION + 1]],
            name,
            led: LedConfig {
                header: raw[OFF_LED],
                mode: raw[OFF_LED + 1],
                period: raw[OFF_LED + 2],
                light: raw[OFF_LED + 3],
                rgb0: [raw[OFF_LED + 4], raw[OFF_LED + 5], raw[OFF_LED + 6]],
                rgb1: [raw[OFF_LED + 7], raw[OFF_LED + 8], raw[OFF_LED + 9]],
            },
            keys,
            sticks: Sticks {
                left: stick(0),
                right: stick(1),
            },
            triggers: Triggers {
                left: trigger(0),
                right: trigger(1),
            },
            motion: MotionConfig {
                map_type: raw[OFF_MOTION],
                open_key_id: raw[OFF_MOTION + 1],
                open_method: raw[OFF_MOTION + 2],
                zero: raw[OFF_MOTION + 3],
                sensitivity: raw[OFF_MOTION + 4],
                sensitivity_y: raw[OFF_MOTION + 5],
                mode: raw[OFF_MOTION + 6],
                ext_key_id: raw[OFF_MOTION + 7],
                curve: MotionCurve {
                    zero: raw[OFF_MOTION_CURVE],
                    p0x: raw[OFF_MOTION_CURVE + 1],
                    p0y: raw[OFF_MOTION_CURVE + 2],
                    p1x: raw[OFF_MOTION_CURVE + 3],
                    p1y: raw[OFF_MOTION_CURVE + 4],
                    end: raw[OFF_MOTION_CURVE + 5],
                },
            },
            vibration: VibrationConfig {
                main_switch: raw[OFF_MOTOR] == 0,
                left: Motor {
                    type_: raw[OFF_MOTOR + 1],
                    min: raw[OFF_MOTOR + 2],
                    max: raw[OFF_MOTOR + 3],
                    scale: raw[OFF_MOTOR + 4],
                },
                right: Motor {
                    type_: raw[OFF_MOTOR + 5],
                    min: raw[OFF_MOTOR + 6],
                    max: raw[OFF_MOTOR + 7],
                    scale: raw[OFF_MOTOR + 8],
                },
            },
            trigger_motors: TriggerMotors {
                main_switch: raw[OFF_TRIGGER_MOTOR] == 0,
                left: TriggerMotor {
                    line: trigger_motor_set(OFF_TRIGGER_MOTOR + 1),
                    micro: trigger_motor_set(OFF_TRIGGER_MOTOR + 8),
                },
                right: TriggerMotor {
                    line: trigger_motor_set(OFF_TRIGGER_MOTOR + 15),
                    micro: trigger_motor_set(OFF_TRIGGER_MOTOR + 22),
                },
            },
            auto_triggers: [auto_trigger(0), auto_trigger(1)],
            lunpan: LunpanConfig {
                type_: raw[OFF_LUNPAN],
                rev: raw[OFF_LUNPAN + 1],
            },
            random: u16::from_be_bytes([
                raw[PROFILE_REVISION_OFFSET],
                raw[PROFILE_REVISION_OFFSET + 1],
            ]),
            macros,
            reserved_hex: super::hex_encode(&reserved),
            raw,
        })
    }

    /// Serialize the profile back to a 84-packet blob.
    ///
    /// Macros, the name, the switches, and the stick type copy can hold stored
    /// values that decoding simplifies. Those are written only when the setting
    /// differs from what the stored bytes decode to, so saving another setting
    /// leaves them alone.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = if self.raw.len() >= PROFILE_BYTES {
            self.raw[..PROFILE_BYTES].to_vec()
        } else {
            vec![0xFF; PROFILE_BYTES]
        };
        out[OFF_VERSION] = self.version[0];
        out[OFF_VERSION + 1] = self.version[1];
        out[OFF_PACKET_COUNT] = PROFILE_PACKETS as u8;

        out[OFF_LED] = self.led.header;
        out[OFF_LED + 1] = self.led.mode;
        out[OFF_LED + 2] = self.led.period;
        out[OFF_LED + 3] = self.led.light;
        out[OFF_LED + 4..OFF_LED + 7].copy_from_slice(&self.led.rgb0);
        out[OFF_LED + 7..OFF_LED + 10].copy_from_slice(&self.led.rgb1);

        for (index, key) in self.keys.iter().enumerate() {
            let offset = OFF_KEYS + index * 3;
            out[offset] = key.target.id();
            out[offset + 1] = key.turbo_type;
            out[offset + 2] = key.turbo;
        }

        for (index, stick) in [&self.sticks.left, &self.sticks.right]
            .into_iter()
            .enumerate()
        {
            let base = OFF_JOY + index * 7;
            let ext = OFF_JOY_EXT + index * 12;
            if self.raw.is_empty() || out[base] != stick.curve.type_ {
                out[ext] = stick.curve.type_;
            }
            stick.curve.write(&mut out[base..base + 7]);
            out[ext + 1..ext + 10].copy_from_slice(&stick.points);
            out[ext + 10] = stick.round_type;
            out[ext + 11] = stick.edge;
        }

        for (index, trigger) in [&self.triggers.left, &self.triggers.right]
            .into_iter()
            .enumerate()
        {
            trigger.curve.curve.write(
                &mut out[OFF_TRIGGER_CURVES + index * 7..OFF_TRIGGER_CURVES + index * 7 + 7],
            );
            let ext = OFF_TRIGGER_EXT + index * 5;
            out[ext..ext + 5].copy_from_slice(&trigger.curve.points);
        }

        out[OFF_MOTION] = self.motion.map_type;
        out[OFF_MOTION + 1] = self.motion.open_key_id;
        out[OFF_MOTION + 2] = self.motion.open_method;
        out[OFF_MOTION + 3] = self.motion.zero;
        out[OFF_MOTION + 4] = self.motion.sensitivity;
        out[OFF_MOTION + 5] = self.motion.sensitivity_y;
        out[OFF_MOTION + 6] = self.motion.mode;
        out[OFF_MOTION + 7] = self.motion.ext_key_id;
        let curve = &self.motion.curve;
        out[OFF_MOTION_CURVE..OFF_MOTION_CURVE + 6].copy_from_slice(&[
            curve.zero, curve.p0x, curve.p0y, curve.p1x, curve.p1y, curve.end,
        ]);

        write_switch(&mut out[OFF_MOTOR], self.vibration.main_switch);
        out[OFF_MOTOR + 1] = self.vibration.left.type_;
        out[OFF_MOTOR + 2] = self.vibration.left.min;
        out[OFF_MOTOR + 3] = self.vibration.left.max;
        out[OFF_MOTOR + 4] = self.vibration.left.scale;
        out[OFF_MOTOR + 5] = self.vibration.right.type_;
        out[OFF_MOTOR + 6] = self.vibration.right.min;
        out[OFF_MOTOR + 7] = self.vibration.right.max;
        out[OFF_MOTOR + 8] = self.vibration.right.scale;

        write_switch(&mut out[OFF_TRIGGER_MOTOR], self.trigger_motors.main_switch);
        for (index, motor) in [
            &self.trigger_motors.left.line,
            &self.trigger_motors.left.micro,
            &self.trigger_motors.right.line,
            &self.trigger_motors.right.micro,
        ]
        .into_iter()
        .enumerate()
        {
            let offset = OFF_TRIGGER_MOTOR + 1 + index * 7;
            out[offset] = motor.type_;
            out[offset + 1] = motor.min;
            out[offset + 2] = motor.max;
            out[offset + 3] = motor.filter;
            out[offset + 4] = motor.vibr_limit;
            out[offset + 5] = motor.scale;
            out[offset + 6] = motor.time_limit;
        }

        out[OFF_LUNPAN] = self.lunpan.type_;
        out[OFF_LUNPAN + 1] = self.lunpan.rev;

        for (index, auto) in self.auto_triggers.iter().enumerate() {
            let offset = OFF_AUTO_TRIGGER + index * 20;
            out[offset] = auto.mode;
            out[offset + 1] = auto.vibration_type;
            out[offset + 2] = auto.min_filter;
            out[offset + 3] = auto.scale;
            out[offset + 4..offset + 9].copy_from_slice(&auto.vibration_params);
            out[offset + 9] = auto.mixed_border;
            out[offset + 10..offset + 20].copy_from_slice(&auto.mixed_params);
        }

        out[PROFILE_REVISION_OFFSET..PROFILE_REVISION_OFFSET + 2]
            .copy_from_slice(&self.random.to_be_bytes());
        let macro_region = &mut out[OFF_MACRO_REGION..OFF_MACRO_REGION + MACRO_REGION_BYTES];
        if self.raw.is_empty() || self.macros != decode_macros(macro_region) {
            macro_region.copy_from_slice(&encode_macros(&self.macros)?);
        }

        let name = &mut out[OFF_NAME..OFF_NAME + NAME_BYTES];
        if self.raw.is_empty() || self.name != decode_name(name) {
            encode_name(&self.name, name)?;
        }

        let reserved = super::hex_decode(&self.reserved_hex)
            .context("reserved_hex is not valid hexadecimal")?;
        if reserved.len() != 13 {
            bail!("reserved_hex is {} bytes, expected 13", reserved.len());
        }
        out[OFF_RESERVED_A..OFF_MACRO_REGION].copy_from_slice(&reserved[0..3]);
        out[OFF_RESERVED_B..OFF_TRIGGER_EXT].copy_from_slice(&reserved[3..9]);
        out[OFF_RESERVED_C..PROFILE_BYTES].copy_from_slice(&reserved[9..13]);

        Ok(out)
    }

    /// Update rollback bytes after verification without replacing current edits.
    pub fn rebase_raw(&mut self, stored: &Self) {
        self.raw.clone_from(&stored.raw);
        self.random = stored.random;
    }

    /// Compare user-visible profile settings, ignoring rollback `raw` bytes and
    /// flash revision metadata (`random`).
    pub fn same_settings(&self, other: &Self) -> bool {
        self.version == other.version
            && self.name == other.name
            && self.led == other.led
            && self.keys == other.keys
            && self.sticks == other.sticks
            && self.triggers == other.triggers
            && self.motion == other.motion
            && self.vibration == other.vibration
            && self.trigger_motors == other.trigger_motors
            && self.auto_triggers == other.auto_triggers
            && self.lunpan == other.lunpan
            && self.macros == other.macros
            && self.reserved_hex == other.reserved_hex
    }

    /// Raw blob this profile was parsed from, if any.
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    /// Return the profile name in the same form Space Station displays.
    pub fn display_name(&self) -> &str {
        if self.name.is_empty() {
            "(unnamed)"
        } else {
            &self.name
        }
    }

    /// Change one physical key. `key` accepts the names in [`KEY_NAMES`].
    pub fn set_key(&mut self, key: &str, target: KeyTarget, turbo: u8) -> Result<()> {
        let upper = key.trim().to_ascii_uppercase();
        let index = KEY_NAMES
            .iter()
            .position(|name| *name == upper)
            .with_context(|| format!("unknown physical key {key:?}"))?;
        if target != KeyTarget::Macro
            && self
                .macros
                .iter()
                .any(|macro_| usize::from(macro_.button) == index)
        {
            bail!(
                "key {} triggers a macro; remove or reassign that macro first",
                KEY_NAMES[index]
            );
        }
        self.keys[index].target = target;
        self.keys[index].turbo = turbo;
        Ok(())
    }

    /// Set every macro trigger button's key target to [`KeyTarget::Macro`]
    /// (`0x20`), matching what Vader 4 firmware writes to flash on commit.
    pub fn sync_macro_targets(&mut self) {
        for macro_ in &self.macros {
            if let Some(key) = self.keys.get_mut(usize::from(macro_.button)) {
                key.target = KeyTarget::Macro;
            }
        }
    }

    /// Reconcile key targets after `self.macros` changed from `previous_macros`.
    ///
    /// Every button still referenced by `self.macros` gets [`KeyTarget::Macro`].
    /// Any button that lost its last macro and still holds [`KeyTarget::Macro`]
    /// returns to its `fallback_keys` target (when not `Macro`) or
    /// [`KeyTarget::Identity`].
    pub fn sync_macro_targets_from(
        &mut self,
        previous_macros: &[Macro],
        fallback_keys: Option<&[KeyMapping; 32]>,
    ) {
        for old in previous_macros {
            let button = usize::from(old.button);
            if button < self.keys.len()
                && self.keys[button].target == KeyTarget::Macro
                && !self
                    .macros
                    .iter()
                    .any(|current| usize::from(current.button) == button)
            {
                self.keys[button].target = fallback_keys
                    .map(|keys| keys[button].target)
                    .filter(|target| *target != KeyTarget::Macro)
                    .unwrap_or(KeyTarget::Identity);
            }
        }
        self.sync_macro_targets();
    }
}

/// Main switches store 0 for on; any other value is off.
fn write_switch(stored: &mut u8, on: bool) {
    if (*stored == 0) != on {
        *stored = u8::from(!on);
    }
}

/// Decode the 540-byte macro area.
///
/// Layout: `[count][5 start offsets][records]`, where each offset is in
/// four-byte step units from the start of the record area. A record is
/// `[button, count_l, count_h, trigger_type]` followed by
/// `[time_10ms: u16, button, state]` per step.
fn decode_macros(region: &[u8]) -> Vec<Macro> {
    let count = region[0] as usize;
    if !(1..=5).contains(&count) {
        return Vec::new();
    }
    let mut macros = Vec::with_capacity(count);
    for index in 0..count {
        let start = 6 + region[1 + index] as usize * 4;
        if start + 4 > region.len() {
            break;
        }
        let next = if index + 1 < count {
            Some(6 + region[2 + index] as usize * 4)
        } else {
            None
        };
        let capacity = next
            .map(|end| end.min(region.len()).saturating_sub(start + 4) / 4)
            .unwrap_or_else(|| (region.len().saturating_sub(start + 4)) / 4);
        let declared = u16::from_le_bytes([region[start + 1], region[start + 2]]) as usize;
        let step_count = declared.min(capacity);
        let mut steps = Vec::with_capacity(step_count);
        for step in 0..step_count {
            let offset = start + 4 + step * 4;
            let time = u16::from_le_bytes([region[offset], region[offset + 1]]);
            steps.push(MacroStep {
                time_ms: time.saturating_mul(10),
                button: region[offset + 2],
                state: region[offset + 3],
            });
        }
        macros.push(Macro {
            button: region[start],
            trigger_type: region[start + 3],
            steps,
        });
    }
    macros
}

/// Encode macros into the 540-byte macro area.
fn encode_macros(macros: &[Macro]) -> Result<Vec<u8>> {
    if macros.len() > MACRO_LIMIT {
        bail!(
            "a profile can hold at most {MACRO_LIMIT} macros, got {}",
            macros.len()
        );
    }
    let mut region = vec![0xFF; MACRO_REGION_BYTES];
    region[..6].fill(0);
    region[0] = macros.len() as u8;
    let mut cursor = 0usize;
    for (index, macro_) in macros.iter().enumerate() {
        let record = 6 + cursor * 4;
        if record + 4 > MACRO_REGION_BYTES - 2 {
            bail!(
                "macro {} does not fit in the macro area ({} steps so far)",
                index + 1,
                cursor
            );
        }
        if macro_.steps.len() > u16::MAX as usize {
            bail!("macro {} has too many steps", index + 1);
        }
        region[record] = macro_.button;
        let count = (macro_.steps.len() as u16).to_le_bytes();
        region[record + 1] = count[0];
        region[record + 2] = count[1];
        region[record + 3] = macro_.trigger_type;
        for (step_index, step) in macro_.steps.iter().enumerate() {
            let offset = record + 4 + step_index * 4;
            if offset + 4 > MACRO_REGION_BYTES - 2 {
                bail!("macro {} does not fit in the macro area", index + 1);
            }
            let time = step.time_ms / 10;
            region[offset..offset + 2].copy_from_slice(&time.to_le_bytes());
            region[offset + 2] = step.button;
            region[offset + 3] = step.state;
        }
        cursor += 1 + macro_.steps.len();
        if index + 1 < macros.len() {
            let offset = cursor;
            if offset > u8::MAX as usize {
                bail!("macro offset {offset} does not fit in a start-offset byte");
            }
            region[2 + index] = offset as u8;
        }
    }
    Ok(region)
}

fn decode_name(raw: &[u8]) -> String {
    let units: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

fn encode_name(name: &str, out: &mut [u8]) -> Result<()> {
    let units: Vec<u16> = name.encode_utf16().take(NAME_MAX_UTF16_UNITS + 1).collect();
    if units.len() > NAME_MAX_UTF16_UNITS {
        bail!(
            "profile name is too long ({} UTF-16 units, maximum {NAME_MAX_UTF16_UNITS})",
            units.len()
        );
    }
    // The name field shares its tail with reserved 0xFF bytes. Clear only the
    // old name (and its terminator) so a round trip does not disturb them.
    let old_len = out
        .as_chunks::<2>()
        .0
        .iter()
        .position(|pair| pair[0] == 0 && pair[1] == 0)
        .unwrap_or(out.len() / 2);
    let clear_units = (old_len.max(units.len()) + 1).min(out.len() / 2);
    out[..clear_units * 2].fill(0);
    for (index, unit) in units.iter().enumerate() {
        out[index * 2..index * 2 + 2].copy_from_slice(&unit.to_le_bytes());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn fixture(name: &str) -> Vec<u8> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/flydigi")
            .join(name);
        std::fs::read(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
    }

    #[test]
    fn parses_vader4_profile() {
        let config = ControllerConfig::parse(&fixture("slot0.bin")).expect("parse slot0");
        assert_eq!(config.name, "ff14");
        assert_eq!(config.version, [1, 3]);
        assert_eq!(config.led.mode, 4);
        assert_eq!(config.keys[16].target, KeyTarget::Button(14));
        assert_eq!(config.keys[17].target, KeyTarget::Button(15));
        assert_eq!(config.keys[18].target, KeyTarget::Button(5));
        assert_eq!(config.keys[18].turbo, 15);
        assert_eq!(config.sticks.left.curve.type_, 3);
        assert_eq!(config.sticks.left.points[0], 50);
        assert_eq!(config.motion.curve.p0x, 63);
        assert_eq!(config.vibration.left.min, 74);
        assert_eq!(config.trigger_motors.left.line.scale, 50);
        assert_eq!(config.random, 22);
    }

    #[test]
    fn round_trips_all_captured_profiles() {
        for slot in 0..PROFILE_SLOTS {
            let raw = fixture(&format!("slot{slot}.bin"));
            let config = ControllerConfig::parse(&raw).expect("parse");
            let encoded = config.to_bytes().expect("encode");
            assert_eq!(encoded.len(), PROFILE_BYTES);
            assert_eq!(encoded, raw, "slot {slot} did not round trip");
        }
    }

    #[test]
    fn macros_round_trip() {
        let raw = fixture("slot0.bin");
        let mut config = ControllerConfig::parse(&raw).expect("parse");
        assert!(config.macros.is_empty());
        config.random = 0x1234;
        config.macros = vec![
            Macro {
                button: 18,
                trigger_type: 1,
                steps: vec![
                    MacroStep {
                        time_ms: 0,
                        button: 4,
                        state: 1,
                    },
                    MacroStep {
                        time_ms: 120,
                        button: 4,
                        state: 0,
                    },
                ],
            },
            Macro {
                button: 21,
                trigger_type: 0,
                steps: vec![MacroStep {
                    time_ms: 40,
                    button: 5,
                    state: 1,
                }],
            },
        ];
        let encoded = config.to_bytes().expect("encode");
        assert_eq!(&encoded[225..227], &[0x12, 0x34]);
        assert_eq!(encoded[OFF_MACRO_REGION], 2);
        assert_eq!(
            ControllerConfig::parse(&encoded).unwrap().random,
            config.random
        );
        let reparsed = ControllerConfig::parse(&encoded).expect("reparse");
        assert_eq!(reparsed.macros, config.macros);
        assert_eq!(
            decode_macros(&encoded[OFF_MACRO_REGION..OFF_MACRO_REGION + MACRO_REGION_BYTES]),
            config.macros
        );
    }

    #[test]
    fn rejects_more_than_five_macros() {
        let mut config = ControllerConfig::parse(&fixture("slot0.bin")).expect("parse");
        config.macros = (0..6)
            .map(|button| Macro {
                button,
                trigger_type: 0,
                steps: Vec::new(),
            })
            .collect();
        assert!(config.to_bytes().is_err());
    }

    #[test]
    fn edits_survive_round_trip() {
        let raw = fixture("slot1.bin");
        let mut config = ControllerConfig::parse(&raw).expect("parse");
        config.name = "Shooting".to_string();
        config
            .set_key("M4", KeyTarget::Button(3), 0)
            .expect("set key");
        config.led.light = 128;
        config.sticks.right.edge = 7;
        let encoded = config.to_bytes().expect("encode");
        let reparsed = ControllerConfig::parse(&encoded).expect("reparse");
        assert_eq!(reparsed.name, "Shooting");
        assert_eq!(reparsed.keys[21].target, KeyTarget::Button(3));
        assert_eq!(reparsed.keys[21].turbo, 0);
        assert_eq!(reparsed.led.light, 128);
        assert_eq!(reparsed.sticks.right.edge, 7);
    }

    #[test]
    fn target_names_round_trip() {
        for id in [0, 14, 31, 32, 160, 168, 254, 255, 99] {
            let target = KeyTarget::from_id(id);
            let parsed = KeyTarget::parse(&target.label()).expect("parse target");
            assert_eq!(parsed, target);
        }
        assert_eq!(KeyTarget::from_id(32), KeyTarget::Macro);
        assert_eq!(KeyTarget::parse("MACRO").unwrap(), KeyTarget::Macro);
        assert_eq!(KeyTarget::parse("ID:32").unwrap(), KeyTarget::Macro);
        assert_eq!(KeyTarget::Macro.id(), 32);
    }

    #[test]
    fn sync_macro_targets_aligns_keys_and_blocks_conflicting_set_key() {
        let raw = fixture("slot1.bin");
        let mut config = ControllerConfig::parse(&raw).expect("parse");
        let baseline_keys = config.keys.clone();
        assert_eq!(config.keys[22].target, KeyTarget::Identity);
        assert_eq!(config.keys[18].target, KeyTarget::Button(7));

        let prev = config.macros.clone();
        config.macros.push(Macro {
            button: 22,
            trigger_type: 1,
            steps: vec![MacroStep {
                time_ms: 50,
                button: 4,
                state: 1,
            }],
        });
        config.sync_macro_targets_from(&prev, Some(&baseline_keys));
        assert_eq!(config.keys[22].target, KeyTarget::Macro);

        // Firmware forces 0x20 on macro buttons, so remapping M5 must fail upfront.
        let err = config.set_key("M5", KeyTarget::Button(4), 0).unwrap_err();
        assert!(err.to_string().contains("triggers a macro"), "{err}");

        // Reassigning the macro to M1 restores M5 to Identity and marks M1 as Macro.
        let prev = config.macros.clone();
        config.macros[0].button = 18;
        config.sync_macro_targets_from(&prev, Some(&baseline_keys));
        assert_eq!(config.keys[22].target, KeyTarget::Identity);
        assert_eq!(config.keys[18].target, KeyTarget::Macro);

        // Removing the macro restores M1 to its baseline mapping (Square / id 7).
        let prev = config.macros.clone();
        config.macros.clear();
        config.sync_macro_targets_from(&prev, Some(&baseline_keys));
        assert_eq!(config.keys[18].target, KeyTarget::Button(7));
    }

    #[test]
    fn name_encoding_is_utf16le_and_padded() {
        let mut out = [0xAA; NAME_BYTES];
        encode_name("车手", &mut out).expect("encode");
        assert_eq!(decode_name(&out), "车手");
        assert!(out[4..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn profile_name_limit_matches_the_encoder() {
        let mut out = [0u8; NAME_BYTES];
        encode_name(&"a".repeat(NAME_MAX_UTF16_UNITS), &mut out).expect("exact limit encodes");
        let error = encode_name(&"a".repeat(NAME_MAX_UTF16_UNITS + 1), &mut out)
            .expect_err("one unit over the limit must fail");
        assert!(
            error
                .to_string()
                .contains("profile name is too long (11 UTF-16 units, maximum 10)"),
            "unexpected message: {error}"
        );
    }

    #[test]
    fn auto_trigger_and_trigger_motor_edits_round_trip_through_to_bytes() {
        let raw = fixture("slot0.bin");
        let mut config = ControllerConfig::parse(&raw).expect("parse");
        config.auto_triggers[0].mode = 3;
        config.auto_triggers[0].vibration_type = 4;
        config.auto_triggers[0].min_filter = 12;
        config.auto_triggers[0].scale = 88;
        config.auto_triggers[0].mixed_border = 42;
        config.auto_triggers[1].mode = 2;
        config.auto_triggers[1].scale = 77;
        config.trigger_motors.main_switch = !config.trigger_motors.main_switch;
        config.trigger_motors.left.line.scale = 91;
        config.trigger_motors.right.micro.time_limit = 64;

        let encoded = config.to_bytes().expect("encode");
        let reparsed = ControllerConfig::parse(&encoded).expect("reparse");
        assert_eq!(reparsed.auto_triggers, config.auto_triggers);
        assert_eq!(reparsed.trigger_motors, config.trigger_motors);
        assert!(reparsed.same_settings(&config));
    }

    #[test]
    fn legacy_exported_json_deserializes_cleanly_and_rejects_conflicts() {
        let raw = fixture("slot0.bin");
        let config = ControllerConfig::parse(&raw).expect("parse");
        let mut json = serde_json::to_value(&config).expect("serialize");
        // New exports emit only the canonical top-level fields.
        assert!(json["triggers"]["left"].get("auto_trigger").is_none());
        assert!(json["triggers"]["left"].get("motor").is_none());

        // Add matching legacy nested copies (pre-fix export format).
        json["triggers"]["left"]["auto_trigger"] = json["auto_triggers"][0].clone();
        json["triggers"]["right"]["auto_trigger"] = json["auto_triggers"][1].clone();
        json["triggers"]["left"]["motor"] = json["trigger_motors"]["left"].clone();
        json["triggers"]["right"]["motor"] = json["trigger_motors"]["right"].clone();
        let decoded: ControllerConfig =
            serde_json::from_value(json.clone()).expect("matching legacy JSON parses");
        assert!(decoded.same_settings(&config));
        let mut rebased = decoded.clone();
        rebased.rebase_raw(&config);
        assert_eq!(rebased.to_bytes().expect("encode"), raw);

        // Divergent legacy nested field is rejected instead of silently dropped.
        let mut bad_auto = json.clone();
        bad_auto["triggers"]["left"]["auto_trigger"]["mode"] =
            serde_json::json!(config.auto_triggers[0].mode.wrapping_add(1));
        let err = serde_json::from_value::<ControllerConfig>(bad_auto)
            .expect_err("conflicting legacy auto_trigger must fail");
        assert!(
            err.to_string()
                .contains("conflicting legacy triggers.left.auto_trigger"),
            "{err}"
        );

        let mut bad_motor = json;
        bad_motor["triggers"]["right"]["motor"]["line"]["scale"] =
            serde_json::json!(config.trigger_motors.right.line.scale.wrapping_add(1));
        let err = serde_json::from_value::<ControllerConfig>(bad_motor)
            .expect_err("conflicting legacy motor must fail");
        assert!(
            err.to_string()
                .contains("conflicting legacy triggers.right.motor"),
            "{err}"
        );
    }

    #[test]
    fn same_settings_ignores_raw_and_random_revision() {
        let raw = fixture("slot0.bin");
        let parsed = ControllerConfig::parse(&raw).expect("parse");
        let json = serde_json::to_string(&parsed).expect("json");
        let mut from_json: ControllerConfig = serde_json::from_str(&json).expect("decode");
        from_json.random = parsed.random.wrapping_add(5);
        assert_ne!(parsed, from_json, "raw and random differ in Derived Eq");
        assert!(
            parsed.same_settings(&from_json),
            "semantic settings match across JSON and raw parse"
        );
        from_json.auto_triggers[0].scale ^= 1;
        assert!(!parsed.same_settings(&from_json));
    }

    /// Saving one setting rewrites the whole profile, so whatever the
    /// controller stored elsewhere must come back byte for byte, including
    /// values this model cannot represent.
    #[test]
    fn unedited_bytes_survive_a_round_trip_whatever_the_controller_stored() {
        let mut state = 0x9e37_79b9_u32;
        for case in 0..500 {
            let mut blob: Vec<u8> = (0..PROFILE_BYTES)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    state as u8
                })
                .collect();
            blob[OFF_PACKET_COUNT] = PROFILE_PACKETS as u8;
            // Cover empty, plausible, and invalid macro counts evenly.
            blob[OFF_MACRO_REGION] = (case % 7) as u8;
            let config = ControllerConfig::parse(&blob).unwrap();
            let written = config.to_bytes().unwrap();
            let changed: Vec<usize> = (0..PROFILE_BYTES)
                .filter(|&at| written[at] != blob[at])
                .collect();
            assert!(changed.is_empty(), "case {case} rewrote bytes {changed:?}");
        }
    }

    #[test]
    fn edits_to_preserved_regions_still_reach_the_controller() {
        let mut blob = vec![0xFF; PROFILE_BYTES];
        blob[OFF_PACKET_COUNT] = PROFILE_PACKETS as u8;
        let mut config = ControllerConfig::parse(&blob).unwrap();
        assert!(!config.vibration.main_switch && !config.trigger_motors.main_switch);
        config.vibration.main_switch = true;
        config.name = "Racing".into();
        config.sticks.left.curve.type_ = 2;
        config.macros = vec![Macro {
            button: 18,
            trigger_type: 1,
            steps: vec![MacroStep {
                time_ms: 50,
                button: 4,
                state: 1,
            }],
        }];
        let stored = config.to_bytes().unwrap();
        assert_eq!(stored[OFF_MOTOR], 0);
        assert_eq!(stored[OFF_TRIGGER_MOTOR], 0xFF, "untouched switch");
        assert_eq!(stored[OFF_JOY_EXT], 2);
        let read = ControllerConfig::parse(&stored).unwrap();
        assert!(read.same_settings(&config));

        // Clearing the macros and switching off again must also stick.
        let mut config = read;
        config.macros.clear();
        config.vibration.main_switch = false;
        let read = ControllerConfig::parse(&config.to_bytes().unwrap()).unwrap();
        assert!(read.macros.is_empty());
        assert!(!read.vibration.main_switch);
    }
}
