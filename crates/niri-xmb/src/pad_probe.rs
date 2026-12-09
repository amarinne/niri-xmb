//! Pad discovery, identity detection, and event normalization shared by the
//! daemon binary and the config studio's D9 fallback takeover.
//!
//! This module lives in the `niri-xmb` library crate so both the daemon binary
//! and the config studio share one compilation unit and one set of types.

use crate::config::{GamepadHints, GamepadPreset};
use anyhow::Result;
use evdev::{EventType, InputEvent, KeyCode};
use std::collections::HashMap;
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

#[cfg(test)]
fn parse_hex_bits(s: &str) -> std::collections::BTreeSet<u16> {
    let mut bits = std::collections::BTreeSet::new();
    let Some(words): Option<Vec<usize>> = s
        .split_whitespace()
        .map(|word| {
            let hex = word
                .strip_prefix("0x")
                .or_else(|| word.strip_prefix("0X"))
                .unwrap_or(word);
            usize::from_str_radix(hex, 16).ok()
        })
        .collect()
    else {
        return bits;
    };
    // Linux prints input bitmaps in MSB-first `unsigned long` order, omitting
    // leading zero words; the last word always holds bits 0..BITS_PER_LONG.
    let bits_per_word = usize::BITS as usize;
    for (word_index, value) in words.iter().copied().enumerate() {
        let offset = (words.len() - 1 - word_index) * bits_per_word;
        for bit in 0..bits_per_word {
            if value & (1usize << bit) != 0
                && let Ok(code) = u16::try_from(offset + bit)
            {
                bits.insert(code);
            }
        }
    }
    bits
}

fn parse_u16_hex(s: &str) -> u16 {
    let s = s.trim();
    let hex = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    u16::from_str_radix(hex, 16).unwrap_or(0)
}

#[cfg(test)]
fn read_sysfs_metadata_from(
    sysfs_input_root: &Path,
    node_path: &Path,
) -> Result<SysfsMetadata, String> {
    let name = node_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let event_sysfs = sysfs_input_root.join(&name);
    let raw_device_path = event_sysfs.join("device");
    if !raw_device_path.exists() {
        return Err("sysfs not found".to_string());
    }
    let sysfs_path =
        std::fs::canonicalize(&raw_device_path).unwrap_or_else(|_| raw_device_path.clone());
    let read_file = |path: PathBuf| -> String {
        std::fs::read_to_string(path)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let read = |rel: &str| -> String { read_file(sysfs_path.join(rel)) };
    let dev = read_file(event_sysfs.join("dev"));
    let devname = read("name");
    let phys = read("phys");
    let properties = read("properties");
    let properties_bits = parse_hex_bits(&properties);
    let bustype = parse_u16_hex(&read("id/bustype"));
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

fn find_by_id_map() -> HashMap<PathBuf, PathBuf> {
    let mut map = HashMap::new();
    let Ok(entries) = std::fs::read_dir(BY_ID_DIR) else {
        return map;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(canonical) = std::fs::canonicalize(&path) {
            map.entry(canonical).or_insert(path);
        }
    }
    map
}

#[cfg(test)]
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

fn lowest_hex_word(s: &str) -> usize {
    let Some(last) = s.split_whitespace().last() else {
        return 0;
    };
    let hex = last
        .strip_prefix("0x")
        .or_else(|| last.strip_prefix("0X"))
        .unwrap_or(last);
    usize::from_str_radix(hex, 16).unwrap_or(0)
}

fn hex_bitmap_has_range(s: &str, start_bit: usize, end_bit_inclusive: usize) -> bool {
    let bits_per_word = usize::BITS as usize;
    for (rev_word_index, word_str) in s.split_whitespace().rev().enumerate() {
        let hex = word_str
            .strip_prefix("0x")
            .or_else(|| word_str.strip_prefix("0X"))
            .unwrap_or(word_str);
        let Ok(value) = usize::from_str_radix(hex, 16) else {
            return false;
        };
        if value == 0 {
            continue;
        }
        let word_start = rev_word_index * bits_per_word;
        let word_end = word_start + bits_per_word - 1;
        if word_end < start_bit {
            continue;
        }
        if word_start > end_bit_inclusive {
            break;
        }
        let lo = start_bit.saturating_sub(word_start);
        let hi = (end_bit_inclusive - word_start).min(bits_per_word - 1);
        for bit in lo..=hi {
            if value & (1usize << bit) != 0 {
                return true;
            }
        }
    }
    false
}

/// Fast-path sysfs probe for automatic discovery.
///
/// Rejects non-gamepad nodes (keyboards, mice, audio jacks, buttons) after
/// reading `capabilities/ev` (and `abs`/`key` only when needed) without
/// canonicalizing symlinks, parsing full bitmaps into `BTreeSet`s, or
/// scanning `/dev/input/by-id`.
fn probe_accepted_node_from(
    sysfs_input_root: &Path,
    node_path: &Path,
) -> Result<Option<NodeId>, String> {
    let name = node_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let event_sysfs = sysfs_input_root.join(name);
    let raw_device_path = event_sysfs.join("device");

    let ev_str = match std::fs::read_to_string(raw_device_path.join("capabilities/ev")) {
        Ok(s) => s,
        Err(_) => {
            if !raw_device_path.exists() {
                return Err("sysfs not found".to_string());
            }
            return Ok(None);
        }
    };
    // Must support EV_SYN (0), EV_KEY (1), and EV_ABS (3).
    const EV_REQUIRED: usize = (1 << 0) | (1 << 1) | (1 << 3);
    if (lowest_hex_word(&ev_str) & EV_REQUIRED) != EV_REQUIRED {
        return Ok(None);
    }

    let abs_str =
        std::fs::read_to_string(raw_device_path.join("capabilities/abs")).unwrap_or_default();
    let abs_w0 = lowest_hex_word(&abs_str);
    let has_stick = ((abs_w0 & ((1 << 0) | (1 << 1))) == ((1 << 0) | (1 << 1)))
        || ((abs_w0 & ((1 << 3) | (1 << 4))) == ((1 << 3) | (1 << 4)));
    if !has_stick {
        return Ok(None);
    }

    let key_str =
        std::fs::read_to_string(raw_device_path.join("capabilities/key")).unwrap_or_default();
    if !hex_bitmap_has_range(&key_str, 304, 318) {
        return Ok(None);
    }

    // Remaining checks run only for the 0–2 candidate gamepads on the system.
    let read_trimmed = |path: PathBuf| -> String {
        std::fs::read_to_string(path)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let bustype = parse_u16_hex(&read_trimmed(raw_device_path.join("id/bustype")));
    if bustype == 0x06 {
        return Ok(None);
    }
    let props_w0 = lowest_hex_word(&read_trimmed(raw_device_path.join("properties")));
    const REJECT_PROPS: usize = (1 << 1) | (1 << 2) | (1 << 6);
    if (props_w0 & REJECT_PROPS) != 0 {
        return Ok(None);
    }
    let devname = read_trimmed(raw_device_path.join("name"));
    let phys = read_trimmed(raw_device_path.join("phys"));
    if devname.to_lowercase().contains("uinput") || phys.to_lowercase().contains("uinput") {
        return Ok(None);
    }

    let sysfs_path =
        std::fs::canonicalize(&raw_device_path).unwrap_or_else(|_| raw_device_path.clone());
    let dev = read_trimmed(event_sysfs.join("dev"));
    Ok(Some(NodeId {
        path: node_path.to_path_buf(),
        dev,
        sysfs: sysfs_path,
    }))
}

pub fn is_accepted_capability(meta: &SysfsMetadata) -> bool {
    // Reject virtual uinput/Steam duplicates by default.
    let name_lc = meta.name.to_lowercase();
    let phys_lc = meta.phys.to_lowercase();
    if meta.bustype == 0x06 || phys_lc.contains("uinput") || name_lc.contains("uinput") {
        return false;
    }
    // Reject touchscreen/tablet, touchpad, and accelerometer input properties.
    if meta.properties_bits.contains(&1) // INPUT_PROP_DIRECT (touchscreen/tablet)
        || meta.properties_bits.contains(&2) // INPUT_PROP_BUTTONPAD (touchpad)
        || meta.properties_bits.contains(&6)
    // INPUT_PROP_ACCELEROMETER
    {
        return false;
    }
    if !meta.ev.contains(&0) || !meta.ev.contains(&1) || !meta.ev.contains(&3) {
        return false;
    }
    // Stick pair.
    let stick = (meta.abs.contains(&0) && meta.abs.contains(&1))
        || (meta.abs.contains(&3) && meta.abs.contains(&4));
    if !stick {
        return false;
    }
    // Standard gamepad button.
    meta.key.iter().any(|&k| (304..=318).contains(&k))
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
    let mut by_id_map: Option<HashMap<PathBuf, PathBuf>> = None;
    let sysfs_root = Path::new("/sys/class/input");
    for node_path in nodes {
        match probe_accepted_node_from(sysfs_root, &node_path) {
            Ok(Some(node)) => {
                let map = by_id_map.get_or_insert_with(find_by_id_map);
                let canonical =
                    std::fs::canonicalize(&node_path).unwrap_or_else(|_| node_path.clone());
                let display_path = map
                    .get(&canonical)
                    .cloned()
                    .unwrap_or_else(|| node_path.clone());
                candidates.push(DeviceCandidate { node, display_path });
            }
            Ok(None) => {
                rejected += 1;
            }
            Err(_) => {
                errors.push(GamepadDiscoveryError {
                    kind: "not_found".to_string(),
                    path: node_path.display().to_string(),
                });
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
    let (dev, sysfs) = read_node_identity(&canonical);
    DeviceCandidate {
        node: NodeId {
            path: canonical,
            dev,
            sysfs,
        },
        display_path: path,
    }
}

fn read_node_identity(node_path: &Path) -> (String, PathBuf) {
    let name = node_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let event_sysfs = Path::new("/sys/class/input").join(name);
    let raw_device_path = event_sysfs.join("device");
    if !raw_device_path.exists() {
        return (String::new(), PathBuf::new());
    }
    let sysfs = std::fs::canonicalize(&raw_device_path).unwrap_or(raw_device_path);
    let dev = std::fs::read_to_string(event_sysfs.join("dev"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    (dev, sysfs)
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
            sysfs_path: PathBuf::from("/sys/devices/pci0000:00/input/input0"),
            dev: "13:64".into(),
            name: "test".into(),
            phys: "usb-phys".into(),
            properties: props.into(),
            bustype: 3,
            ev: [0, 1, 3].into_iter().collect(),
            key: key.iter().copied().collect(),
            abs: abs.iter().copied().collect(),
            properties_bits: parse_hex_bits(props),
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
        let xbox = meta_with(&[0, 1, 3, 4], &[304, 305, 307, 308], "0");
        assert!(is_accepted_capability(&xbox));
        // INPUT_PROP_ACCELEROMETER (bit 6 = 0x40) rejected even with stick and button bits.
        let motion = meta_with(&[0, 1, 2, 3, 4, 5], &[304], "40");
        assert!(!is_accepted_capability(&motion));
        // INPUT_PROP_BUTTONPAD (bit 2 = 0x4) rejected even with stick and button bits.
        let touchpad = meta_with(&[0, 1], &[304, 330], "4");
        assert!(!is_accepted_capability(&touchpad));
        // INPUT_PROP_DIRECT (bit 1 = 0x2) rejected even with stick and button bits.
        let touchscreen = meta_with(&[0, 1], &[304], "2");
        assert!(!is_accepted_capability(&touchscreen));
        let keyboard = meta_with(&[], &[30], "0");
        assert!(!is_accepted_capability(&keyboard));
        // Missing EV_ABS (bit 3) is rejected even if abs/key sets are populated.
        let mut no_ev_abs = meta_with(&[0, 1], &[304], "0");
        no_ev_abs.ev.remove(&3);
        assert!(!is_accepted_capability(&no_ev_abs));
    }

    #[test]
    fn sysfs_bitmap_layout_keeps_standard_gamepad_codes() {
        let key = parse_hex_bits("7fdb000000000000 0 0 0 0");
        assert!(key.contains(&304));
        assert!(key.contains(&318));
        assert!(!key.contains(&48), "MSB word must not smear into word 0");
        let abs = parse_hex_bits("3003f");
        assert!(abs.contains(&0));
        assert!(abs.contains(&5));
    }

    #[test]
    fn sysfs_bitmap_decodes_multi_word_over_eight_words_without_smearing() {
        // 9-word key bitmap with BTN_DPAD_UP (544 = 8*64 + 32) and BTN_SOUTH..BTN_THUMBR (304..=318).
        let dpad_9words = parse_hex_bits("100000000 0 0 0 7fdb000000000000 0 0 0 0");
        assert!(dpad_9words.contains(&544));
        assert!(dpad_9words.contains(&304));
        assert!(dpad_9words.contains(&318));
        assert!(!dpad_9words.contains(&32));

        // 12-word key bitmap with BTN_TRIGGER_HAPPY1 (704 = 11*64 + 0) and BTN_SOUTH (304 = 4*64 + 48).
        let happy_12words = parse_hex_bits("1 0 0 0 0 0 0 1000000000000 0 0 0 0");
        assert!(happy_12words.contains(&704));
        assert!(happy_12words.contains(&304));
        assert!(!happy_12words.contains(&0));
        assert!(!happy_12words.contains(&48));

        // Single-word keyboard bitmap with bits 48..=62 (KEY_B..KEY_F4) must never smear into 304..=318.
        let kbd_word0 = parse_hex_bits("7fff000000000000");
        assert!(kbd_word0.contains(&48));
        assert!(kbd_word0.contains(&62));
        assert!(
            !kbd_word0.iter().any(|&k| (304..=318).contains(&k)),
            "word 0 bits must not smear into gamepad range: {kbd_word0:?}"
        );
    }

    #[test]
    fn read_sysfs_metadata_reads_event_dev_canonical_path_and_bare_hex_bustype() {
        let root = std::env::temp_dir().join(format!("niri-xmb-sysfs-meta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let sysfs_input = root.join("class_input");
        let event_dir = sysfs_input.join("event5");
        let phys_input1 = root.join("devices/usb1/input/input11");
        let phys_input2 = root.join("devices/usb1/input/input12");

        let write_device = |dir: &Path, bustype: &str, key_bits: &str| {
            std::fs::create_dir_all(dir.join("id")).unwrap();
            std::fs::create_dir_all(dir.join("capabilities")).unwrap();
            std::fs::write(dir.join("name"), "Flydigi VADER4\n").unwrap();
            std::fs::write(dir.join("phys"), "usb-0000:00:14.0-1/input0\n").unwrap();
            std::fs::write(dir.join("properties"), "0\n").unwrap();
            std::fs::write(dir.join("id/bustype"), format!("{bustype}\n")).unwrap();
            std::fs::write(dir.join("capabilities/ev"), "b\n").unwrap();
            std::fs::write(dir.join("capabilities/key"), format!("{key_bits}\n")).unwrap();
            std::fs::write(dir.join("capabilities/abs"), "3003f\n").unwrap();
        };

        std::fs::create_dir_all(&event_dir).unwrap();
        std::fs::write(event_dir.join("dev"), "13:69\n").unwrap();
        write_device(
            &phys_input1,
            "0019",
            "1 0 0 0 0 0 0 7fdb000000000000 0 0 0 0",
        );
        std::os::unix::fs::symlink(&phys_input1, event_dir.join("device")).unwrap();

        let first = read_sysfs_metadata_from(&sysfs_input, Path::new("/dev/input/event5")).unwrap();
        assert_eq!(first.dev, "13:69");
        assert_eq!(first.bustype, 0x0019);
        assert_eq!(
            first.sysfs_path,
            std::fs::canonicalize(&phys_input1).unwrap()
        );
        assert!(is_accepted_capability(&first));

        // Replug onto the same event5 path with a new kernel input instance and bare hex bustype 001a.
        std::fs::remove_file(event_dir.join("device")).unwrap();
        write_device(&phys_input2, "001a", "7fdb000000000000 0 0 0 0");
        std::os::unix::fs::symlink(&phys_input2, event_dir.join("device")).unwrap();

        let second =
            read_sysfs_metadata_from(&sysfs_input, Path::new("/dev/input/event5")).unwrap();
        assert_eq!(second.dev, "13:69");
        assert_eq!(second.bustype, 0x001a);
        assert_eq!(
            second.sysfs_path,
            std::fs::canonicalize(&phys_input2).unwrap()
        );
        assert_ne!(
            first.sysfs_path, second.sysfs_path,
            "replugged controller on same eventN must resolve to a distinct canonical sysfs path"
        );

        let _ = std::fs::remove_dir_all(&root);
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

    #[test]
    fn fast_sysfs_probe_matches_full_metadata_acceptance() {
        let root = std::env::temp_dir().join(format!("niri-xmb-fast-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let sysfs_input = root.join("class_input");

        let mk = |event: &str,
                  name: &str,
                  phys: &str,
                  bus: &str,
                  props: &str,
                  ev: &str,
                  abs: &str,
                  key: &str| {
            let ev_dir = sysfs_input.join(event);
            let dev_dir = root.join(format!("devices/{event}"));
            std::fs::create_dir_all(dev_dir.join("id")).unwrap();
            std::fs::create_dir_all(dev_dir.join("capabilities")).unwrap();
            std::fs::create_dir_all(&ev_dir).unwrap();
            std::fs::write(ev_dir.join("dev"), "13:70\n").unwrap();
            std::fs::write(dev_dir.join("name"), format!("{name}\n")).unwrap();
            std::fs::write(dev_dir.join("phys"), format!("{phys}\n")).unwrap();
            std::fs::write(dev_dir.join("id/bustype"), format!("{bus}\n")).unwrap();
            std::fs::write(dev_dir.join("properties"), format!("{props}\n")).unwrap();
            std::fs::write(dev_dir.join("capabilities/ev"), format!("{ev}\n")).unwrap();
            std::fs::write(dev_dir.join("capabilities/abs"), format!("{abs}\n")).unwrap();
            std::fs::write(dev_dir.join("capabilities/key"), format!("{key}\n")).unwrap();
            std::os::unix::fs::symlink(&dev_dir, ev_dir.join("device")).unwrap();
        };

        // 1. Valid gamepad
        mk(
            "event1",
            "Xbox Pad",
            "usb-1",
            "0003",
            "0",
            "b",
            "3003f",
            "7fdb000000000000 0 0 0 0",
        );
        // 2. Keyboard (no EV_ABS)
        mk(
            "event2",
            "AT Keyboard",
            "isa0",
            "0011",
            "0",
            "120013",
            "0",
            "7fff000000000000",
        );
        // 3. Touchpad (INPUT_PROP_BUTTONPAD = bit 2)
        mk(
            "event3",
            "Touchpad",
            "i2c",
            "0018",
            "5",
            "b",
            "3003f",
            "7fdb000000000000 0 0 0 0",
        );
        // 4. Virtual uinput pad (bustype 0x06)
        mk(
            "event4",
            "Virtual Pad",
            "uinput",
            "0006",
            "0",
            "b",
            "3003f",
            "7fdb000000000000 0 0 0 0",
        );
        // 5. Missing sysfs node
        let missing = Path::new("/dev/input/event999");

        for event in ["event1", "event2", "event3", "event4"] {
            let p = PathBuf::from("/dev/input").join(event);
            let full = read_sysfs_metadata_from(&sysfs_input, &p).unwrap();
            let expected = is_accepted_capability(&full);
            let fast = probe_accepted_node_from(&sysfs_input, &p).unwrap();
            assert_eq!(fast.is_some(), expected, "mismatch for {event}");
        }
        assert!(probe_accepted_node_from(&sysfs_input, missing).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }
}
