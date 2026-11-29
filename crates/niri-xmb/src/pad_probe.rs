//! Pad discovery, identity detection, and event normalization shared by the
//! daemon binary and the config studio's D9 fallback takeover.
//!
//! This module lives in the `niri-xmb` library crate so both the daemon binary
//! and the config studio share one compilation unit and one set of types.

use crate::config::{GamepadHints, GamepadPreset};
use anyhow::Result;
use evdev::{EventType, InputEvent, KeyCode};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamepadDiscoveryError {
    pub kind: String,
    pub path: String,
}

// --- Discovery -----------------------------------------------------------

const BY_ID_DIR: &str = "/dev/input/by-id";
#[cfg(test)]
const GAMEPAD_EVENT_SUFFIXES: [&str; 2] = ["-event-joystick", "-event-gamepad"];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeId {
    pub path: PathBuf,
    pub dev: String,
    pub sysfs: PathBuf,
}

#[derive(Debug, Clone)]
pub struct SysfsMetadata {
    pub sysfs_path: PathBuf,
    pub dev: String,
    pub name: String,
    pub phys: String,
    pub properties: String,
    pub properties_bits: std::collections::BTreeSet<u16>,
    pub bustype: u16,
    pub ev: std::collections::BTreeSet<u16>,
    pub key: std::collections::BTreeSet<u16>,
    pub abs: std::collections::BTreeSet<u16>,
    pub by_id_path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct DeviceCandidate {
    pub node: NodeId,
    pub display_path: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct DiscoverySnapshot {
    pub candidates: Vec<DeviceCandidate>,
    pub rejected: usize,
    pub errors: Vec<GamepadDiscoveryError>,
    pub scan_ms: u64,
}

#[cfg(test)]
pub(crate) fn is_gamepad_event_name(name: &str) -> bool {
    GAMEPAD_EVENT_SUFFIXES
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

fn parse_hex_bits(s: &str) -> std::collections::BTreeSet<u16> {
    let mut bits = std::collections::BTreeSet::new();
    let words: Vec<u64> = s
        .split_whitespace()
        .filter_map(|word| u64::from_str_radix(word.trim_start_matches("0x"), 16).ok())
        .collect();
    for (word_index, value) in words.iter().copied().enumerate() {
        for bit in 0..64u16 {
            if value & (1u64 << bit) != 0 {
                let code = word_index as u16 * 64 + bit;
                bits.insert(code);
            }
        }
    }
    // Linux prints input bitmaps with the highest non-zero word first and
    // omits trailing zero words. Try the compact reverse layout as well;
    // the capability predicate still requires a complete stick/button set.
    for word_count in words.len().max(1)..=8 {
        for (word_index, value) in words.iter().copied().enumerate() {
            let offset = word_count.saturating_sub(word_index + 1) * 64;
            for bit in 0..64u16 {
                if value & (1u64 << bit) != 0 {
                    bits.insert(offset as u16 + bit);
                }
            }
        }
    }
    bits
}

fn parse_u16_hex_or_dec(s: &str) -> u16 {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix("0x") {
        u16::from_str_radix(rest, 16).unwrap_or(0)
    } else {
        s.parse::<u16>().unwrap_or(0)
    }
}

fn read_sysfs_metadata(node_path: &Path) -> Result<SysfsMetadata, String> {
    let name = node_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let sysfs_path = PathBuf::from(format!("/sys/class/input/{}/device", name));
    if !sysfs_path.exists() {
        return Err("sysfs not found".to_string());
    }
    let read = |rel: &str| -> String {
        std::fs::read_to_string(sysfs_path.join(rel))
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let dev = read("dev");
    let devname = read("name");
    let phys = read("phys");
    let properties = read("properties");
    let properties_bits = parse_hex_bits(&properties);
    let bustype = parse_u16_hex_or_dec(&read("id/bustype"));
    let ev = parse_hex_bits(&read("capabilities/ev"));
    let key = parse_hex_bits(&read("capabilities/key"));
    let abs = parse_hex_bits(&read("capabilities/abs"));

    // by-id reverse lookup
    let by_id_path = find_by_id_for(node_path);

    Ok(SysfsMetadata {
        sysfs_path,
        dev,
        name: if devname.is_empty() { name } else { devname },
        phys,
        properties,
        properties_bits,
        bustype,
        ev,
        key,
        abs,
        by_id_path,
    })
}

fn find_by_id_for(node_path: &Path) -> Option<PathBuf> {
    let canonical = std::fs::canonicalize(node_path).unwrap_or_else(|_| node_path.to_path_buf());
    let Ok(entries) = std::fs::read_dir(BY_ID_DIR) else {
        return None;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if std::fs::canonicalize(&path).ok() == Some(canonical.clone()) {
            return Some(path);
        }
    }
    None
}

pub fn is_accepted_capability(meta: &SysfsMetadata) -> bool {
    // Reject virtual uinput/Steam duplicates by default.
    let name_lc = meta.name.to_lowercase();
    let phys_lc = meta.phys.to_lowercase();
    if meta.bustype == 0x06 || phys_lc.contains("uinput") || name_lc.contains("uinput") {
        return false;
    }
    // Reject keyboard/mouse/tablet/touch/accelerometer properties.
    if meta.properties.contains("ID_INPUT_KEYBOARD")
        || meta.properties.contains("ID_INPUT_MOUSE")
        || meta.properties.contains("ID_INPUT_TABLET")
        || meta.properties.contains("ID_INPUT_TOUCHPAD")
        || meta.properties.contains("ID_INPUT_TOUCHSCREEN")
        || meta.properties.contains("ID_INPUT_ACCELEROMETER")
        || meta.properties_bits.contains(&1) // INPUT_PROP_DIRECT (touchscreen/tablet)
        || meta.properties_bits.contains(&2) // INPUT_PROP_BUTTONPAD (touchpad)
        || meta.properties_bits.contains(&6)
    {
        return false;
    }
    if !meta.ev.contains(&0) || !meta.ev.contains(&1) {
        return false;
    }
    // Stick pair.
    let stick = (meta.abs.contains(&0) && meta.abs.contains(&1))
        || (meta.abs.contains(&3) && meta.abs.contains(&4));
    if !stick {
        return false;
    }
    // Standard gamepad button.
    let standard_button = meta.key.iter().any(|&k| (304..=318).contains(&k));
    if !standard_button {
        return false;
    }
    true
}

pub fn discover_automatic() -> DiscoverySnapshot {
    let start = std::time::Instant::now();
    let mut candidates = Vec::new();
    let mut rejected = 0usize;
    let mut errors = Vec::new();
    let Ok(entries) = std::fs::read_dir("/dev/input") else {
        return DiscoverySnapshot {
            scan_ms: start.elapsed().as_millis() as u64,
            ..Default::default()
        };
    };
    let mut nodes: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("event"))
        .map(|e| e.path())
        .collect();
    nodes.sort();
    for node_path in nodes {
        match read_sysfs_metadata(&node_path) {
            Ok(meta) => {
                if is_accepted_capability(&meta) {
                    let node = NodeId {
                        path: node_path.clone(),
                        dev: meta.dev.clone(),
                        sysfs: meta.sysfs_path.clone(),
                    };
                    let display_path = meta.by_id_path.clone().unwrap_or_else(|| node_path.clone());
                    candidates.push(DeviceCandidate { node, display_path });
                } else {
                    rejected += 1;
                }
            }
            Err(err) => {
                errors.push(GamepadDiscoveryError {
                    kind: "not_found".to_string(),
                    path: node_path.display().to_string(),
                });
                let _ = err;
            }
        }
    }
    DiscoverySnapshot {
        candidates,
        rejected,
        errors,
        scan_ms: start.elapsed().as_millis() as u64,
    }
}

/// Candidates for the supervisor loop: explicit configured paths or a scan.
///
/// Configured paths are trimmed. Prefer `/dev/input/by-id/...` so a reconnect
/// keeps the same path; `/dev/input/eventN` is accepted for tests and unusual
/// setups.
pub fn discover_snapshot(configured: &[String]) -> DiscoverySnapshot {
    if !configured.is_empty() {
        let mut candidates = Vec::new();
        let mut errors = Vec::new();
        for raw in configured {
            let path = PathBuf::from(raw.trim());
            if path.as_os_str().is_empty() {
                continue;
            }
            if path.parent() == Some(Path::new(BY_ID_DIR)) && !path.exists() {
                // A filename family does not prove physical-device identity.
                // Keep explicit device selection exact and report the missing path.
                errors.push(GamepadDiscoveryError {
                    kind: "configured_missing".to_string(),
                    path: path.display().to_string(),
                });
                continue;
            }
            candidates.push(configured_candidate(path));
        }
        // Repeated configured paths or aliases to the same node must not start duplicate readers.
        deduplicate_candidates(&mut candidates);
        return DiscoverySnapshot {
            candidates,
            rejected: 0,
            errors,
            scan_ms: 0,
        };
    }
    discover_automatic()
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum CandidateIdentity {
    Sysfs(String, PathBuf),
    Path(PathBuf),
}

fn candidate_identity(candidate: &DeviceCandidate) -> CandidateIdentity {
    if !candidate.node.dev.is_empty() || !candidate.node.sysfs.as_os_str().is_empty() {
        CandidateIdentity::Sysfs(candidate.node.dev.clone(), candidate.node.sysfs.clone())
    } else {
        CandidateIdentity::Path(candidate.node.path.clone())
    }
}

fn deduplicate_candidates(candidates: &mut Vec<DeviceCandidate>) {
    let mut seen = std::collections::BTreeSet::new();
    candidates.retain(|candidate| seen.insert(candidate_identity(candidate)));
}

fn configured_candidate(path: PathBuf) -> DeviceCandidate {
    let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let (dev, sysfs) = match read_sysfs_metadata(&canonical) {
        Ok(meta) => (meta.dev, meta.sysfs_path),
        Err(_) => (String::new(), PathBuf::new()),
    };
    DeviceCandidate {
        node: NodeId {
            path: canonical,
            dev,
            sysfs,
        },
        display_path: path,
    }
}

// --- Identity ------------------------------------------------------------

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
pub fn presentation_identity(path: &str, name: &str, vendor: u16) -> GamepadHints {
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

pub fn resolve_identity(
    requested: GamepadPreset,
    path: &str,
    name: &str,
    vendor: u16,
    has_face_buttons: bool,
) -> (GamepadPreset, GamepadHints) {
    let mapping = if requested == GamepadPreset::Auto {
        preset_from_identity(path, name, vendor, has_face_buttons)
    } else {
        requested
    };
    (mapping, presentation_identity(path, name, vendor))
}

/// xpad reports Xbox X/Y at the numeric codes that Linux aliases as
/// `BTN_NORTH`/`BTN_WEST`, but those compass aliases are reversed relative to
/// the physical Xbox layout. The DS4 driver uses the aliases semantically, so
/// normalize only Xbox-compatible readers before dispatching or publishing
/// their events. This keeps the existing config/UI names stable while making
/// a Flydigi pad's physical X and Y land on the right controls.
pub fn normalize_event_for_preset(event: &InputEvent, preset: GamepadPreset) -> InputEvent {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn meta_with(abs: &[u16], key: &[u16], props: &str) -> SysfsMetadata {
        SysfsMetadata {
            sysfs_path: PathBuf::from("/sys/class/input/event0/device"),
            dev: "13:64".into(),
            name: "test".into(),
            phys: "usb-phys".into(),
            properties: props.into(),
            bustype: 3,
            ev: [0, 1, 3].into_iter().collect(),
            key: key.iter().copied().collect(),
            abs: abs.iter().copied().collect(),
            properties_bits: std::collections::BTreeSet::new(),
            by_id_path: None,
        }
    }

    fn key(code: KeyCode, value: i32) -> InputEvent {
        InputEvent::new(EventType::KEY.0, code.0, value)
    }

    #[test]
    fn gamepad_event_names_use_stable_joystick_or_gamepad_suffixes() {
        assert!(is_gamepad_event_name("usb-test-event-joystick"));
        assert!(is_gamepad_event_name("usb-test-event-gamepad"));
        assert!(!is_gamepad_event_name("usb-test-event-kbd"));
        assert!(!is_gamepad_event_name("usb-test-event-mouse"));
    }

    #[test]
    fn configured_device_paths_are_trimmed_and_used() {
        let snapshot = discover_snapshot(&[" /dev/input/event0 ".into()]);
        let paths: Vec<&Path> = snapshot
            .candidates
            .iter()
            .map(|candidate| candidate.display_path.as_path())
            .collect();
        assert_eq!(paths, vec![Path::new("/dev/input/event0")]);
    }

    #[test]
    fn missing_by_id_path_without_family_match_is_reported() {
        let missing = format!(
            "/dev/input/by-id/usb-niri-xmb-missing-{}_x_y-event-joystick",
            std::process::id()
        );
        let snapshot = discover_snapshot(std::slice::from_ref(&missing));
        assert!(snapshot.candidates.is_empty());
        assert_eq!(snapshot.errors.len(), 1);
        assert_eq!(snapshot.errors[0].kind, "configured_missing");
        assert_eq!(snapshot.errors[0].path, missing);
    }

    #[test]
    fn gamepad_event_device_paths_are_preferred_by_suffix() {
        assert!(
            Path::new("/dev/input/by-id/usb-test-event-joystick")
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(is_gamepad_event_name)
        );
    }

    #[test]
    fn capability_predicate_accepts_xbox_and_rejects_others() {
        let xbox = meta_with(&[0, 1, 3, 4], &[304, 305, 307, 308], "ID_INPUT_JOYSTICK=1");
        assert!(is_accepted_capability(&xbox));
        let motion = meta_with(&[0, 1, 2, 3, 4, 5], &[], "ID_INPUT_ACCELEROMETER=1");
        assert!(!is_accepted_capability(&motion));
        let touchpad = meta_with(&[0, 1], &[330], "ID_INPUT_TOUCHPAD=1");
        assert!(!is_accepted_capability(&touchpad));
        let keyboard = meta_with(&[], &[30], "ID_INPUT_KEYBOARD=1");
        assert!(!is_accepted_capability(&keyboard));
    }

    #[test]
    fn sysfs_bitmap_layout_keeps_standard_gamepad_codes() {
        let key = parse_hex_bits("7fdb000000000000 0 0 0 0");
        assert!(key.contains(&304));
        assert!(key.contains(&318));
        let abs = parse_hex_bits("3003f");
        assert!(abs.contains(&0));
        assert!(abs.contains(&5));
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

    #[test]
    fn presentation_identity_is_independent_of_requested_mapping() {
        use crate::config::GamepadHints::*;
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

    #[test]
    fn configured_symlink_alias_deduplicates_and_keeps_first_display_path() {
        let dir = std::env::temp_dir().join(format!("niri-xmb-pad-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let target = dir.join("event99");
        let alias = dir.join("by-id-alias");
        std::fs::write(&target, b"").expect("create target");
        std::os::unix::fs::symlink(&target, &alias).expect("create symlink");
        let canonical = std::fs::canonicalize(&target).expect("canonical target");

        let symlink_first =
            discover_snapshot(&[alias.display().to_string(), target.display().to_string()]);
        assert_eq!(symlink_first.candidates.len(), 1);
        assert_eq!(symlink_first.candidates[0].display_path, alias);
        assert_eq!(symlink_first.candidates[0].node.path, canonical);

        let target_first =
            discover_snapshot(&[target.display().to_string(), alias.display().to_string()]);
        assert_eq!(target_first.candidates.len(), 1);
        assert_eq!(target_first.candidates[0].display_path, target);
        assert_eq!(target_first.candidates[0].node.path, canonical);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn candidates_with_same_sysfs_identity_deduplicate_preserving_first_display_path() {
        let mut candidates = vec![
            DeviceCandidate {
                node: NodeId {
                    path: PathBuf::from("/dev/input/event7"),
                    dev: "13:71".into(),
                    sysfs: PathBuf::from("/sys/class/input/event7/device"),
                },
                display_path: PathBuf::from("/dev/input/by-id/usb-pad-event-joystick"),
            },
            DeviceCandidate {
                node: NodeId {
                    path: PathBuf::from("/dev/input/event7-dup"),
                    dev: "13:71".into(),
                    sysfs: PathBuf::from("/sys/class/input/event7/device"),
                },
                display_path: PathBuf::from("/dev/input/event7"),
            },
        ];
        deduplicate_candidates(&mut candidates);
        assert_eq!(candidates.len(), 1);
        assert_eq!(
            candidates[0].display_path,
            Path::new("/dev/input/by-id/usb-pad-event-joystick")
        );
    }
}
