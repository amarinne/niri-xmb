//! Display labels for stored FlyDigi values.
//!
//! The controller stores UTF-16 names that may contain characters the studio
//! font cannot draw (CJK, control bytes, fill bytes). Slot tabs and status
//! rows run every stored name through [`sanitize_profile_name`] and fall back
//! to "Unnamed"; they never paint the raw bytes.

use niri_xmb::flydigi::config::{JOY_TARGETS, KEY_NAMES, KeyTarget};

use crate::flydigi::t;

/// Printable ASCII part of a stored profile name, or `None` when nothing the
/// studio font can draw remains.
pub(crate) fn sanitize_profile_name(name: &str) -> Option<String> {
    let mut cleaned = String::with_capacity(name.len());
    let mut previous_space = true;
    for character in name.chars() {
        if character == ' ' || character == '\t' {
            if !previous_space {
                cleaned.push(' ');
                previous_space = true;
            }
            continue;
        }
        if !character.is_ascii_graphic() {
            // Control bytes and every non-ASCII glyph (the studio font has no
            // CJK coverage) are dropped instead of drawn as tofu boxes.
            continue;
        }
        cleaned.push(character);
        previous_space = false;
    }
    let cleaned = cleaned.trim().to_string();
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Slot tab label: "Slot 2 · Unnamed" for a name the font cannot draw.
pub(crate) fn slot_label(slot: usize, stored_name: &str) -> String {
    let name = sanitize_profile_name(stored_name)
        .unwrap_or_else(|| t("ui.flydigi.unnamed", "Unnamed").to_string());
    format!("Slot {} · {name}", slot + 1)
}

/// Reason a stored name is shown as "Unnamed", for a field warning.
pub(crate) fn name_needs_cleaning(name: &str) -> bool {
    !name.is_empty() && sanitize_profile_name(name).as_deref() != Some(name.trim())
}

/// Studio name of a stored key id (`UX-R-053`): the vendor table uses the
/// Xbox lettering and abbreviations; the owner reads PlayStation names.
fn display_key_name(name: &str) -> String {
    match name {
        "UP" => "Up".to_string(),
        "RIGHT" => "Right".to_string(),
        "DOWN" => "Down".to_string(),
        "LEFT" => "Left".to_string(),
        "A" => "Cross".to_string(),
        "B" => "Circle".to_string(),
        "X" => "Square".to_string(),
        "Y" => "Triangle".to_string(),
        "LB" => "L1".to_string(),
        "RB" => "R1".to_string(),
        "LT" => "L2".to_string(),
        "RT" => "R2".to_string(),
        "THUMBL" => "L3".to_string(),
        "THUMBR" => "R3".to_string(),
        "SELECT" => "Select".to_string(),
        "START" => "Start".to_string(),
        "HOME" => "Home".to_string(),
        "BACK" => "Back".to_string(),
        "MENU" => "Menu".to_string(),
        other if other.starts_with("KEY") => other
            .strip_prefix("KEY")
            .and_then(|rest| rest.parse::<u8>().ok())
            .map_or_else(|| other.to_string(), |number| format!("Key {number}")),
        other => other.to_string(),
    }
}

pub(crate) fn key_name(id: u8) -> String {
    KEY_NAMES
        .get(id as usize)
        .map(|name| display_key_name(name))
        .unwrap_or_else(|| format!("ID {id}"))
}

pub(crate) fn target_label(target: KeyTarget) -> String {
    match target {
        KeyTarget::Identity => "Identity".to_string(),
        KeyTarget::Macro => "Macro".to_string(),
        KeyTarget::KeyboardMouse => "Keyboard / Mouse".to_string(),
        KeyTarget::Button(id) => key_name(id),
        KeyTarget::Joy(id) => JOY_TARGETS
            .iter()
            .find(|(code, _)| *code == id)
            .map(|(_, name)| format!("Joystick {name}"))
            .unwrap_or_else(|| format!("Joystick {id}")),
        KeyTarget::Unknown(id) => format!("Unknown ID {id}"),
    }
}

pub(crate) fn macro_trigger_label(value: u8) -> String {
    format!("Type {value}")
}

/// Turbo type Space Station writes for a normal burst mapping.
const TURBO_TYPE_DEFAULT: u8 = 1;

/// Name of a stored turbo type; only type 1 has a documented name.
pub(crate) fn turbo_type_name(value: u8) -> String {
    match value {
        TURBO_TYPE_DEFAULT => "Space Station Default (1)".to_string(),
        other => format!("Type {other}"),
    }
}

/// One area of the controller face, with the [`KEY_NAMES`] indices it holds.
pub(crate) struct KeyGroup {
    /// Catalog key for the group heading.
    pub(crate) label_key: &'static str,
    /// English fallback for the group heading.
    pub(crate) label: &'static str,
    pub(crate) keys: &'static [usize],
}

impl KeyGroup {
    pub(crate) fn heading(&self) -> &'static str {
        t(self.label_key, self.label)
    }
}

/// Physical keys grouped the way the Vader 4 shell groups them. Every index in
/// `0..KEY_NAMES.len()` appears in exactly one group.
pub(crate) const KEY_GROUPS: &[KeyGroup] = &[
    KeyGroup {
        label_key: "ui.flydigi.group_face",
        label: "Face buttons",
        keys: &[4, 5, 7, 8],
    },
    KeyGroup {
        label_key: "ui.flydigi.group_dpad",
        label: "D-pad",
        keys: &[0, 1, 2, 3],
    },
    KeyGroup {
        label_key: "ui.flydigi.group_shoulders",
        label: "Shoulders and triggers",
        keys: &[10, 11, 12, 13],
    },
    KeyGroup {
        label_key: "ui.flydigi.group_sticks",
        label: "Sticks",
        keys: &[14, 15],
    },
    KeyGroup {
        label_key: "ui.flydigi.group_centre",
        label: "Centre buttons",
        keys: &[6, 9, 24, 27, 28],
    },
    KeyGroup {
        label_key: "ui.flydigi.group_paddles",
        label: "Paddles M1-M4",
        keys: &[18, 19, 20, 21],
    },
    KeyGroup {
        label_key: "ui.flydigi.group_extra",
        label: "Extra buttons",
        keys: &[16, 17, 22, 23, 25, 26, 29, 30, 31],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unprintable_names_become_clean_labels() {
        // A captured Chinese profile name: the studio font draws tofu for it.
        assert_eq!(sanitize_profile_name("枪战游戏配置"), None);
        assert_eq!(slot_label(1, "枪战游戏配置"), "Slot 2 · Unnamed");
        // Control bytes and fill bytes never reach the tab.
        assert_eq!(
            sanitize_profile_name("ff\u{0}14\u{1}\u{ff}"),
            Some("ff14".to_string())
        );
        assert_eq!(sanitize_profile_name("\u{0}\u{1}\u{2}"), None);
        assert_eq!(slot_label(0, ""), "Slot 1 · Unnamed");
        assert_eq!(sanitize_profile_name("   "), None);
    }

    #[test]
    fn printable_names_are_kept_and_trimmed() {
        assert_eq!(sanitize_profile_name("  Shooter  "), Some("Shooter".into()));
        assert_eq!(sanitize_profile_name("ff14"), Some("ff14".into()));
        assert_eq!(
            sanitize_profile_name("Mixed 枪战 name"),
            Some("Mixed name".into())
        );
        assert_eq!(slot_label(3, "Shooter"), "Slot 4 · Shooter");
    }

    #[test]
    fn name_cleaning_flag_only_fires_when_it_changes() {
        assert!(!name_needs_cleaning("Shooter"));
        assert!(!name_needs_cleaning("  Shooter  "));
        assert!(name_needs_cleaning("枪战游戏配置"));
        assert!(name_needs_cleaning("a\u{0}b"));
    }

    #[test]
    fn target_labels_are_readable() {
        assert_eq!(target_label(KeyTarget::Identity), "Identity");
        assert_eq!(target_label(KeyTarget::Macro), "Macro");
        assert_eq!(target_label(KeyTarget::KeyboardMouse), "Keyboard / Mouse");
        assert_eq!(target_label(KeyTarget::Button(4)), "Cross");
        assert_eq!(target_label(KeyTarget::Button(5)), "Circle");
        assert_eq!(target_label(KeyTarget::Button(7)), "Square");
        assert_eq!(target_label(KeyTarget::Button(8)), "Triangle");
        assert_eq!(target_label(KeyTarget::Button(10)), "L1");
        assert_eq!(target_label(KeyTarget::Button(14)), "L3");
        assert_eq!(target_label(KeyTarget::Joy(161)), "Joystick JU");
        assert_eq!(target_label(KeyTarget::Unknown(99)), "Unknown ID 99");
        assert_eq!(macro_trigger_label(1), "Type 1");
        assert_eq!(turbo_type_name(1), "Space Station Default (1)");
        assert_eq!(turbo_type_name(0), "Type 0");
        assert_eq!(turbo_type_name(200), "Type 200");
    }

    #[test]
    fn key_groups_cover_every_key_exactly_once() {
        let mut seen = [0usize; KEY_NAMES.len()];
        for group in KEY_GROUPS {
            assert!(!group.label.is_empty());
            assert!(!group.label_key.is_empty());
            for index in group.keys {
                seen[*index] += 1;
            }
        }
        for (index, count) in seen.iter().enumerate() {
            assert_eq!(
                *count, 1,
                "key {index} ({}) is in {count} groups",
                KEY_NAMES[index]
            );
        }
        assert_eq!(seen.len(), KEY_NAMES.len());
    }
}
