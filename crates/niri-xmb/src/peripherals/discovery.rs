//! Strict per-device USB evdev discovery for the Razer Tartarus Pro (1532:0244)
//! and the Logitech B100 (046d:c077) foot pedal.
//!
//! Enumeration pre-filters by `/sys/class/input/event*/device/modalias` before
//! opening any `/dev/input/event*` node so unrelated keyboards, mice, wireless
//! receivers (such as Logitech `046d:c547`), and sleeping devices are never
//! opened or touched.

use anyhow::{Result, bail};
use evdev::{Device, EventType, KeyCode};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const BUS_USB: u16 = 0x0003;
pub const BUS_VIRTUAL: u16 = 0x0006;

pub const RAZER_VID: u16 = 0x1532;
pub const TARTARUS_PRO_PID: u16 = 0x0244;

pub const LOGITECH_VID: u16 = 0x046D;
pub const LOGITECH_B100_PID: u16 = 0xC077;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvdevDeviceInfo {
    pub path: String,
    pub real_path: String,
    pub bustype: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
    pub name: String,
    pub phys: String,
    pub has_key: bool,
    pub has_rel: bool,
    pub has_mouse_buttons: bool,
}

/// Strictly match physical USB Razer Tartarus Pro (1532:0244) key/rel nodes only.
pub fn is_tartarus_pro_input(info: &EvdevDeviceInfo) -> bool {
    info.bustype == BUS_USB
        && info.vendor == RAZER_VID
        && info.product == TARTARUS_PRO_PID
        && (info.has_key || info.has_rel)
}

/// Strictly match physical USB Logitech B100 (046d:c077) mouse button nodes only.
///
/// Explicitly excludes Logitech wireless receivers (`046d:c547`, `046d:409f`),
/// keyboards, virtual uinput sinks, and all other mice.
pub fn is_b100_pedal_input(info: &EvdevDeviceInfo) -> bool {
    info.bustype == BUS_USB
        && info.vendor == LOGITECH_VID
        && info.product == LOGITECH_B100_PID
        && info.has_key
        && info.has_mouse_buttons
}

fn usb_root_of(phys: &str) -> &str {
    phys.split_once("/input").map_or(phys, |(root, _)| root)
}

fn filter_single_usb_unit(
    devices: &[EvdevDeviceInfo],
    predicate: impl Fn(&EvdevDeviceInfo) -> bool,
    unit_label: &str,
) -> Result<Vec<EvdevDeviceInfo>> {
    let mut seen_real = BTreeSet::new();
    let mut matched = Vec::new();
    for dev in devices {
        if !predicate(dev) {
            continue;
        }
        if !seen_real.insert(dev.real_path.clone()) {
            continue;
        }
        matched.push(dev.clone());
    }
    let usb_roots: BTreeSet<&str> = matched
        .iter()
        .filter(|d| !d.phys.is_empty())
        .map(|d| usb_root_of(&d.phys))
        .collect();
    if usb_roots.len() > 1 {
        let roots: Vec<&str> = usb_roots.into_iter().collect();
        bail!(
            "Multiple {unit_label} units detected ({}); connect one unit.",
            roots.join(", ")
        );
    }
    matched.sort_by(|a, b| a.real_path.cmp(&b.real_path));
    Ok(matched)
}

/// Deduplicate by canonical path and enforce single physical Tartarus Pro unit safety.
pub fn filter_tartarus_pro_devices(devices: &[EvdevDeviceInfo]) -> Result<Vec<EvdevDeviceInfo>> {
    filter_single_usb_unit(devices, is_tartarus_pro_input, "Tartarus Pro")
}

/// Deduplicate by canonical path and enforce single physical Logitech B100 unit safety.
pub fn filter_b100_pedal_devices(devices: &[EvdevDeviceInfo]) -> Result<Vec<EvdevDeviceInfo>> {
    filter_single_usb_unit(devices, is_b100_pedal_input, "Logitech B100")
}

/// Probe one `/dev/input/event*` node via `evdev::Device::open` (read-only).
pub fn probe_evdev_device(path: &Path) -> Option<EvdevDeviceInfo> {
    let device = Device::open(path).ok()?;
    let id = device.input_id();
    let evs = device.supported_events();
    let has_key = evs.contains(EventType::KEY);
    let has_rel = evs.contains(EventType::RELATIVE);
    let has_mouse_buttons = device.supported_keys().is_some_and(|keys| {
        keys.contains(KeyCode::BTN_LEFT)
            || keys.contains(KeyCode::BTN_RIGHT)
            || keys.contains(KeyCode::BTN_MIDDLE)
    });
    let real_path = std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned();
    Some(EvdevDeviceInfo {
        path: path.to_string_lossy().into_owned(),
        real_path,
        bustype: id.bus_type().0,
        vendor: id.vendor(),
        product: id.product(),
        version: id.version(),
        name: device.name().unwrap_or("").trim().to_string(),
        phys: device.physical_path().unwrap_or("").trim().to_string(),
        has_key,
        has_rel,
        has_mouse_buttons,
    })
}

fn find_by_usb_modalias(
    sysfs_root: &Path,
    dev_input_root: &Path,
    vid: u16,
    pid: u16,
) -> Vec<EvdevDeviceInfo> {
    let prefix = format!("input:b{BUS_USB:04X}v{vid:04X}p{pid:04X}e");
    let Ok(entries) = std::fs::read_dir(sysfs_root) else {
        return Vec::new();
    };
    let mut probed = Vec::new();
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let Some(name_str) = fname.to_str() else {
            continue;
        };
        if !name_str.starts_with("event") {
            continue;
        }
        let modalias_path = entry.path().join("device/modalias");
        let Ok(modalias) = std::fs::read_to_string(&modalias_path) else {
            continue;
        };
        if !modalias.starts_with(&prefix) {
            continue;
        }
        let dev_path = dev_input_root.join(name_str);
        if let Some(info) = probe_evdev_device(&dev_path) {
            probed.push(info);
        }
    }
    probed
}

/// Find the connected physical Razer Tartarus Pro (1532:0244) evdev nodes.
pub fn find_tartarus_pro_devices() -> Result<Vec<EvdevDeviceInfo>> {
    let probed = find_by_usb_modalias(
        Path::new("/sys/class/input"),
        Path::new("/dev/input"),
        RAZER_VID,
        TARTARUS_PRO_PID,
    );
    filter_tartarus_pro_devices(&probed)
}

/// Find the connected physical Logitech B100 (046d:c077) foot pedal evdev nodes.
pub fn find_b100_pedal_devices() -> Result<Vec<EvdevDeviceInfo>> {
    let probed = find_by_usb_modalias(
        Path::new("/sys/class/input"),
        Path::new("/dev/input"),
        LOGITECH_VID,
        LOGITECH_B100_PID,
    );
    filter_b100_pedal_devices(&probed)
}

/// Check sysfs modalias presence only (never opens `/dev/input/event*`).
pub fn sysfs_usb_input_present(sysfs_root: &Path, vid: u16, pid: u16) -> Vec<PathBuf> {
    let prefix = format!("input:b{BUS_USB:04X}v{vid:04X}p{pid:04X}e");
    let Ok(entries) = std::fs::read_dir(sysfs_root) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let Some(name_str) = fname.to_str() else {
            continue;
        };
        if !name_str.starts_with("event") {
            continue;
        }
        let Ok(modalias) = std::fs::read_to_string(entry.path().join("device/modalias")) else {
            continue;
        };
        if modalias.starts_with(&prefix) {
            found.push(PathBuf::from("/dev/input").join(name_str));
        }
    }
    found.sort();
    found
}
