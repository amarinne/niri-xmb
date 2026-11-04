//! Controller presets, binding tables, and reconnect history.
//!
//! Identity detection and event normalization live in `shared.rs` so the
//! config studio's fallback takeover maps the same pads the daemon would.

use crate::config::{GamepadAction, GamepadConfig, GamepadPreset, gamepad_button_code};
use anyhow::Result;
use evdev::Device;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const HISTORY_FILE: &str = "niri-xmb/controllers.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct ControllerProfile {
    id: String,
    name: String,
    vendor: u16,
    product: u16,
    version: u16,
    first_seen: u64,
    last_seen: u64,
    connections: u32,
    preset: GamepadPreset,
}

pub(super) fn has_gamepad_input(
    bindings: &HashMap<u16, GamepadAction>,
    combo_codes: &HashSet<u16>,
) -> bool {
    !bindings.is_empty() || !combo_codes.is_empty()
}

/// Build the runtime Popup table from explicit `buttons` entries only.
///
/// Presets no longer add bindings at runtime; migration M4 writes their
/// entries into `gamepad.buttons`, so the config table is the one reference.
/// `preset` still selects mapping detection and the Xbox North/West swap.
/// Presentation hints are detected independently.
pub(super) fn binding_map_for(config: &GamepadConfig) -> Result<HashMap<u16, GamepadAction>> {
    let mut bindings = HashMap::new();
    for (name, action) in &config.buttons {
        bindings.insert(gamepad_button_code(name)?, *action);
    }
    Ok(bindings)
}

fn history_path() -> Option<PathBuf> {
    let root = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
        })?;
    Some(root.join(HISTORY_FILE))
}

pub(super) fn record_controller(_path: &Path, device: &Device, preset: GamepadPreset) {
    let Some(file) = history_path() else { return };
    let id = device.input_id();
    let vendor = id.vendor();
    let product = id.product();
    let version = id.version();
    let name = device.name().unwrap_or("unknown").to_string();
    let stable_id = format!("{vendor:04x}:{product:04x}:{version:04x}:{name}");
    let mut profiles: Vec<ControllerProfile> = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    if let Some(profile) = profiles.iter_mut().find(|profile| profile.id == stable_id) {
        profile.last_seen = now;
        profile.connections = profile.connections.saturating_add(1);
        profile.preset = preset;
    } else {
        profiles.push(ControllerProfile {
            id: stable_id,
            name,
            vendor,
            product,
            version,
            first_seen: now,
            last_seen: now,
            connections: 1,
            preset,
        });
    }
    profiles.sort_by_key(|profile| std::cmp::Reverse(profile.last_seen));
    let Ok(bytes) = serde_json::to_vec_pretty(&profiles) else {
        return;
    };
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let temporary = file.with_extension("json.tmp");
    if std::fs::write(&temporary, bytes).is_ok() {
        let _ = std::fs::rename(temporary, file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad::test_support::{default_popup_map, explicit_bindings};
    use evdev::KeyCode;
    use std::collections::BTreeMap;

    #[test]
    fn explicit_bindings_accept_names_and_numeric_codes() {
        let map = explicit_bindings();
        assert_eq!(map.get(&0x130), Some(&GamepadAction::Confirm));
        assert_eq!(map.get(&0x221), Some(&GamepadAction::Down));
    }

    #[test]
    fn combo_only_input_still_starts_a_reader() {
        assert!(has_gamepad_input(
            &HashMap::new(),
            &HashSet::from([KeyCode::BTN_SELECT.0, KeyCode::BTN_START.0])
        ));
        assert!(has_gamepad_input(&explicit_bindings(), &HashSet::new()));
        assert!(!has_gamepad_input(&HashMap::new(), &HashSet::new()));
    }

    #[test]
    fn default_popup_table_covers_dpad_face_and_system_buttons() {
        let map = default_popup_map();
        assert_eq!(map.get(&KeyCode::BTN_DPAD_UP.0), Some(&GamepadAction::Up));
        assert_eq!(
            map.get(&KeyCode::BTN_DPAD_DOWN.0),
            Some(&GamepadAction::Down)
        );
        assert_eq!(
            map.get(&KeyCode::BTN_DPAD_LEFT.0),
            Some(&GamepadAction::Left)
        );
        assert_eq!(
            map.get(&KeyCode::BTN_DPAD_RIGHT.0),
            Some(&GamepadAction::Right)
        );
        assert_eq!(
            map.get(&KeyCode::BTN_SOUTH.0),
            Some(&GamepadAction::Confirm)
        );
        assert_eq!(map.get(&KeyCode::BTN_EAST.0), Some(&GamepadAction::Close));
        assert_eq!(
            map.get(&KeyCode::BTN_NORTH.0),
            Some(&GamepadAction::Confirm)
        );
        assert_eq!(map.get(&KeyCode::BTN_SELECT.0), Some(&GamepadAction::Close));
        assert_eq!(map.get(&KeyCode::BTN_TL.0), Some(&GamepadAction::Back));
        assert_eq!(map.get(&KeyCode::BTN_TR.0), Some(&GamepadAction::Tab));
        assert_eq!(map.len(), GamepadConfig::default().buttons.len());
    }

    #[test]
    fn explicit_bindings_replace_the_default_table() {
        let config = GamepadConfig {
            enabled: true,
            preset: GamepadPreset::Xbox,
            devices: Vec::new(),
            buttons: BTreeMap::from([
                ("0x130".into(), GamepadAction::Close),
                ("BTN_EAST".into(), GamepadAction::Tab),
            ]),
            open_combo: Vec::new(),
            ..GamepadConfig::default()
        };
        let map = binding_map_for(&config).unwrap();
        assert_eq!(map.get(&KeyCode::BTN_SOUTH.0), Some(&GamepadAction::Close));
        assert_eq!(map.get(&KeyCode::BTN_EAST.0), Some(&GamepadAction::Tab));
    }
}
