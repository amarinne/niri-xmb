//! Automatic gamepad discovery from `/dev/input` and sysfs metadata.

use super::status::GamepadDiscoveryError;
use anyhow::Result;
use evdev::Device;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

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
        let candidates: Vec<DeviceCandidate> = configured
            .iter()
            .map(|p| {
                let path = PathBuf::from(p.trim());
                DeviceCandidate {
                    node: NodeId {
                        path: path.clone(),
                        dev: String::new(),
                        sysfs: PathBuf::new(),
                    },
                    display_path: path,
                }
            })
            .collect();
        return DiscoverySnapshot {
            candidates,
            rejected: 0,
            errors: Vec::new(),
            scan_ms: 0,
        };
    }
    discover_automatic()
}

pub(super) fn hotplug_diff<T: Clone + Eq + std::hash::Hash>(
    desired: &[T],
    active: &HashSet<T>,
) -> (Vec<T>, Vec<T>) {
    let desired_set: HashSet<&T> = desired.iter().collect();
    let start = desired
        .iter()
        .filter(|item| !active.contains(*item))
        .cloned()
        .collect();
    let stop = active
        .iter()
        .filter(|item| !desired_set.contains(item))
        .cloned()
        .collect();
    (start, stop)
}

pub(super) fn device_axis_ranges(device: &Device) -> HashMap<u16, (i32, i32)> {
    device
        .get_absinfo()
        .ok()
        .into_iter()
        .flatten()
        .map(|(code, info)| (code.0, (info.minimum(), info.maximum())))
        .collect()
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
    fn hotplug_diff_starts_new_and_stops_removed_devices() {
        let a = PathBuf::from("/dev/input/by-id/a-event-joystick");
        let b = PathBuf::from("/dev/input/by-id/b-event-joystick");
        let c = PathBuf::from("/dev/input/by-id/c-event-joystick");

        let (start, stop) = hotplug_diff(
            &[a.clone(), b.clone()],
            &HashSet::from([b.clone(), c.clone()]),
        );
        assert_eq!(start, vec![a.clone()]);
        assert_eq!(stop, vec![c]);

        let (start, stop) = hotplug_diff(std::slice::from_ref(&a), &HashSet::from([a.clone()]));
        assert!(start.is_empty());
        assert!(stop.is_empty());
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
}
