//! Controller presets, identity detection, and reconnect history.

use crate::config::{GamepadAction, GamepadConfig, GamepadPreset, gamepad_button_code};
use anyhow::Result;
use evdev::{Device, EventType, InputEvent, KeyCode};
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

/// xpad reports Xbox X/Y at the numeric codes that Linux aliases as
/// `BTN_NORTH`/`BTN_WEST`, but those compass aliases are reversed relative to
/// the physical Xbox layout. The DS4 driver uses the aliases semantically, so
/// normalize only Xbox-compatible readers before dispatching or publishing
/// their events. This keeps the existing config/UI names stable while making
/// a Flydigi pad's physical X and Y land on the right controls.
pub(super) fn normalize_event_for_preset(event: &InputEvent, preset: GamepadPreset) -> InputEvent {
    if event.event_type() != EventType::KEY
        || !matches!(preset, GamepadPreset::Xbox | GamepadPreset::Flydigi)
    {
        return InputEvent::new(event.event_type().0, event.code(), event.value());
    }
    let code = match event.code() {
        code if code == KeyCode::BTN_NORTH.0 => KeyCode::BTN_WEST.0,
        code if code == KeyCode::BTN_WEST.0 => KeyCode::BTN_NORTH.0,
        code => code,
    };
    InputEvent::new(event.event_type().0, code, event.value())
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

fn preset_from_identity(
    path: &str,
    name: &str,
    vendor: u16,
    has_face_buttons: bool,
) -> GamepadPreset {
    let identity = format!("{path} {name}").to_ascii_lowercase();
    if vendor == 0x054c
        || identity.contains("dualshock")
        || identity.contains("dualsense")
        || identity.contains("sony")
        || identity.contains("wireless controller")
        || identity.contains("ds4")
    {
        return GamepadPreset::Ds4;
    }
    if identity.contains("flydigi")
        || identity.contains("vader")
        || identity.contains("xbox")
        || identity.contains("x-box")
        || identity.contains("xpad")
        || identity.contains("microsoft")
        || has_face_buttons
    {
        // Flydigi's xpad interface reports the standard Xbox positional
        // controls. Keep automatic detection on the Xbox map; the explicit
        // Flydigi preset remains available for its native paddle buttons.
        return GamepadPreset::Xbox;
    }
    GamepadPreset::None
}

/// Presentation detection always runs, including preset none and explicit presets.
pub(super) fn presentation_identity(
    path: &str,
    name: &str,
    vendor: u16,
) -> crate::config::GamepadHints {
    use crate::config::GamepadHints;
    if vendor == 0x057e {
        GamepadHints::Nintendo
    } else if vendor == 0x054c
        || ["dualshock", "dualsense", "sony", "ds4"]
            .iter()
            .any(|part| format!("{path} {name}").to_ascii_lowercase().contains(part))
    {
        GamepadHints::Playstation
    } else {
        GamepadHints::Xbox
    }
}

pub(super) fn resolve_identity(
    requested: GamepadPreset,
    path: &str,
    name: &str,
    vendor: u16,
    has_face_buttons: bool,
) -> (GamepadPreset, crate::config::GamepadHints) {
    let mapping = if requested == GamepadPreset::Auto {
        preset_from_identity(path, name, vendor, has_face_buttons)
    } else {
        requested
    };
    (mapping, presentation_identity(path, name, vendor))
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
    use crate::gamepad::test_support::{default_popup_map, explicit_bindings, key};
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

    #[test]
    fn auto_detection_maps_flydigi_vader_to_xbox() {
        assert_eq!(
            preset_from_identity(
                "/dev/input/by-id/usb-Flydigi_Flydigi_VADER4-event-joystick",
                "Flydigi VADER4",
                0x045e,
                true
            ),
            GamepadPreset::Xbox
        );
    }

    #[test]
    fn xbox_face_events_swap_compass_aliases_but_ds4_does_not() {
        let x = normalize_event_for_preset(&key(KeyCode::BTN_NORTH, 1), GamepadPreset::Xbox);
        let y = normalize_event_for_preset(&key(KeyCode::BTN_WEST, 1), GamepadPreset::Flydigi);
        assert_eq!(x.code(), KeyCode::BTN_WEST.0);
        assert_eq!(y.code(), KeyCode::BTN_NORTH.0);

        let ds4 = normalize_event_for_preset(&key(KeyCode::BTN_NORTH, 1), GamepadPreset::Ds4);
        assert_eq!(ds4.code(), KeyCode::BTN_NORTH.0);
    }

    #[test]
    fn auto_detection_maps_sony_devices_to_ds4() {
        assert_eq!(
            preset_from_identity(
                "/dev/input/by-id/usb-Sony_Interactive_Entertainment_Wireless_Controller-event-joystick",
                "Sony Interactive Entertainment Wireless Controller",
                0,
                true
            ),
            GamepadPreset::Ds4
        );
        assert_eq!(
            preset_from_identity("", "", 0x054c, true),
            GamepadPreset::Ds4
        );
    }

    #[test]
    fn auto_detection_uses_xbox_for_other_face_button_gamepads() {
        assert_eq!(
            preset_from_identity("", "Microsoft X-Box 360 pad", 0x045e, true),
            GamepadPreset::Xbox
        );
        assert_eq!(
            preset_from_identity("", "Unknown pad", 0, true),
            GamepadPreset::Xbox
        );
        assert_eq!(
            preset_from_identity("", "Unknown hat-only device", 0, false),
            GamepadPreset::None
        );
    }
}

#[cfg(test)]
mod hints_tests {
    use super::*;
    use crate::config::GamepadHints::*;
    #[test]
    fn presentation_identity_is_independent_of_requested_mapping() {
        for preset in [
            GamepadPreset::None,
            GamepadPreset::Auto,
            GamepadPreset::Xbox,
            GamepadPreset::Ds4,
            GamepadPreset::Flydigi,
        ] {
            let (mapping, hints) =
                resolve_identity(preset, "/dev/input/event1", "Controller", 0x057e, true);
            assert_eq!(
                mapping,
                if preset == GamepadPreset::Auto {
                    GamepadPreset::Xbox
                } else {
                    preset
                }
            );
            assert_eq!(hints, Nintendo);
            assert_eq!(
                presentation_identity("/dev/input/event1", "Controller", 0x054c),
                Playstation
            );
            assert_eq!(
                presentation_identity("/dev/input/event1", "Unknown", 0xffff),
                Xbox
            );
            assert_eq!(
                presentation_identity("/dev/input/event1", "Flydigi VADER4", 0x37d7),
                Xbox
            );
        }
    }
}
