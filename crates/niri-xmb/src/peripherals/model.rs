//! Layout metadata, binding grammar, formatting, and atomic JSON storage for
//! the 28-control Razer Tartarus Pro and 3-switch Logitech B100 foot pedal.

use anyhow::{Context, Result, bail};
use evdev::{EventType, KeyCode, RelativeAxisCode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr;

pub const CANVAS_WIDTH: u32 = 620;
pub const CANVAS_HEIGHT: u32 = 710;

pub const EV_SYN: u16 = EventType::SYNCHRONIZATION.0;
pub const EV_KEY: u16 = EventType::KEY.0;
pub const EV_REL: u16 = EventType::RELATIVE.0;
pub const SYN_REPORT: u16 = 0;

pub const REL_X: u16 = RelativeAxisCode::REL_X.0;
pub const REL_Y: u16 = RelativeAxisCode::REL_Y.0;
pub const REL_HWHEEL: u16 = RelativeAxisCode::REL_HWHEEL.0;
pub const REL_WHEEL: u16 = RelativeAxisCode::REL_WHEEL.0;
pub const REL_WHEEL_HI_RES: u16 = RelativeAxisCode::REL_WHEEL_HI_RES.0;
pub const REL_HWHEEL_HI_RES: u16 = RelativeAxisCode::REL_HWHEEL_HI_RES.0;

pub const BTN_MOUSE_MIN: u16 = KeyCode::BTN_LEFT.0; // 0x110 (272)
pub const BTN_MOUSE_MAX: u16 = KeyCode::BTN_TASK.0; // 0x117 (279)

pub const MOUSE_BUTTON_CODES: [u16; 5] = [
    KeyCode::BTN_LEFT.0,
    KeyCode::BTN_RIGHT.0,
    KeyCode::BTN_MIDDLE.0,
    KeyCode::BTN_SIDE.0,
    KeyCode::BTN_EXTRA.0,
];

pub const MOUSE_REL_CODES: [u16; 6] = [
    REL_X,
    REL_Y,
    REL_HWHEEL,
    REL_WHEEL,
    REL_WHEEL_HI_RES,
    REL_HWHEEL_HI_RES,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlGroup {
    Key,
    Wheel,
    Thumb,
    Pad,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlSpec {
    pub name: &'static str,
    pub display_name: &'static str,
    pub x: f32,
    pub y: f32,
    pub group: ControlGroup,
    pub badge_w: f32,
    pub badge_h: f32,
    pub badge_dy: f32,
    pub ring_r: f32,
    pub prefix: &'static str,
    pub studio_prefix: &'static str,
    pub factory_default: &'static str,
}

const fn key_spec(
    name: &'static str,
    x: f32,
    y: f32,
    factory_default: &'static str,
) -> ControlSpec {
    ControlSpec {
        name,
        display_name: name,
        x,
        y,
        group: ControlGroup::Key,
        badge_w: 62.0,
        badge_h: 26.0,
        badge_dy: 15.0,
        ring_r: 33.0,
        prefix: "",
        studio_prefix: "",
        factory_default,
    }
}

/// All 28 physical controls of the Razer Tartarus Pro in 620x710 photo space.
pub const TARTARUS_CONTROLS: [ControlSpec; 28] = [
    // Row 1 (01-05)
    key_spec("01", 91.0, 142.0, "1"),
    key_spec("02", 160.0, 119.0, "2"),
    key_spec("03", 236.0, 110.0, "3"),
    key_spec("04", 312.0, 105.0, "4"),
    key_spec("05", 393.0, 101.0, "5"),
    // Row 2 (06-10)
    key_spec("06", 100.0, 213.0, "TAB"),
    key_spec("07", 170.0, 188.0, "Q"),
    key_spec("08", 244.0, 179.0, "W"),
    key_spec("09", 318.0, 174.0, "E"),
    key_spec("10", 394.0, 173.0, "R"),
    // Row 3 (11-15)
    key_spec("11", 110.0, 283.0, "CAPSLOCK"),
    key_spec("12", 179.0, 258.0, "A"),
    key_spec("13", 251.0, 249.0, "S"),
    key_spec("14", 322.0, 244.0, "D"),
    key_spec("15", 394.0, 243.0, "F"),
    // Row 4 (16-19)
    key_spec("16", 118.0, 354.0, "LEFTSHIFT"),
    key_spec("17", 186.0, 329.0, "Z"),
    key_spec("18", 255.0, 320.0, "X"),
    key_spec("19", 325.0, 315.0, "C"),
    // Thumb paddle (20)
    ControlSpec {
        name: "20",
        display_name: "20",
        x: 526.0,
        y: 558.0,
        group: ControlGroup::Key,
        badge_w: 70.0,
        badge_h: 27.0,
        badge_dy: 25.0,
        ring_r: 36.0,
        prefix: "",
        studio_prefix: "",
        factory_default: "SPACE",
    },
    // Scroll wheel (top / middle / bottom)
    ControlSpec {
        name: "Wheel \u{2191}",
        display_name: "Wheel Up",
        x: 403.0,
        y: 313.0,
        group: ControlGroup::Wheel,
        badge_w: 56.0,
        badge_h: 22.0,
        badge_dy: 0.0,
        ring_r: 20.0,
        prefix: "\u{2191}",
        studio_prefix: "U:",
        factory_default: "Scroll \u{2191}",
    },
    ControlSpec {
        name: "Wheel click",
        display_name: "Wheel Click",
        x: 401.0,
        y: 348.0,
        group: ControlGroup::Wheel,
        badge_w: 58.0,
        badge_h: 22.0,
        badge_dy: 0.0,
        ring_r: 20.0,
        prefix: "\u{25cf}",
        studio_prefix: "*",
        factory_default: "BTN MIDDLE",
    },
    ControlSpec {
        name: "Wheel \u{2193}",
        display_name: "Wheel Down",
        x: 399.0,
        y: 383.0,
        group: ControlGroup::Wheel,
        badge_w: 56.0,
        badge_h: 22.0,
        badge_dy: 0.0,
        ring_r: 20.0,
        prefix: "\u{2193}",
        studio_prefix: "D:",
        factory_default: "Scroll \u{2193}",
    },
    // Thumb oval button above D-pad
    ControlSpec {
        name: "Thumb",
        display_name: "Thumb",
        x: 499.0,
        y: 387.0,
        group: ControlGroup::Thumb,
        badge_w: 64.0,
        badge_h: 24.0,
        badge_dy: 0.0,
        ring_r: 24.0,
        prefix: "",
        studio_prefix: "",
        factory_default: "LEFTALT",
    },
    // 4-way D-pad
    ControlSpec {
        name: "Pad \u{2191}",
        display_name: "Pad Up",
        x: 545.0,
        y: 417.0,
        group: ControlGroup::Pad,
        badge_w: 48.0,
        badge_h: 22.0,
        badge_dy: 0.0,
        ring_r: 19.0,
        prefix: "\u{2191}",
        studio_prefix: "U:",
        factory_default: "UP",
    },
    ControlSpec {
        name: "Pad \u{2192}",
        display_name: "Pad Right",
        x: 583.0,
        y: 452.0,
        group: ControlGroup::Pad,
        badge_w: 48.0,
        badge_h: 22.0,
        badge_dy: 0.0,
        ring_r: 19.0,
        prefix: "\u{2192}",
        studio_prefix: "R:",
        factory_default: "RIGHT",
    },
    ControlSpec {
        name: "Pad \u{2193}",
        display_name: "Pad Down",
        x: 545.0,
        y: 487.0,
        group: ControlGroup::Pad,
        badge_w: 48.0,
        badge_h: 22.0,
        badge_dy: 0.0,
        ring_r: 19.0,
        prefix: "\u{2193}",
        studio_prefix: "D:",
        factory_default: "DOWN",
    },
    ControlSpec {
        name: "Pad \u{2190}",
        display_name: "Pad Left",
        x: 507.0,
        y: 452.0,
        group: ControlGroup::Pad,
        badge_w: 48.0,
        badge_h: 22.0,
        badge_dy: 0.0,
        ring_r: 19.0,
        prefix: "\u{2190}",
        studio_prefix: "L:",
        factory_default: "LEFT",
    },
];

/// Physical switch channels wired into a Logitech B100 (046d:c077) PCB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PedalSwitchSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub switch_hint: &'static str,
    pub evdev_code: u16,
    pub default_binding: &'static str,
}

pub const PEDAL_SWITCHES: [PedalSwitchSpec; 3] = [
    PedalSwitchSpec {
        id: "pedal_1",
        label: "Pedal 1",
        switch_hint: "LMB",
        evdev_code: KeyCode::BTN_LEFT.0,
        default_binding: "MIC PTT",
    },
    PedalSwitchSpec {
        id: "pedal_2",
        label: "Pedal 2",
        switch_hint: "RMB",
        evdev_code: KeyCode::BTN_RIGHT.0,
        default_binding: "NONE",
    },
    PedalSwitchSpec {
        id: "pedal_3",
        label: "Pedal 3",
        switch_hint: "MMB",
        evdev_code: KeyCode::BTN_MIDDLE.0,
        default_binding: "NONE",
    },
];

pub fn control_by_name(name: &str) -> Option<&'static ControlSpec> {
    TARTARUS_CONTROLS.iter().find(|c| c.name == name)
}

/// Return `[up, right, down, left]` D-pad control specs without requiring
/// directional Unicode literals in callers.
pub fn dpad_controls() -> [&'static ControlSpec; 4] {
    [
        &TARTARUS_CONTROLS[24],
        &TARTARUS_CONTROLS[25],
        &TARTARUS_CONTROLS[26],
        &TARTARUS_CONTROLS[27],
    ]
}

pub fn factory_default(name: &str) -> Option<&'static str> {
    control_by_name(name).map(|c| c.factory_default)
}

pub fn factory_defaults_map() -> BTreeMap<String, String> {
    TARTARUS_CONTROLS
        .iter()
        .map(|c| (c.name.to_string(), c.factory_default.to_string()))
        .collect()
}

pub fn pedal_switch_by_id(id: &str) -> Option<&'static PedalSwitchSpec> {
    PEDAL_SWITCHES.iter().find(|s| s.id == id)
}

pub fn resolve_pedal_switch(query: &str) -> Result<&'static PedalSwitchSpec> {
    let q = query.trim();
    if let Some(spec) = pedal_switch_by_id(q) {
        return Ok(spec);
    }
    let low: String = q
        .to_lowercase()
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match low.as_str() {
        "1" | "pedal 1" | "pedal1" | "left" | "lmb" | "btn left" => Ok(&PEDAL_SWITCHES[0]),
        "2" | "pedal 2" | "pedal2" | "right" | "rmb" | "btn right" => Ok(&PEDAL_SWITCHES[1]),
        "3" | "pedal 3" | "pedal3" | "middle" | "mid" | "mmb" | "btn middle" => {
            Ok(&PEDAL_SWITCHES[2])
        }
        _ => bail!("unknown B100 foot pedal switch: {query:?}"),
    }
}

/// Accept exact Tartarus Pro control names or forgiving aliases (`1`, `wheel_up`, `dpad right`, `mode`).
pub fn resolve_control_name(query: &str) -> Result<&'static str> {
    let q = query.trim();
    if let Some(spec) = control_by_name(q) {
        return Ok(spec.name);
    }
    if !q.is_empty()
        && q.chars().all(|c| c.is_ascii_digit())
        && let Ok(num) = q.parse::<u32>()
    {
        let padded = format!("{num:02}");
        if let Some(spec) = control_by_name(&padded) {
            return Ok(spec.name);
        }
    }
    let low: String = q
        .to_lowercase()
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let resolved = match low.as_str() {
        "wheel up" | "wheel \u{2191}" => "Wheel \u{2191}",
        "wheel click" | "wheel mid" | "wheel middle" => "Wheel click",
        "wheel down" | "wheel \u{2193}" => "Wheel \u{2193}",
        "thumb" | "mode" => "Thumb",
        "pad up" | "pad \u{2191}" | "dpad up" => "Pad \u{2191}",
        "pad right" | "pad \u{2192}" | "dpad right" => "Pad \u{2192}",
        "pad down" | "pad \u{2193}" | "dpad down" => "Pad \u{2193}",
        "pad left" | "pad \u{2190}" | "dpad left" => "Pad \u{2190}",
        _ => bail!("unknown Tartarus Pro control: {query:?}"),
    };
    Ok(resolved)
}

/// Return the physical Tartarus Pro control at 620x710 photo coordinates `(x, y)`.
pub fn hit_test_control(x: f32, y: f32) -> Option<&'static str> {
    let mut best: Option<(&'static str, f32)> = None;
    for c in &TARTARUS_CONTROLS {
        let cx = c.x;
        let cy = c.y + c.badge_dy;
        let hw = c.badge_w * 0.5 + 6.0;
        let hh = c.badge_h * 0.5 + 6.0;
        if (x - cx).abs() <= hw && (y - cy).abs() <= hh {
            let d = (x - cx).powi(2) + (y - cy).powi(2);
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((c.name, d));
            }
        }
    }
    if let Some((name, _)) = best {
        return Some(name);
    }
    for c in &TARTARUS_CONTROLS {
        if c.group == ControlGroup::Key {
            let d2 = (x - c.x).powi(2) + (y - c.y).powi(2);
            let r = c.ring_r + 4.0;
            if d2 <= r * r && best.is_none_or(|(_, bd)| d2 < bd) {
                best = Some((c.name, d2));
            }
        }
    }
    best.map(|(name, _)| name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicMode {
    ToggleMute,
    PushToTalk,
    PushToMute,
}

impl MicMode {
    pub const fn canonical(self) -> &'static str {
        match self {
            Self::ToggleMute => "MIC MUTE",
            Self::PushToTalk => "MIC PTT",
            Self::PushToMute => "MIC PTM",
        }
    }

    pub const fn readable(self) -> &'static str {
        match self {
            Self::ToggleMute => "Mic Mute Toggle",
            Self::PushToTalk => "Mic Push-to-Talk",
            Self::PushToMute => "Mic Push-to-Mute",
        }
    }

    pub const fn badge(self) -> &'static str {
        match self {
            Self::ToggleMute => "MicMute",
            Self::PushToTalk => "MicPTT",
            Self::PushToMute => "MicPTM",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionKind {
    None,
    Key,
    Combo,
    Mouse,
    Scroll,
    Mic(MicMode),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionSpec {
    pub kind: ActionKind,
    pub codes: Vec<u16>,
    pub rel_code: u16,
    pub rel_dir: i32,
    pub canonical: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Trigger {
    Key(u16),
    Rel { code: u16, dir: i32 },
}

const MODIFIER_ORDER: [u16; 8] = [
    KeyCode::KEY_LEFTCTRL.0,
    KeyCode::KEY_RIGHTCTRL.0,
    KeyCode::KEY_LEFTSHIFT.0,
    KeyCode::KEY_RIGHTSHIFT.0,
    KeyCode::KEY_LEFTALT.0,
    KeyCode::KEY_RIGHTALT.0,
    KeyCode::KEY_LEFTMETA.0,
    KeyCode::KEY_RIGHTMETA.0,
];

fn modifier_rank(code: u16) -> Option<usize> {
    MODIFIER_ORDER.iter().position(|&c| c == code)
}

/// Convert a Linux evdev key/button code to the canonical token stored in
/// `keys.json` / `bindings.json` (e.g. `KEY_W` -> `"W"`, `BTN_MIDDLE` -> `"BTN MIDDLE"`).
pub fn code_to_name(code: u16) -> String {
    // Prefer canonical primary names for overlapping evdev constants.
    match code {
        x if x == KeyCode::BTN_LEFT.0 => return "BTN LEFT".to_string(),
        x if x == KeyCode::BTN_RIGHT.0 => return "BTN RIGHT".to_string(),
        x if x == KeyCode::BTN_MIDDLE.0 => return "BTN MIDDLE".to_string(),
        x if x == KeyCode::BTN_SIDE.0 => return "BTN SIDE".to_string(),
        x if x == KeyCode::BTN_EXTRA.0 => return "BTN EXTRA".to_string(),
        x if x == KeyCode::KEY_MUTE.0 => return "MUTE".to_string(),
        x if x == KeyCode::KEY_VOLUMEDOWN.0 => return "VOLUMEDOWN".to_string(),
        x if x == KeyCode::KEY_VOLUMEUP.0 => return "VOLUMEUP".to_string(),
        x if x == KeyCode::KEY_PLAYPAUSE.0 => return "PLAYPAUSE".to_string(),
        x if x == KeyCode::KEY_NEXTSONG.0 => return "NEXTSONG".to_string(),
        x if x == KeyCode::KEY_PREVIOUSSONG.0 => return "PREVIOUSSONG".to_string(),
        _ => {}
    }
    let raw = format!("{:?}", KeyCode(code));
    if let Some(rest) = raw.strip_prefix("KEY_") {
        rest.replace('_', " ")
    } else if raw.starts_with("BTN_") {
        raw.replace('_', " ")
    } else {
        code.to_string()
    }
}

fn lookup_alias(token: &str) -> &str {
    match token {
        "CTRL" | "CONTROL" | "LCTRL" => "LEFTCTRL",
        "RCTRL" => "RIGHTCTRL",
        "SHIFT" | "LSHIFT" => "LEFTSHIFT",
        "RSHIFT" => "RIGHTSHIFT",
        "ALT" | "LALT" => "LEFTALT",
        "RALT" | "ALTGR" => "RIGHTALT",
        "SUPER" | "META" | "WIN" | "CMD" | "LMETA" => "LEFTMETA",
        "RMETA" => "RIGHTMETA",
        "ESCAPE" => "ESC",
        "RETURN" | "RET" => "ENTER",
        "BS" => "BACKSPACE",
        "DEL" => "DELETE",
        "INS" => "INSERT",
        "PGUP" | "PRIOR" => "PAGEUP",
        "PGDN" | "NEXT" => "PAGEDOWN",
        "CAPS" | "CAPS LOCK" => "CAPSLOCK",
        "NUM LOCK" => "NUMLOCK",
        "SCROLL LOCK" => "SCROLLLOCK",
        "PRTSC" | "PRINTSCREEN" => "SYSRQ",
        "PLUS" | "+" | "=" => "EQUAL",
        "-" => "MINUS",
        "[" => "LEFTBRACE",
        "]" => "RIGHTBRACE",
        ";" => "SEMICOLON",
        "'" => "APOSTROPHE",
        "`" => "GRAVE",
        "\\" => "BACKSLASH",
        "," => "COMMA",
        "." => "DOT",
        "/" => "SLASH",
        "SPACEBAR" => "SPACE",
        "VOL+" | "VOLUP" => "VOLUMEUP",
        "VOL-" | "VOLDOWN" => "VOLUMEDOWN",
        "PLAY" | "MEDIA PLAY" => "PLAYPAUSE",
        "MEDIA NEXT" => "NEXTSONG",
        "MEDIA PREV" => "PREVIOUSSONG",
        "LEFT CLICK" | "LEFTCLICK" | "LMB" | "MOUSE1" => "BTN LEFT",
        "RIGHT CLICK" | "RIGHTCLICK" | "RMB" | "MOUSE2" => "BTN RIGHT",
        "MIDDLE" | "MIDDLE CLICK" | "MMB" | "MOUSE3" => "BTN MIDDLE",
        "SIDE" | "BACK" | "MOUSE BACK" | "MOUSE4" => "BTN SIDE",
        "EXTRA" | "FORWARD" | "MOUSE FWD" | "MOUSE FORWARD" | "MOUSE5" => "BTN EXTRA",
        other => other,
    }
}

fn lookup_scroll(token: &str) -> Option<(&'static str, u16, i32)> {
    match token {
        "SCROLL \u{2191}" | "SCROLL UP" | "WHEEL \u{2191}" | "WHEEL UP" | "WHEELUP"
        | "SCROLLUP" => Some(("Scroll \u{2191}", REL_WHEEL, 1)),
        "SCROLL \u{2193}" | "SCROLL DOWN" | "WHEEL \u{2193}" | "WHEEL DOWN" | "WHEELDOWN"
        | "SCROLLDOWN" => Some(("Scroll \u{2193}", REL_WHEEL, -1)),
        "SCROLL \u{2192}" | "SCROLL RIGHT" | "WHEEL \u{2192}" | "WHEEL RIGHT" => {
            Some(("Scroll \u{2192}", REL_HWHEEL, 1))
        }
        "SCROLL \u{2190}" | "SCROLL LEFT" | "WHEEL \u{2190}" | "WHEEL LEFT" => {
            Some(("Scroll \u{2190}", REL_HWHEEL, -1))
        }
        _ => None,
    }
}

fn lookup_mic(token: &str) -> Option<MicMode> {
    match token {
        "MIC MUTE" | "MIC-MUTE" | "MIC_MUTE" | "MIC.MUTE" | "MIC.MUTE-TOGGLE"
        | "MIC MUTE TOGGLE" => Some(MicMode::ToggleMute),
        "MIC PTT" | "MIC-PTT" | "MIC_PTT" | "MIC.PTT" | "MIC.PUSH-TO-TALK" | "PUSH-TO-TALK"
        | "PUSH TO TALK" | "PTT" => Some(MicMode::PushToTalk),
        "MIC PTM" | "MIC-PTM" | "MIC_PTM" | "MIC.PTM" | "MIC.PUSH-TO-MUTE" | "PUSH-TO-MUTE"
        | "PUSH TO MUTE" | "PTM" => Some(MicMode::PushToMute),
        _ => None,
    }
}

fn name_to_code(mapped: &str) -> Option<u16> {
    let underscored = mapped.replace(' ', "_");
    if let Ok(code) = KeyCode::from_str(&underscored) {
        return Some(code.0);
    }
    if !underscored.starts_with("KEY_") && !underscored.starts_with("BTN_") {
        let with_key = format!("KEY_{underscored}");
        if let Ok(code) = KeyCode::from_str(&with_key) {
            return Some(code.0);
        }
    }
    None
}

/// Parse a user-entered or stored binding string into a validated `ActionSpec`.
pub fn parse_binding(text: &str) -> Result<ActionSpec> {
    let raw = text.trim();
    if raw.is_empty() {
        bail!("Binding cannot be empty");
    }
    let upper: String = raw
        .to_uppercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if matches!(
        upper.as_str(),
        "NONE" | "DISABLE" | "DISABLED" | "OFF" | "UNBOUND"
    ) {
        return Ok(ActionSpec {
            kind: ActionKind::None,
            codes: Vec::new(),
            rel_code: 0,
            rel_dir: 0,
            canonical: "NONE".to_string(),
        });
    }
    if let Some((canon, rel_code, rel_dir)) = lookup_scroll(&upper) {
        return Ok(ActionSpec {
            kind: ActionKind::Scroll,
            codes: Vec::new(),
            rel_code,
            rel_dir,
            canonical: canon.to_string(),
        });
    }
    if let Some(mic) = lookup_mic(&upper) {
        return Ok(ActionSpec {
            kind: ActionKind::Mic(mic),
            codes: Vec::new(),
            rel_code: 0,
            rel_dir: 0,
            canonical: mic.canonical().to_string(),
        });
    }

    // Check single-token aliases containing '+' (e.g. "VOL+", "+") before splitting combos.
    let parts: Vec<&str> = if lookup_alias(&upper) != upper.as_str() {
        vec![upper.as_str()]
    } else {
        raw.split('+')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    };
    if parts.is_empty() {
        bail!("Invalid binding: {text:?}");
    }

    let mut codes = Vec::new();
    let mut canon_parts = Vec::new();
    for part in &parts {
        let p_up: String = part
            .to_uppercase()
            .replace('_', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if let Some((canon, rel_code, rel_dir)) = lookup_scroll(&p_up) {
            if parts.len() > 1 {
                bail!("Scroll actions cannot be combined with '+'");
            }
            return Ok(ActionSpec {
                kind: ActionKind::Scroll,
                codes: Vec::new(),
                rel_code,
                rel_dir,
                canonical: canon.to_string(),
            });
        }
        if lookup_mic(&p_up).is_some() && parts.len() > 1 {
            bail!("Mic actions cannot be combined with '+'");
        }
        let mapped = lookup_alias(&p_up);
        let code =
            name_to_code(mapped).with_context(|| format!("Unknown key or button: {part:?}"))?;
        if !codes.contains(&code) {
            codes.push(code);
            canon_parts.push(code_to_name(code));
        }
    }

    let mut mods: Vec<(u16, String)> = codes
        .iter()
        .copied()
        .zip(canon_parts.iter().cloned())
        .filter(|(c, _)| modifier_rank(*c).is_some())
        .collect();
    mods.sort_by_key(|(c, _)| modifier_rank(*c).unwrap_or(usize::MAX));
    let non_mods: Vec<(u16, String)> = codes
        .into_iter()
        .zip(canon_parts)
        .filter(|(c, _)| modifier_rank(*c).is_none())
        .collect();
    mods.extend(non_mods);

    let ordered_codes: Vec<u16> = mods.iter().map(|(c, _)| *c).collect();
    let canonical = mods
        .iter()
        .map(|(_, n)| n.as_str())
        .collect::<Vec<_>>()
        .join(" + ");

    let kind = if ordered_codes.len() == 1 {
        let c0 = ordered_codes[0];
        if (BTN_MOUSE_MIN..=BTN_MOUSE_MAX).contains(&c0) {
            ActionKind::Mouse
        } else {
            ActionKind::Key
        }
    } else {
        ActionKind::Combo
    };
    Ok(ActionSpec {
        kind,
        codes: ordered_codes,
        rel_code: 0,
        rel_dir: 0,
        canonical,
    })
}

/// Decode a raw evdev event to the canonical token matching `keys.json`.
pub fn decode_input_event(ev_type: u16, code: u16, value: i32) -> Option<String> {
    if ev_type == EV_KEY && value == 1 {
        return Some(code_to_name(code));
    }
    if ev_type == EV_REL && value != 0 {
        if code == REL_WHEEL {
            return Some(if value > 0 {
                "Scroll \u{2191}".to_string()
            } else {
                "Scroll \u{2193}".to_string()
            });
        }
        if code == REL_HWHEEL {
            return Some(if value > 0 {
                "Scroll \u{2192}".to_string()
            } else {
                "Scroll \u{2190}".to_string()
            });
        }
    }
    None
}

/// Convert a hardware baseline token (e.g. `"W"`, `"BTN MIDDLE"`, `"Scroll ↑"`)
/// into a runtime trigger.
pub fn hardware_token_to_trigger(token: &str) -> Option<Trigger> {
    let act = parse_binding(token).ok()?;
    match act.kind {
        ActionKind::Key | ActionKind::Mouse if act.codes.len() == 1 => {
            Some(Trigger::Key(act.codes[0]))
        }
        ActionKind::Scroll => Some(Trigger::Rel {
            code: act.rel_code,
            dir: act.rel_dir,
        }),
        _ => None,
    }
}

fn friendly_short(token: &str, ascii_arrows: bool) -> Option<&'static str> {
    match token {
        "LEFTCTRL" => Some("Ctrl"),
        "RIGHTCTRL" => Some("RCtrl"),
        "LEFTSHIFT" => Some("Shift"),
        "RIGHTSHIFT" => Some("RShift"),
        "LEFTALT" => Some("Alt"),
        "RIGHTALT" => Some("RAlt"),
        "LEFTMETA" => Some("Super"),
        "RIGHTMETA" => Some("RSuper"),
        "CAPSLOCK" => Some("Caps"),
        "NUMLOCK" => Some("NumLk"),
        "SCROLLLOCK" => Some("ScrLk"),
        "BACKSPACE" => Some("Bksp"),
        "DELETE" => Some("Del"),
        "INSERT" => Some("Ins"),
        "PAGEUP" => Some("PgUp"),
        "PAGEDOWN" => Some("PgDn"),
        "SPACE" => Some("Space"),
        "TAB" => Some("Tab"),
        "ENTER" => Some("Enter"),
        "ESC" => Some("Esc"),
        "UP" => Some(if ascii_arrows { "Up" } else { "\u{2191}" }),
        "DOWN" => Some(if ascii_arrows { "Dn" } else { "\u{2193}" }),
        "LEFT" => Some(if ascii_arrows { "Lt" } else { "\u{2190}" }),
        "RIGHT" => Some(if ascii_arrows { "Rt" } else { "\u{2192}" }),
        "BTN LEFT" => Some("LMB"),
        "BTN RIGHT" => Some("RMB"),
        "BTN MIDDLE" => Some("Mid"),
        "BTN SIDE" => Some("Back"),
        "BTN EXTRA" => Some("Fwd"),
        "VOLUMEUP" => Some("Vol+"),
        "VOLUMEDOWN" => Some("Vol-"),
        "MUTE" => Some("Mute"),
        "PLAYPAUSE" => Some("Play"),
        "NEXTSONG" => Some("Next"),
        "PREVIOUSSONG" => Some("Prev"),
        "Scroll \u{2191}" => Some(if ascii_arrows { "WhlU" } else { "Whl\u{2191}" }),
        "Scroll \u{2193}" => Some(if ascii_arrows { "WhlD" } else { "Whl\u{2193}" }),
        "Scroll \u{2192}" => Some(if ascii_arrows { "WhlR" } else { "Whl\u{2192}" }),
        "Scroll \u{2190}" => Some(if ascii_arrows { "WhlL" } else { "Whl\u{2190}" }),
        "MIC MUTE" => Some("MicMute"),
        "MIC PTT" => Some("MicPTT"),
        "MIC PTM" => Some("MicPTM"),
        "NONE" => Some("Off"),
        _ => None,
    }
}

fn combo_mod_short(token: &str) -> Option<&'static str> {
    match token {
        "LEFTCTRL" => Some("C"),
        "RIGHTCTRL" => Some("RC"),
        "LEFTSHIFT" => Some("S"),
        "RIGHTSHIFT" => Some("RS"),
        "LEFTALT" => Some("A"),
        "RIGHTALT" => Some("RA"),
        "LEFTMETA" => Some("M"),
        "RIGHTMETA" => Some("RM"),
        _ => None,
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

/// Human-readable label for CLI output and inspector text.
pub fn format_readable(canonical: &str) -> String {
    format_readable_impl(canonical, false)
}

/// Human-readable label using only glyphs guaranteed present in Config Studio's font.
pub fn format_readable_studio(canonical: &str) -> String {
    format_readable_impl(canonical, true)
}

fn format_readable_impl(canonical: &str, ascii_arrows: bool) -> String {
    if canonical.is_empty() || canonical == "\u{2013}" || canonical == "-" {
        return "-".to_string();
    }
    if canonical == "NONE" {
        return "Off".to_string();
    }
    if let Some(mic) = lookup_mic(canonical) {
        return mic.readable().to_string();
    }
    if canonical.starts_with("Scroll ") {
        if ascii_arrows {
            return match canonical {
                "Scroll \u{2191}" => "Scroll Up".to_string(),
                "Scroll \u{2193}" => "Scroll Down".to_string(),
                "Scroll \u{2192}" => "Scroll Right".to_string(),
                "Scroll \u{2190}" => "Scroll Left".to_string(),
                other => other.to_string(),
            };
        }
        return canonical.to_string();
    }
    let parts: Vec<&str> = canonical.split('+').map(str::trim).collect();
    if parts.len() == 1 {
        let p = parts[0];
        let label = match p {
            "BTN LEFT" => "Left Click",
            "BTN RIGHT" => "Right Click",
            "BTN MIDDLE" => "Middle",
            "BTN SIDE" => "Mouse Back",
            "BTN EXTRA" => "Mouse Fwd",
            "LEFTCTRL" => "Ctrl",
            "RIGHTCTRL" => "RCtrl",
            "LEFTSHIFT" => "Shift",
            "RIGHTSHIFT" => "RShift",
            "LEFTALT" => "Alt",
            "RIGHTALT" => "RAlt",
            "LEFTMETA" => "Super",
            "CAPSLOCK" => "Caps",
            "BACKSPACE" => "Bksp",
            "DELETE" => "Del",
            "PAGEUP" => "PgUp",
            "PAGEDOWN" => "PgDn",
            "SPACE" => "Space",
            "TAB" => "Tab",
            "ENTER" => "Enter",
            "VOLUMEUP" => "Vol+",
            "VOLUMEDOWN" => "Vol-",
            "MUTE" => "Mute",
            "PLAYPAUSE" => "Play",
            "NEXTSONG" => "Next",
            "PREVIOUSSONG" => "Prev",
            "UP" => {
                if ascii_arrows {
                    "Up"
                } else {
                    "\u{2191} Up"
                }
            }
            "DOWN" => {
                if ascii_arrows {
                    "Down"
                } else {
                    "\u{2193} Down"
                }
            }
            "LEFT" => {
                if ascii_arrows {
                    "Left"
                } else {
                    "\u{2190} Left"
                }
            }
            "RIGHT" => {
                if ascii_arrows {
                    "Right"
                } else {
                    "\u{2192} Right"
                }
            }
            other => other,
        };
        return label.to_string();
    }
    parts
        .iter()
        .map(|p| friendly_short(p, ascii_arrows).unwrap_or(p))
        .collect::<Vec<_>>()
        .join("+")
}

/// Short badge label guaranteed to fit on a physical key pill.
pub fn format_badge(canonical: &str, compact: bool) -> String {
    format_badge_impl(canonical, compact, false)
}

/// Short badge label using only glyphs present in Config Studio's font.
pub fn format_badge_studio(canonical: &str, compact: bool) -> String {
    format_badge_impl(canonical, compact, true)
}

fn format_badge_impl(canonical: &str, compact: bool, ascii_arrows: bool) -> String {
    if canonical.is_empty() || canonical == "\u{2013}" || canonical == "-" {
        return "-".to_string();
    }
    if canonical == "NONE" {
        return "Off".to_string();
    }
    if let Some(short) = friendly_short(canonical, ascii_arrows) {
        return short.to_string();
    }
    let parts: Vec<&str> = canonical.split('+').map(str::trim).collect();
    if parts.len() > 1 {
        if compact || parts.len() >= 3 {
            let mut out: Vec<String> = parts[..parts.len() - 1]
                .iter()
                .map(|p| {
                    combo_mod_short(p).map(str::to_string).unwrap_or_else(|| {
                        truncate_chars(friendly_short(p, ascii_arrows).unwrap_or(p), 2)
                    })
                })
                .collect();
            let tail = *parts.last().unwrap_or(&"");
            out.push(
                friendly_short(tail, ascii_arrows)
                    .unwrap_or(tail)
                    .to_string(),
            );
            return truncate_chars(&out.join("+"), 8);
        }
        let joined = parts
            .iter()
            .map(|p| friendly_short(p, ascii_arrows).unwrap_or(p))
            .collect::<Vec<_>>()
            .join("+");
        if joined.chars().count() <= 7 {
            return joined;
        }
        let mut out: Vec<String> = parts[..parts.len() - 1]
            .iter()
            .map(|p| {
                combo_mod_short(p)
                    .map(str::to_string)
                    .unwrap_or_else(|| truncate_chars(p, 1))
            })
            .collect();
        let tail = *parts.last().unwrap_or(&"");
        out.push(
            friendly_short(tail, ascii_arrows)
                .unwrap_or(tail)
                .to_string(),
        );
        return truncate_chars(&out.join("+"), 8);
    }
    let single = friendly_short(parts[0], ascii_arrows).unwrap_or(parts[0]);
    truncate_chars(single, if compact { 6 } else { 7 })
}

// ── Storage (non-destructive atomic JSON) ───────────────────────────────────

fn atomic_write_json<T: Serialize>(path: &Path, payload: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create directory {}", parent.display()))?;
    }
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("data.json");
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let mut text = serde_json::to_string_pretty(payload).context("serialize JSON")?;
    text.push('\n');
    std::fs::write(&tmp, text).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, path)
        .with_context(|| format!("replace {} with {}", path.display(), tmp.display()))?;
    Ok(())
}

/// Load Tartarus Pro hardware scan readings (`keys.json`), keeping only known controls.
pub fn load_hardware_scan(path: &Path) -> BTreeMap<String, String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let Ok(raw) = serde_json::from_str::<BTreeMap<String, String>>(&text) else {
        return BTreeMap::new();
    };
    raw.into_iter()
        .filter(|(k, _)| control_by_name(k).is_some())
        .collect()
}

/// Save Tartarus Pro hardware scan readings in canonical control order.
pub fn save_hardware_scan(scan: &BTreeMap<String, String>, path: &Path) -> Result<()> {
    let mut ordered = serde_json::Map::new();
    for c in &TARTARUS_CONTROLS {
        if let Some(v) = scan.get(c.name) {
            ordered.insert(c.name.to_string(), serde_json::Value::String(v.clone()));
        }
    }
    atomic_write_json(path, &ordered)
}

/// Load Tartarus Pro custom overrides (`bindings.json`).
pub fn load_overrides(path: &Path) -> BTreeMap<String, String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let Ok(raw) = serde_json::from_str::<BTreeMap<String, String>>(&text) else {
        return BTreeMap::new();
    };
    raw.into_iter()
        .filter_map(|(k, v)| {
            let trimmed = v.trim();
            (control_by_name(&k).is_some() && !trimmed.is_empty()).then(|| (k, trimmed.to_string()))
        })
        .collect()
}

/// Save Tartarus Pro custom overrides in canonical control order.
pub fn save_overrides(overrides: &BTreeMap<String, String>, path: &Path) -> Result<()> {
    let mut ordered = serde_json::Map::new();
    for c in &TARTARUS_CONTROLS {
        if let Some(v) = overrides.get(c.name) {
            ordered.insert(c.name.to_string(), serde_json::Value::String(v.clone()));
        }
    }
    atomic_write_json(path, &ordered)
}

/// Compute effective Tartarus Pro bindings (override wins, else scan, else factory default).
pub fn effective_bindings(
    scan: &BTreeMap<String, String>,
    overrides: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for c in &TARTARUS_CONTROLS {
        let hw = scan
            .get(c.name)
            .map(String::as_str)
            .unwrap_or(c.factory_default);
        let eff = overrides.get(c.name).map(String::as_str).unwrap_or(hw);
        out.insert(c.name.to_string(), eff.to_string());
    }
    out
}

/// Stored Logitech B100 foot pedal assignments.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PedalConfig {
    pub switches: BTreeMap<String, String>,
}

impl Default for PedalConfig {
    fn default() -> Self {
        let switches = PEDAL_SWITCHES
            .iter()
            .map(|s| (s.id.to_string(), s.default_binding.to_string()))
            .collect();
        Self { switches }
    }
}

impl PedalConfig {
    pub fn effective(&self, id: &str) -> String {
        if let Some(v) = self.switches.get(id) {
            return v.clone();
        }
        pedal_switch_by_id(id)
            .map(|s| s.default_binding.to_string())
            .unwrap_or_else(|| "NONE".to_string())
    }

    pub fn active_count(&self) -> usize {
        PEDAL_SWITCHES
            .iter()
            .filter(|s| self.effective(s.id) != "NONE")
            .count()
    }
}

pub fn load_pedal_config(path: &Path) -> PedalConfig {
    let mut cfg = PedalConfig::default();
    let Ok(text) = std::fs::read_to_string(path) else {
        return cfg;
    };
    if let Ok(parsed) = serde_json::from_str::<PedalConfig>(&text) {
        for s in &PEDAL_SWITCHES {
            if let Some(v) = parsed.switches.get(s.id)
                && !v.trim().is_empty()
            {
                cfg.switches.insert(s.id.to_string(), v.trim().to_string());
            }
        }
    }
    cfg
}

pub fn save_pedal_config(cfg: &PedalConfig, path: &Path) -> Result<()> {
    let mut clean = PedalConfig::default();
    for s in &PEDAL_SWITCHES {
        let val = cfg.effective(s.id);
        clean.switches.insert(s.id.to_string(), val);
    }
    atomic_write_json(path, &clean)
}
