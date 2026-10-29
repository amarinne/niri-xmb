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

/// Standard Xbox/xpad positional layout.
///
/// The Flydigi VADER4 exposes this profile through xpad even though its
/// D-pad arrives as `ABS_HAT0X/Y` rather than `BTN_DPAD_*` key events.
const XBOX_PRESET: &[(&str, GamepadAction)] = &[
    ("BTN_DPAD_UP", GamepadAction::Up),
    ("BTN_DPAD_DOWN", GamepadAction::Down),
    ("BTN_DPAD_LEFT", GamepadAction::Left),
    ("BTN_DPAD_RIGHT", GamepadAction::Right),
    ("BTN_SOUTH", GamepadAction::Confirm),
    ("BTN_EAST", GamepadAction::Close),
    ("BTN_WEST", GamepadAction::Back),
    ("BTN_NORTH", GamepadAction::Tab),
    ("BTN_TL", GamepadAction::Back),
    ("BTN_TR", GamepadAction::Tab),
    ("BTN_SELECT", GamepadAction::Back),
    ("BTN_START", GamepadAction::Confirm),
    ("BTN_MODE", GamepadAction::Close),
];

/// Explicit Flydigi profile: Xbox-compatible face controls plus native M1-M4
/// paddle events. Automatic detection deliberately selects `Xbox` for a
/// Flydigi pad in Xbox/xpad mode; users who want the paddles can opt into this
/// profile with `preset = "flydigi"`.
const FLYDIGI_PRESET: &[(&str, GamepadAction)] = &[
    ("BTN_DPAD_UP", GamepadAction::Up),
    ("BTN_DPAD_DOWN", GamepadAction::Down),
    ("BTN_DPAD_LEFT", GamepadAction::Left),
    ("BTN_DPAD_RIGHT", GamepadAction::Right),
    ("BTN_SOUTH", GamepadAction::Confirm),
    ("BTN_EAST", GamepadAction::Close),
    ("BTN_WEST", GamepadAction::Back),
    ("BTN_NORTH", GamepadAction::Tab),
    ("BTN_TL", GamepadAction::Back),
    ("BTN_TR", GamepadAction::Tab),
    ("BTN_SELECT", GamepadAction::Back),
    ("BTN_START", GamepadAction::Confirm),
    ("BTN_MODE", GamepadAction::Close),
    ("BTN_TRIGGER_HAPPY1", GamepadAction::Left),
    ("BTN_TRIGGER_HAPPY2", GamepadAction::Right),
    ("BTN_TRIGGER_HAPPY3", GamepadAction::Back),
    ("BTN_TRIGGER_HAPPY4", GamepadAction::Confirm),
];

/// Standard DualShock 4 positional layout.
///
/// Linux exposes the same positional key codes as Xbox. The preset is kept
/// separate so the two families can diverge without changing user overrides.
const DS4_PRESET: &[(&str, GamepadAction)] = &[
    ("BTN_DPAD_UP", GamepadAction::Up),
    ("BTN_DPAD_DOWN", GamepadAction::Down),
    ("BTN_DPAD_LEFT", GamepadAction::Left),
    ("BTN_DPAD_RIGHT", GamepadAction::Right),
    ("BTN_SOUTH", GamepadAction::Confirm),
    ("BTN_EAST", GamepadAction::Close),
    ("BTN_WEST", GamepadAction::Back),
    ("BTN_NORTH", GamepadAction::Tab),
    ("BTN_TL", GamepadAction::Back),
    ("BTN_TR", GamepadAction::Tab),
    ("BTN_SELECT", GamepadAction::Back),
    ("BTN_START", GamepadAction::Confirm),
    ("BTN_MODE", GamepadAction::Close),
];

pub(super) fn has_gamepad_input(
    bindings: &HashMap<u16, GamepadAction>,
    combo_codes: &HashSet<u16>,
) -> bool {
    !bindings.is_empty() || !combo_codes.is_empty()
}

fn preset_bindings(preset: GamepadPreset) -> &'static [(&'static str, GamepadAction)] {
    match preset {
        GamepadPreset::Xbox => XBOX_PRESET,
        GamepadPreset::Ds4 => DS4_PRESET,
        GamepadPreset::Flydigi => FLYDIGI_PRESET,
        GamepadPreset::None | GamepadPreset::Auto => &[],
    }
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

/// Merge a preset with the explicit config map. Explicit entries win by
/// evdev code, so `0x130` overrides a preset's `BTN_SOUTH` entry.
pub(super) fn binding_map_for(
    config: &GamepadConfig,
    preset: GamepadPreset,
) -> Result<HashMap<u16, GamepadAction>> {
    let mut bindings = HashMap::new();
    for (name, action) in preset_bindings(preset) {
        bindings.insert(gamepad_button_code(name)?, *action);
    }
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

pub(super) fn detect_preset(path: &Path, device: &Device) -> GamepadPreset {
    let has_face_buttons = device
        .supported_keys()
        .is_some_and(|keys| keys.contains(KeyCode::BTN_SOUTH) && keys.contains(KeyCode::BTN_EAST));
    preset_from_identity(
        &path.display().to_string(),
        device.name().unwrap_or(""),
        device.input_id().vendor(),
        has_face_buttons,
    )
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
    use crate::gamepad::test_support::{explicit_bindings, key, preset_map};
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
    fn xbox_preset_covers_dpad_face_and_system_buttons() {
        let map = preset_map(GamepadPreset::Xbox);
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
        assert_eq!(map.get(&KeyCode::BTN_WEST.0), Some(&GamepadAction::Back));
        assert_eq!(map.get(&KeyCode::BTN_NORTH.0), Some(&GamepadAction::Tab));
        assert_eq!(
            map.get(&KeyCode::BTN_START.0),
            Some(&GamepadAction::Confirm)
        );
        assert_eq!(map.get(&KeyCode::BTN_MODE.0), Some(&GamepadAction::Close));
        assert_eq!(map.len(), XBOX_PRESET.len());
    }

    #[test]
    fn ds4_preset_covers_dpad_face_and_system_buttons() {
        let map = preset_map(GamepadPreset::Ds4);
        assert_eq!(map.get(&KeyCode::BTN_DPAD_UP.0), Some(&GamepadAction::Up));
        assert_eq!(
            map.get(&KeyCode::BTN_DPAD_LEFT.0),
            Some(&GamepadAction::Left)
        );
        assert_eq!(
            map.get(&KeyCode::BTN_SOUTH.0),
            Some(&GamepadAction::Confirm)
        );
        assert_eq!(map.get(&KeyCode::BTN_EAST.0), Some(&GamepadAction::Close));
        assert_eq!(
            map.get(&KeyCode::BTN_START.0),
            Some(&GamepadAction::Confirm)
        );
        assert_eq!(map.len(), DS4_PRESET.len());
    }

    #[test]
    fn xbox_and_ds4_presets_are_intentionally_positionally_identical() {
        // Linux exposes both families through the same positional key codes.
        // Keep separate constants for future divergence; this catches an
        // accidental one-sided edit without treating the duplication as drift.
        assert_eq!(XBOX_PRESET, DS4_PRESET);
    }

    #[test]
    fn flydigi_preset_includes_native_paddles() {
        let map = preset_map(GamepadPreset::Flydigi);
        assert_eq!(
            map.get(&KeyCode::BTN_TRIGGER_HAPPY1.0),
            Some(&GamepadAction::Left)
        );
        assert_eq!(
            map.get(&KeyCode::BTN_TRIGGER_HAPPY4.0),
            Some(&GamepadAction::Confirm)
        );
    }

    #[test]
    fn explicit_overrides_win_over_a_preset_by_code() {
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
        let map = binding_map_for(&config, GamepadPreset::Xbox).unwrap();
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
