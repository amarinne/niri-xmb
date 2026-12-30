//! Isolated per-device remapping for the Razer Tartarus Pro (1532:0244) keypad
//! and the Logitech B100 (046d:c077) foot pedal.
//!
//! This module lives in the `niri-xmb` library crate so the `niri-xmb` CLI,
//! detached background remap workers, and `niri-xmb-config-studio` share one
//! parser, discovery filter, translation engine, PNG exporter, and handover
//! boundary without duplicating logic or spawning subprocesses from UI code.

pub mod cli;
pub mod discovery;
pub mod engine;
pub mod export;
pub mod model;
pub mod worker;

#[cfg(test)]
mod tests;

use crate::paths;
use std::path::PathBuf;

/// Directory storing Tartarus Pro hardware scan (`keys.json`), custom overrides
/// (`bindings.json`), and an optional local photo (`pad.png`).
///
/// Honors `TARTARUS_MAP_DIR` for isolated testing and defaults to
/// `~/.local/share/tartarus-map` so existing readings and overrides stay in
/// place without migration.
pub fn tartarus_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TARTARUS_MAP_DIR")
        && !dir.is_empty()
    {
        return PathBuf::from(dir);
    }
    paths::home_dir().join(".local/share/tartarus-map")
}

/// Tartarus Pro hardware scan baseline (`keys.json`).
pub fn tartarus_scan_file() -> PathBuf {
    tartarus_data_dir().join("keys.json")
}

/// Tartarus Pro custom override bindings (`bindings.json`).
pub fn tartarus_bindings_file() -> PathBuf {
    tartarus_data_dir().join("bindings.json")
}

/// Optional local Tartarus Pro reference photo (`pad.png`).
///
/// Third-party Razer imagery is never bundled into the repository; when this
/// local file is absent, both Config Studio and the PNG exporter render an
/// original vector keypad layout.
pub fn tartarus_photo_file() -> PathBuf {
    tartarus_data_dir().join("pad.png")
}

/// Default output path for annotated Tartarus Pro PNG export.
pub fn default_export_photo() -> PathBuf {
    paths::home_dir().join("Pictures/Tartarus-keys.png")
}

/// Path storing Logitech B100 foot pedal assignments (`pedal.json`).
///
/// Honors `NIRI_XMB_PEDAL_CONFIG`, then `TARTARUS_MAP_DIR/pedal.json` (so
/// isolated test runs keep all peripheral state in one temp dir), and defaults
/// to `<config_dir>/pedal.json`.
pub fn pedal_config_file() -> PathBuf {
    if let Some(path) = std::env::var_os("NIRI_XMB_PEDAL_CONFIG")
        && !path.is_empty()
    {
        return PathBuf::from(path);
    }
    if let Some(dir) = std::env::var_os("TARTARUS_MAP_DIR")
        && !dir.is_empty()
    {
        return PathBuf::from(dir).join("pedal.json");
    }
    paths::config_dir().join("pedal.json")
}

/// Runtime directory for peripheral remap state JSON and logs.
pub fn peripheral_runtime_dir() -> PathBuf {
    paths::runtime_dir()
        .map(|dir| dir.join("niri-xmb"))
        .unwrap_or_else(|| PathBuf::from(format!("/tmp/niri-xmb-{}", unsafe { libc::geteuid() })))
}

/// Legacy `tartarus-map` runtime state file, inspected for safe handover.
pub fn legacy_tartarus_runtime_file() -> PathBuf {
    paths::runtime_dir()
        .map(|dir| dir.join("tartarus-map/remap.json"))
        .unwrap_or_else(|| {
            PathBuf::from(format!("/tmp/tartarus-map-{}/remap.json", unsafe {
                libc::geteuid()
            }))
        })
}
