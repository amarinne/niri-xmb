//! Native FlyDigi Vader 4 configuration.
//!
//! This module talks to the controller's vendor-specific USB interface, reads
//! and writes the same per-profile blobs Space Station uses, and exposes them
//! through the `niri-xmb controller` command family.

pub mod cli;
pub mod config;
pub mod led;
pub mod protocol;

use anyhow::{Context, Result, bail};

/// Encode raw bytes as lowercase hexadecimal.
pub(crate) fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Decode whitespace-tolerant hexadecimal into raw bytes.
pub(crate) fn hex_decode(value: &str) -> Result<Vec<u8>> {
    let compact: String = value.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return Ok(Vec::new());
    }
    if !compact.len().is_multiple_of(2) {
        bail!("hex string has an odd number of digits");
    }
    let bytes = compact.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let pair = std::str::from_utf8(pair)?;
        out.push(
            u8::from_str_radix(pair, 16).with_context(|| format!("invalid hex byte {pair:?}"))?,
        );
    }
    Ok(out)
}
