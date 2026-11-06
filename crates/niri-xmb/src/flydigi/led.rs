//! Vader 4 advanced LED configuration blob.
//!
//! Space Station reads this with command 38 and writes it with 42/41. The blob
//! is a 20-byte header followed by 16 groups of ten RGB units (480 bytes).

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

pub const LED_BYTES: usize = 500;
pub const LED_PACKETS: usize = 50;
pub const LED_GROUPS: usize = 16;
pub const LED_UNITS_PER_GROUP: usize = 10;
pub const LED_HEADER_BYTES: usize = 20;

/// One RGB unit, 0..=100 per channel in Space Station's editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedGroup {
    pub units: [Rgb; LED_UNITS_PER_GROUP],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedConfigV2 {
    #[serde(default = "default_led_version")]
    pub version: [u8; 2],
    #[serde(rename = "type")]
    pub type_: u8,
    pub loop_start: u8,
    pub loop_end: u8,
    pub loop_time: u8,
    pub light_scale: u8,
    pub rgb_num: u8,
    pub led_mode: u8,
    #[serde(default)]
    pub reserve_hex: String,
    pub groups: [LedGroup; LED_GROUPS],
    #[serde(skip)]
    raw: Vec<u8>,
}

fn default_led_version() -> [u8; 2] {
    [0, 2]
}

impl LedConfigV2 {
    pub fn parse(input: &[u8]) -> Result<Self> {
        if input.len() != LED_BYTES {
            bail!("LED config is {} bytes, expected {LED_BYTES}", input.len());
        }
        let mut units = [[Rgb::new(0, 0, 0); LED_UNITS_PER_GROUP]; LED_GROUPS];
        for (group, group_units) in units.iter_mut().enumerate() {
            for (unit, rgb) in group_units.iter_mut().enumerate() {
                let offset = LED_HEADER_BYTES + (group * LED_UNITS_PER_GROUP + unit) * 3;
                *rgb = Rgb::new(input[offset], input[offset + 1], input[offset + 2]);
            }
        }
        Ok(Self {
            version: [input[0], input[1]],
            type_: input[2],
            loop_start: input[3],
            loop_end: input[4],
            loop_time: input[5],
            light_scale: input[6],
            rgb_num: input[7],
            led_mode: input[8],
            reserve_hex: hex_encode(&input[9..LED_HEADER_BYTES]),
            groups: units.map(|units| LedGroup { units }),
            raw: input.to_vec(),
        })
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = if self.raw.len() == LED_BYTES {
            self.raw.clone()
        } else {
            vec![0xFF; LED_BYTES]
        };
        out[0] = self.version[0];
        out[1] = self.version[1];
        out[2] = self.type_;
        out[3] = self.loop_start;
        out[4] = self.loop_end;
        out[5] = self.loop_time;
        out[6] = self.light_scale;
        out[7] = self.rgb_num;
        out[8] = self.led_mode;
        let reserve = hex_decode(&self.reserve_hex)?;
        if reserve.len() != LED_HEADER_BYTES - 9 {
            bail!(
                "LED reserve_hex is {} bytes, expected {}",
                reserve.len(),
                LED_HEADER_BYTES - 9
            );
        }
        out[9..LED_HEADER_BYTES].copy_from_slice(&reserve);
        for (group, group_units) in self.groups.iter().enumerate() {
            for (unit, rgb) in group_units.units.iter().enumerate() {
                let offset = LED_HEADER_BYTES + (group * LED_UNITS_PER_GROUP + unit) * 3;
                out[offset] = rgb.r;
                out[offset + 1] = rgb.g;
                out[offset + 2] = rgb.b;
            }
        }
        Ok(out)
    }

    /// Raw blob this configuration was parsed from, if any.
    /// Update rollback bytes after verification without replacing current edits.
    pub fn rebase_raw(&mut self, stored: &Self) {
        self.raw.clone_from(&stored.raw);
    }

    #[allow(dead_code)] // Used by the config studio, not the CLI binary.
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    /// Set every unit to one color. This is the quick "make the light bar this
    /// color" operation; advanced users can edit individual groups in JSON.
    pub fn set_all(&mut self, rgb: Rgb) {
        for group in &mut self.groups {
            group.units.fill(rgb);
        }
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn hex_decode(value: &str) -> Result<Vec<u8>> {
    let compact: String = value.chars().filter(|c| !c.is_whitespace()).collect();
    if !compact.len().is_multiple_of(2) {
        bail!("hex string has an odd number of digits");
    }
    compact
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let pair = std::str::from_utf8(pair)?;
            u8::from_str_radix(pair, 16).map_err(|_| anyhow::anyhow!("invalid hex byte {pair:?}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn fixture() -> Vec<u8> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/flydigi/led0.bin");
        std::fs::read(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
    }

    #[test]
    fn parses_and_round_trips() {
        let raw = fixture();
        let config = LedConfigV2::parse(&raw).expect("parse LED");
        assert_eq!(config.version, [0, 2]);
        assert_eq!(config.groups.len(), LED_GROUPS);
        assert_eq!(
            config.groups.iter().map(|g| g.units.len()).sum::<usize>(),
            160
        );
        assert_eq!(config.groups[0].units[0], Rgb::new(50, 50, 0));
        assert_eq!(config.to_bytes().expect("encode"), raw);
    }

    #[test]
    fn sets_all_units() {
        let mut config = LedConfigV2::parse(&fixture()).expect("parse");
        config.set_all(Rgb::new(10, 20, 30));
        let encoded = config.to_bytes().expect("encode");
        assert_eq!(
            LedConfigV2::parse(&encoded).unwrap().groups[15].units[9],
            Rgb::new(10, 20, 30)
        );
    }
}
