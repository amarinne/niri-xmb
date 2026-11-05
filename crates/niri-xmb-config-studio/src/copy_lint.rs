//! Copy lint over the display catalog (`UX_RULES.md` UX-R-036 .. UX-R-053).
//!
//! The catalog is data, not UI call sites, so the checks live in the studio
//! crate next to `i18n`: key wording, Title Case, label length, opt-in tips,
//! tip shape, raw identifiers, units, banned patterns, and glossary terms.
//! Display literals outside the catalog are checked by the `ux-copy`
//! mechanical rule.
//!
//! Every existing break is a shrinking known list below:
//!
//! * `LEGACY_TIP_BUDGET` and `LEGACY_TIP_SHAPE_BUDGET` count `Legacy` tips
//!   per page prefix. A page rewrite that drops or fixes a tip lowers the
//!   number; a number that no longer matches fails.
//! * `CASE_BUDGET` counts labels that are not Title Case, per page prefix.
//! * `LABEL_KEY_EXCEPTIONS` lists entries whose label is not the config key's
//!   last segment in words, with the current label and a reason. A label that
//!   changes fails until the entry is removed or updated.
//! * `copy-allow.toml` (repo root) lists labels longer than 24 characters.
//! * `GLOSSARY_EXCEPTIONS`, `RAW_IDENTIFIER_EXCEPTIONS`, and
//!   `BANNED_EXCEPTIONS` list the current catalog hits of `copy-glossary.toml`,
//!   raw identifiers, and banned patterns.
//!
//! Run with `--nocapture` to print the counts the slice report needs.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::i18n::{CATALOG, Entry, TipReason};

/// UX-R-051 label cap.
const LABEL_MAX: usize = 24;
/// UX-R-044 tip cap.
const TIP_MAX: usize = 60;

const GLOSSARY_TOML: &str = include_str!("../../../copy-glossary.toml");
const LABEL_ALLOW_TOML: &str = include_str!("../../../copy-allow.toml");

struct Glossary {
    small_words: Vec<String>,
    brands: Vec<String>,
    case_sensitive: Vec<String>,
    concepts: Vec<Concept>,
}

struct Concept {
    id: String,
    rejected: Vec<String>,
}

fn glossary() -> &'static Glossary {
    static GLOSSARY: OnceLock<Glossary> = OnceLock::new();
    GLOSSARY.get_or_init(|| {
        let doc: toml::Value = toml::from_str(GLOSSARY_TOML).expect("copy-glossary.toml parses");
        let case = doc
            .get("case")
            .expect("copy-glossary.toml has a [case] table");
        let concepts = doc
            .get("concept")
            .and_then(toml::Value::as_array)
            .expect("copy-glossary.toml has [[concept]] tables")
            .iter()
            .map(|table| Concept {
                id: table
                    .get("id")
                    .and_then(toml::Value::as_str)
                    .expect("concept id")
                    .to_string(),
                rejected: strings(table.get("rejected")),
            })
            .collect();
        Glossary {
            small_words: strings(case.get("small_words")),
            brands: strings(case.get("brands")),
            case_sensitive: strings(case.get("case_sensitive")),
            concepts,
        }
    })
}

fn strings(value: Option<&toml::Value>) -> Vec<String> {
    value
        .and_then(toml::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(toml::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Clone)]
struct AllowEntry {
    key: String,
    reason: String,
}

fn label_length_allow() -> &'static [AllowEntry] {
    static ALLOW: OnceLock<Vec<AllowEntry>> = OnceLock::new();
    ALLOW.get_or_init(|| {
        let doc: toml::Value = toml::from_str(LABEL_ALLOW_TOML).expect("copy-allow.toml parses");
        doc.get("allow")
            .and_then(toml::Value::as_array)
            .expect("copy-allow.toml has [[allow]] tables")
            .iter()
            .map(|table| AllowEntry {
                key: table
                    .get("key")
                    .and_then(toml::Value::as_str)
                    .expect("allow key")
                    .to_string(),
                reason: table
                    .get("reason")
                    .and_then(toml::Value::as_str)
                    .expect("allow reason")
                    .to_string(),
            })
            .collect()
    })
}

struct KeyException {
    key: &'static str,
    label: &'static str,
    reason: &'static str,
}

/// Entries whose label is not the config key's last segment in words.
/// Remove an entry when the label becomes the key words; the lint fails if a
/// listed label changed, so the list cannot silently grow stale.
const LABEL_KEY_EXCEPTIONS: &[KeyException] = &[
    KeyException {
        key: "gamepad.popup_confirm_button",
        label: "Confirm button",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "gamepad.popup.*.keys",
        label: "Keyboard keys",
        reason: "Adds context the key leaves implicit.",
    },
    KeyException {
        key: "gamepad.popup.*.buttons",
        label: "Gamepad buttons",
        reason: "Adds context the key leaves implicit.",
    },
    KeyException {
        key: "gamepad.navi.xhb.return_after_action",
        label: "Clear latch after action",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.xhb.enabled",
        label: "Enable modsets",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.xhb.tap_ms",
        label: "Tap window",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.hints",
        label: "Layout",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.mode.default",
        label: "Default mode",
        reason: "Adds context the key leaves implicit.",
    },
    KeyException {
        key: "gamepad.mode.toggle",
        label: "Mode toggle",
        reason: "Adds context the key leaves implicit.",
    },
    KeyException {
        key: "gamepad.navi.pointer.scroll_source",
        label: "Source",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "gamepad.navi.pointer.scroll_invert_x",
        label: "Invert X",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "gamepad.navi.pointer.scroll_invert_y",
        label: "Invert Y",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "gamepad.navi.pointer.scroll_speed",
        label: "Full-stick speed",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.scroll_curve",
        label: "Curve",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "gamepad.navi.pointer.trigger_deadzone",
        label: "Pull deadzone",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.trigger_full_pull",
        label: "Pull cap",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.scroll_trigger_full_pull",
        label: "Pull cap",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.trigger_curve",
        label: "Shape curve",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.scroll_trigger_deadzone",
        label: "Pull deadzone",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.scroll_trigger_curve",
        label: "Shape curve",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.trigger_threshold",
        label: "Trigger counts as held at",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.decel_axis",
        label: "Decel input",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.accel_axis",
        label: "Accel input",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.accel.decel_floor",
        label: "Full decel",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.accel.boost_cap",
        label: "Full accel",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.accel.smoothing_ms",
        label: "Smoothing",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "gamepad.navi.pointer.scroll_accel.decel_floor",
        label: "Full decel",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.scroll_accel.boost_cap",
        label: "Full accel",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.pointer.scroll_accel.smoothing_ms",
        label: "Smoothing",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "behavior.move_popup",
        label: "Border drag",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "behavior.popup_grab_region",
        label: "Grab region",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "behavior.close_on_outside_click",
        label: "Outside click",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "behavior.replay_outside_click",
        label: "Replay outside",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "behavior.close_on_window_click",
        label: "Window click",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "behavior.close_on_workspace_click",
        label: "Workspace click",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "behavior.close_on_drop",
        label: "Drop",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "behavior.close_on_external_focus_change",
        label: "External focus",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "behavior.close_on_escape",
        label: "Escape",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "popup.surface_mode",
        label: "Surface",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "popup.width",
        label: "Panel width",
        reason: "Adds context the key leaves implicit.",
    },
    KeyException {
        key: "popup.follow_delay_ms",
        label: "Follow delay",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "popup.show_labels",
        label: "Labels",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "popup.show_titles",
        label: "Titles",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "peek.duration_ms",
        label: "Peek linger",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "peek.move_popup",
        label: "Border move",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "peek.arm_grace_ms",
        label: "Arm grace",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "peek.demote_ms",
        label: "Demote linger",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "animation.panel_ms",
        label: "Panel transition",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "animation.emphasis_ms",
        label: "Selection emphasis",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "animation.scroll_ms",
        label: "Canvas scroll",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "theme",
        label: "Theme file",
        reason: "Adds context the key leaves implicit.",
    },
    KeyException {
        key: "style.icon_size_focused",
        label: "Focused icon size",
        reason: "Lists the value before its qualifier.",
    },
    KeyException {
        key: "bars_enabled",
        label: "Enabled",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "bars.*.allow_column_join",
        label: "Column join",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "bars.*.show_workspace_labels",
        label: "Workspace labels",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "bars.*.hide_empty_workspaces",
        label: "Hide empty",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "bars.*.show_capsule",
        label: "Capsule",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "bars.*.show_active_indicator",
        label: "Active indicator",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "bars.*.scroll_to_switch",
        label: "Wheel switches",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "bars.*.scroll_wrap",
        label: "Wheel wraps",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "bars.*.scroll_reverse",
        label: "Reverse wheel",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "bars.*.scroll_repeat_ms",
        label: "Wheel repeat",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "gamepad.navi.modset.*.activator",
        label: "Activator inputs",
        reason: "Adds context the key leaves implicit.",
    },
    KeyException {
        key: "gamepad.navi.modset.*.name",
        label: "Modset name",
        reason: "Adds context the key leaves implicit.",
    },
    KeyException {
        key: "style.background_mode",
        label: "Panel fill",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "style.background_angle",
        label: "Angle",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "style.border_soft",
        label: "Soft border",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "style.selection_border",
        label: "Selection",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "style.radius",
        label: "Small radius",
        reason: "Adds context the key leaves implicit.",
    },
    KeyException {
        key: "style.empty_dot_radius",
        label: "Empty dot",
        reason: "Different wording; the page rewrite decides (COPY-2b).",
    },
    KeyException {
        key: "style.label_font_size",
        label: "Label size",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "style.title_font_size",
        label: "Title size",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "style.urgent_ring_width",
        label: "Urgent ring",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "style.urgent_ring_padding",
        label: "Urgent padding",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "style.urgent_glow_spread",
        label: "Urgent spread",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "style.urgent_glow_alpha",
        label: "Urgent alpha",
        reason: "Drops words the card or page already names.",
    },
    KeyException {
        key: "style.urgent_badge_radius",
        label: "Urgent badge",
        reason: "Drops words the card or page already names.",
    },
];

/// Legacy tips per page prefix. The budget is the count of `Legacy` tips
/// today; a page rewrite drops or retags a tip and lowers the number.
const LEGACY_TIP_BUDGET: &[(&str, usize, &str)] = &[
    ("animation", 5, "COPY-2b"),
    ("bars", 16, "COPY-2b"),
    ("bars_enabled", 1, "COPY-2b"),
    ("behavior", 15, "COPY-2b"),
    ("gamepad", 55, "COPY-2b"),
    ("peek", 6, "COPY-2b"),
    ("popup", 16, "COPY-2b"),
    ("style", 40, "COPY-2b"),
    ("theme", 1, "COPY-2b"),
    ("ui.action", 11, "COPY-2b"),
    ("ui.buttons", 11, "COPY-2b"),
    ("ui.card", 10, "COPY-2b"),
    ("ui.curve", 7, "COPY-2b"),
    ("ui.devices", 3, "COPY-2b"),
    ("ui.flydigi", 178, "COPY-2b"),
    ("ui.heading", 3, "COPY-2b"),
    ("ui.keyboard", 3, "COPY-2b"),
    ("ui.list", 5, "COPY-2b"),
    ("ui.modset", 11, "COPY-2b"),
    ("ui.preset", 3, "COPY-2b"),
    ("ui.section", 1, "COPY-2b"),
    ("ui.source_change", 1, "COPY-2b"),
    ("ui.trigger", 1, "COPY-2b"),
];

/// UX-R-044 problems in `Legacy` tips (length, sentences, full stop), per
/// page prefix. One tip can contribute more than one problem. Lower the
/// number with the tip rewrite.
const LEGACY_TIP_SHAPE_BUDGET: &[(&str, usize, &str)] = &[
    ("animation", 7, "COPY-2b"),
    ("bars", 26, "COPY-2b"),
    ("bars_enabled", 3, "COPY-2b"),
    ("behavior", 27, "COPY-2b"),
    ("gamepad", 143, "COPY-2b"),
    ("peek", 15, "COPY-2b"),
    ("popup", 30, "COPY-2b"),
    ("style", 54, "COPY-2b"),
    ("theme", 3, "COPY-2b"),
    ("ui.action", 23, "COPY-2b"),
    ("ui.buttons", 20, "COPY-2b"),
    ("ui.card", 15, "COPY-2b"),
    ("ui.curve", 13, "COPY-2b"),
    ("ui.devices", 7, "COPY-2b"),
    ("ui.flydigi", 210, "COPY-2b"),
    ("ui.heading", 3, "COPY-2b"),
    ("ui.keyboard", 5, "COPY-2b"),
    ("ui.list", 5, "COPY-2b"),
    ("ui.modset", 14, "COPY-2b"),
    ("ui.preset", 7, "COPY-2b"),
    ("ui.section", 1, "COPY-2b"),
    ("ui.source_change", 1, "COPY-2b"),
    ("ui.trigger", 3, "COPY-2b"),
];

/// Labels that are not Title Case, per page prefix.
const CASE_BUDGET: &[(&str, usize, &str)] = &[
    ("animation", 4, "COPY-2b"),
    ("bars", 8, "COPY-2b"),
    ("behavior", 12, "COPY-2b"),
    ("gamepad", 33, "COPY-2b"),
    ("peek", 5, "COPY-2b"),
    ("popup", 4, "COPY-2b"),
    ("style", 29, "COPY-2b"),
    ("theme", 1, "COPY-2b"),
    ("ui.action", 5, "COPY-2b"),
    ("ui.buttons", 6, "COPY-2b"),
    ("ui.card", 1, "COPY-2b"),
    ("ui.curve", 1, "COPY-2b"),
    ("ui.devices", 3, "COPY-2b"),
    ("ui.flydigi", 114, "COPY-2b"),
    ("ui.heading", 2, "COPY-2b"),
    ("ui.keyboard", 2, "COPY-2b"),
    ("ui.list", 2, "COPY-2b"),
    ("ui.modset", 6, "COPY-2b"),
    ("ui.preset", 1, "COPY-2b"),
    ("ui.source_change", 1, "COPY-2b"),
];

/// Current catalog hits of a rejected glossary term. Remove the entry with
/// the page rewrite; a key that no longer hits fails.
const GLOSSARY_EXCEPTIONS: &[(&str, &str)] = &[
    (
        "ui.modset.settings",
        "Existing label; the Buttons page rewrite renames it (COPY-2b).",
    ),
    (
        "ui.modset.layers",
        "Existing label; the Buttons page rewrite renames it (COPY-2b).",
    ),
    (
        "gamepad.navi.pointer.accel.decel_floor",
        "Legacy tip says \"full brake\"; the Analog rewrite uses Decel (COPY-2b).",
    ),
    (
        "gamepad.navi.pointer.scroll_accel.decel_floor",
        "Legacy tip says \"full brake\"; the Analog rewrite uses Decel (COPY-2b).",
    ),
    (
        "ui.buttons.show_lines",
        "Legacy tip says \"modifier button\"; the Buttons rewrite uses Activator (COPY-2b).",
    ),
    (
        "ui.buttons.game_mode_off",
        "Legacy tip starts with the verb \"Set\"; the banner rewrite removes it (COPY-2b).",
    ),
];

/// Raw identifiers that are the content, not decoration (UX-R-045). The
/// Diagnostics page shows codes on purpose.
const RAW_IDENTIFIER_ALLOW_PREFIXES: &[&str] = &["ui.diagnostics."];

/// Current tips that still name an evdev identifier outside Diagnostics.
/// Remove the entry with the tip rewrite.
const RAW_IDENTIFIER_EXCEPTIONS: &[(&str, &str)] = &[
    (
        "gamepad.navi.pointer.decel_axis",
        "Legacy tip names ABS_Z and ABS_RZ; rewrite pending (COPY-2b).",
    ),
    (
        "gamepad.navi.pointer.accel_axis",
        "Legacy tip names ABS_Z and ABS_RZ; rewrite pending (COPY-2b).",
    ),
    (
        "gamepad.navi.modset.*.activator",
        "Legacy tip names ABS_Z and ABS_RZ; rewrite pending (COPY-2b).",
    ),
];

/// Current catalog texts with a banned pattern (UX-R-048).
const BANNED_EXCEPTIONS: &[(&str, &str)] = &[(
    "ui.flydigi.chip_hover",
    "Legacy label starts with \"Click to\"; the FlyDigi rewrite removes it (COPY-2b).",
)];

#[derive(Debug)]
pub struct Violation {
    pub rule: &'static str,
    pub subject: String,
    pub detail: String,
}

impl Violation {
    fn new(rule: &'static str, subject: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            rule,
            subject: subject.into(),
            detail: detail.into(),
        }
    }
}

fn prefix(key: &str) -> String {
    let mut parts = key.split('.');
    let first = parts.next().unwrap_or_default();
    if first == "ui" {
        format!("ui.{}", parts.next().unwrap_or_default())
    } else {
        first.to_string()
    }
}

fn bump(map: &mut BTreeMap<String, usize>, key: &str) {
    *map.entry(prefix(key)).or_default() += 1;
}

fn is_ui(key: &str) -> bool {
    key.starts_with("ui.")
}

/// The key's last segment in Title Case words, when it names a field.
fn key_words(key: &str) -> Option<String> {
    if is_ui(key) {
        return None;
    }
    let last = key.rsplit('.').next()?;
    if last == "*" {
        return None;
    }
    let words: Vec<String> = last
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect();
    Some(words.join(" "))
}

fn normalise_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn key_mismatch(entry: &Entry) -> Option<String> {
    let expected = key_words(entry.key)?;
    if normalise_spaces(entry.label).eq_ignore_ascii_case(&expected) {
        None
    } else {
        Some(expected)
    }
}

fn key_exception(entry: &Entry) -> Option<&'static KeyException> {
    LABEL_KEY_EXCEPTIONS
        .iter()
        .find(|exception| exception.key == entry.key)
}

fn label_length_allowed(key: &str) -> bool {
    label_length_allow().iter().any(|entry| entry.key == key)
}

fn glossary_exception(key: &str) -> bool {
    GLOSSARY_EXCEPTIONS.iter().any(|(listed, _)| *listed == key)
}

fn raw_identifier_allowed(key: &str) -> bool {
    RAW_IDENTIFIER_ALLOW_PREFIXES
        .iter()
        .any(|prefix| key.starts_with(prefix))
        || RAW_IDENTIFIER_EXCEPTIONS
            .iter()
            .any(|(listed, _)| *listed == key)
}

fn banned_exception(key: &str) -> bool {
    BANNED_EXCEPTIONS.iter().any(|(listed, _)| *listed == key)
}

/// First Title Case break in a label, as the offending word.
fn title_case_problem(label: &str) -> Option<String> {
    let glossary = glossary();
    let words: Vec<&str> = label.split_whitespace().collect();
    for (index, raw) in words.iter().enumerate() {
        let token = raw.trim_matches(|c: char| {
            !c.is_alphanumeric() && c != '-' && c != '_' && c != '{' && c != '}'
        });
        if token.is_empty() || token.starts_with('{') {
            continue;
        }
        if glossary.brands.iter().any(|brand| brand == token) {
            continue;
        }
        for part in token.split('-') {
            let inner = part.trim_matches(|c: char| !c.is_alphanumeric() && c != '{' && c != '}');
            if inner.is_empty() || inner.starts_with('{') {
                continue;
            }
            if glossary.brands.iter().any(|brand| brand == inner) {
                continue;
            }
            if !inner.chars().any(char::is_alphabetic) || inner.chars().all(|c| c.is_ascii_digit())
            {
                continue;
            }
            let letters: Vec<char> = inner.chars().filter(|c| c.is_alphabetic()).collect();
            if letters.len() >= 2 && letters.iter().all(|c| c.is_uppercase()) {
                continue;
            }
            let lower = inner.to_lowercase();
            let small = glossary.small_words.contains(&lower);
            let edge = index == 0 || index + 1 == words.len();
            if small && !edge && inner == lower {
                continue;
            }
            if inner.chars().next().is_some_and(|c| c.is_uppercase()) {
                continue;
            }
            return Some(inner.to_string());
        }
    }
    None
}

/// UX-R-044 problems in one tip.
fn tip_shape_problems(text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let length = text.chars().count();
    if length > TIP_MAX {
        problems.push(format!("{length} characters, cap {TIP_MAX}"));
    }
    let trimmed = text.trim_end();
    if trimmed.ends_with('.') {
        problems.push("ends with a full stop".to_string());
    }
    if sentence_count(text) > 1 {
        problems.push(format!("{} sentences", sentence_count(text)));
    }
    problems
}

fn sentence_count(text: &str) -> usize {
    let chars: Vec<char> = text.trim_end().chars().collect();
    let mut terminators = 0;
    for (index, c) in chars.iter().enumerate() {
        if matches!(c, '.' | '!' | '?') {
            let next = chars.get(index + 1);
            if next.is_none() || next.is_some_and(|next| next.is_whitespace()) {
                terminators += 1;
            }
        }
    }
    if chars.last().is_some_and(|c| matches!(c, '.' | '!' | '?')) {
        terminators.max(1)
    } else {
        terminators + 1
    }
}

/// A banned copy pattern from UX-R-048.
fn banned_pattern(text: &str) -> Option<String> {
    if text.contains("Click to") {
        return Some("starts like \"Click to\"".to_string());
    }
    let trimmed = text.trim_end();
    if trimmed.ends_with('…') || trimmed.ends_with("...") {
        return Some("ends with an ellipsis".to_string());
    }
    if trimmed.ends_with(':') {
        return Some("ends with a colon".to_string());
    }
    None
}

/// Whole-word search for a term. Glossary terms are case-insensitive unless
/// they collide with grammar ("Set", "A button"); those match as written.
fn contains_term(text: &str, term: &str, case_sensitive: bool) -> bool {
    let (haystack, needle) = if case_sensitive {
        (text.to_string(), term.to_string())
    } else {
        (text.to_lowercase(), term.to_lowercase())
    };
    let mut start = 0;
    while let Some(offset) = haystack[start..].find(&needle) {
        let at = start + offset;
        let before = haystack[..at].chars().next_back();
        let after = haystack[at + needle.len()..].chars().next();
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        if !word(before) && !word(after) {
            return true;
        }
        start = at + needle.len().max(1);
        if start >= haystack.len() {
            break;
        }
    }
    false
}

fn raw_identifier(text: &str) -> Option<&'static str> {
    ["BTN_", "KEY_", "ABS_"].into_iter().find(|prefix| {
        let mut start = 0;
        while let Some(offset) = text[start..].find(prefix) {
            let at = start + offset;
            let before = text[..at].chars().next_back();
            if !before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                return true;
            }
            start = at + prefix.len();
            if start >= text.len() {
                break;
            }
        }
        false
    })
}

/// A `format!` placeholder that prints a raw code in parentheses, such as
/// `"{}  ({code})"` (UX-R-045).
fn code_placeholder(text: &str) -> bool {
    let mut rest = text;
    while let Some(open) = rest.find("({") {
        let after = &rest[open + 2..];
        if let Some(close) = after.find("})")
            && after[..close].to_lowercase().contains("code")
        {
            return true;
        }
        rest = after;
        if rest.is_empty() {
            break;
        }
    }
    false
}

fn unit_in_label(text: &str) -> Option<&'static str> {
    if text.contains('%') {
        return Some("%");
    }
    ["ms", "px", "steps/s"]
        .into_iter()
        .find(|unit| contains_term(text, unit, false))
}

fn glossary_hits(text: &str) -> Vec<&'static str> {
    let mut hits = Vec::new();
    for concept in &glossary().concepts {
        for term in &concept.rejected {
            let case_sensitive = glossary()
                .case_sensitive
                .iter()
                .any(|listed| listed == term);
            if contains_term(text, term, case_sensitive) {
                hits.push(concept.id.as_str());
            }
        }
    }
    hits
}

fn check_entry(entry: &Entry) -> Vec<Violation> {
    let mut out = Vec::new();
    let key = entry.key;
    let label = entry.label;

    if let Some(tip) = entry.tip {
        if tip.reason == TipReason::Legacy {
            out.push(Violation::new(
                "UX-R-043",
                key,
                format!("tip is Legacy: {:?}", tip.text),
            ));
        }
        for problem in tip_shape_problems(tip.text) {
            out.push(Violation::new(
                "UX-R-044",
                key,
                format!("tip {problem}: {:?}", tip.text),
            ));
        }
        if let Some(prefix) = raw_identifier(tip.text)
            && !raw_identifier_allowed(key)
        {
            out.push(Violation::new(
                "UX-R-045",
                key,
                format!("tip names {prefix}*: {:?}", tip.text),
            ));
        }
        if let Some(pattern) = banned_pattern(tip.text)
            && !banned_exception(key)
        {
            out.push(Violation::new(
                "UX-R-048",
                key,
                format!("tip {pattern}: {:?}", tip.text),
            ));
        }
        if !glossary_exception(key) {
            for concept in glossary_hits(tip.text) {
                out.push(Violation::new(
                    "UX-R-042",
                    key,
                    format!("tip uses a rejected {concept} term: {:?}", tip.text),
                ));
            }
        }
    }

    if label.chars().count() > LABEL_MAX && !label_length_allowed(key) {
        out.push(Violation::new(
            "UX-R-051",
            key,
            format!(
                "label is {} characters, cap {LABEL_MAX}: {:?}",
                label.chars().count(),
                label
            ),
        ));
    }
    if let Some(word) = title_case_problem(label) {
        out.push(Violation::new(
            "UX-R-037",
            key,
            format!("label word {word:?} is not Title Case: {label:?}"),
        ));
    }
    if let Some(expected) = key_mismatch(entry)
        && key_exception(entry).is_none()
    {
        out.push(Violation::new(
            "UX-R-036",
            key,
            format!("label {label:?} is not the key words {expected:?}"),
        ));
    }
    if let Some(prefix) = raw_identifier(label)
        && !raw_identifier_allowed(key)
    {
        out.push(Violation::new(
            "UX-R-045",
            key,
            format!("label names {prefix}*: {label:?}"),
        ));
    }
    if let Some(unit) = unit_in_label(label) {
        out.push(Violation::new(
            "UX-R-050",
            key,
            format!("label types the unit {unit:?}: {label:?}"),
        ));
    }
    if !banned_exception(key)
        && let Some(pattern) = banned_pattern(label)
    {
        out.push(Violation::new(
            "UX-R-048",
            key,
            format!("label {pattern}: {label:?}"),
        ));
    }
    if !glossary_exception(key) {
        for concept in glossary_hits(label) {
            out.push(Violation::new(
                "UX-R-042",
                key,
                format!("label uses a rejected {concept} term: {label:?}"),
            ));
        }
    }
    out
}

#[derive(Default)]
struct Report {
    violations: Vec<Violation>,
    legacy_tips: BTreeMap<String, usize>,
    legacy_shape: BTreeMap<String, usize>,
    case: BTreeMap<String, usize>,
    reasons: BTreeMap<&'static str, usize>,
    key_mismatches: usize,
    key_exceptions_used: usize,
    glossary_hits: usize,
    label_allows_used: usize,
}

fn compare_budget(
    rule: &'static str,
    name: &str,
    budget: &[(&str, usize, &str)],
    actual: &BTreeMap<String, usize>,
) -> Vec<Violation> {
    let mut violations = Vec::new();
    for (prefix, count, issue) in budget {
        let found = actual.get(*prefix).copied().unwrap_or(0);
        if found != *count {
            violations.push(Violation::new(
                rule,
                *prefix,
                format!(
                    "{name} ({issue}) is {count} but the catalog has {found}; lower the budget or restore the entry"
                ),
            ));
        }
    }
    for (prefix, found) in actual {
        if !budget.iter().any(|(listed, _, _)| listed == prefix) {
            violations.push(Violation::new(
                rule,
                prefix.clone(),
                format!("{name} has no entry; add the prefix with {found}"),
            ));
        }
    }
    violations
}

fn audit() -> Report {
    let mut report = Report::default();
    let mut key_exceptions_used = vec![false; LABEL_KEY_EXCEPTIONS.len()];
    let mut allow_used = vec![false; label_length_allow().len()];
    let mut glossary_used = vec![false; GLOSSARY_EXCEPTIONS.len()];
    let mut raw_used = vec![false; RAW_IDENTIFIER_EXCEPTIONS.len()];
    let mut banned_used = vec![false; BANNED_EXCEPTIONS.len()];

    for entry in CATALOG {
        if let Some(tip) = entry.tip {
            *report.reasons.entry(tip.reason.as_str()).or_default() += 1;
        }
        if let Some(index) = LABEL_KEY_EXCEPTIONS
            .iter()
            .position(|exception| exception.key == entry.key)
            && key_mismatch(entry).is_some()
        {
            if LABEL_KEY_EXCEPTIONS[index].label == entry.label {
                key_exceptions_used[index] = true;
            } else {
                report.violations.push(Violation::new(
                    "UX-R-036",
                    entry.key,
                    format!(
                        "LABEL_KEY_EXCEPTIONS records {:?} ({}), but the label is {:?}; update or remove the entry",
                        LABEL_KEY_EXCEPTIONS[index].label,
                        LABEL_KEY_EXCEPTIONS[index].reason,
                        entry.label
                    ),
                ));
            }
        }
        if let Some(index) = label_length_allow()
            .iter()
            .position(|allow| allow.key == entry.key)
            && entry.label.chars().count() > LABEL_MAX
        {
            allow_used[index] = true;
        }
        if let Some(index) = GLOSSARY_EXCEPTIONS
            .iter()
            .position(|(key, _)| *key == entry.key)
            && (!glossary_hits(entry.label).is_empty()
                || entry
                    .tip
                    .is_some_and(|tip| !glossary_hits(tip.text).is_empty()))
        {
            glossary_used[index] = true;
        }
        if let Some(index) = RAW_IDENTIFIER_EXCEPTIONS
            .iter()
            .position(|(key, _)| *key == entry.key)
            && (raw_identifier(entry.label).is_some()
                || entry
                    .tip
                    .is_some_and(|tip| raw_identifier(tip.text).is_some()))
        {
            raw_used[index] = true;
        }
        if let Some(index) = BANNED_EXCEPTIONS
            .iter()
            .position(|(key, _)| *key == entry.key)
            && (banned_pattern(entry.label).is_some()
                || entry
                    .tip
                    .is_some_and(|tip| banned_pattern(tip.text).is_some()))
        {
            banned_used[index] = true;
        }
        if key_mismatch(entry).is_some() {
            report.key_mismatches += 1;
        }
        report.glossary_hits += glossary_hits(entry.label).len()
            + entry
                .tip
                .map(|tip| glossary_hits(tip.text).len())
                .unwrap_or(0);
        for violation in check_entry(entry) {
            match (violation.rule, entry.tip.map(|tip| tip.reason)) {
                ("UX-R-043", _) => bump(&mut report.legacy_tips, entry.key),
                ("UX-R-044", Some(TipReason::Legacy)) => bump(&mut report.legacy_shape, entry.key),
                ("UX-R-037", _) => bump(&mut report.case, entry.key),
                _ => report.violations.push(violation),
            }
        }
    }

    report.key_exceptions_used = key_exceptions_used.iter().filter(|used| **used).count();
    report.label_allows_used = allow_used.iter().filter(|used| **used).count();
    for (index, used) in key_exceptions_used.iter().enumerate() {
        if !used {
            report.violations.push(Violation::new(
                "UX-R-036",
                LABEL_KEY_EXCEPTIONS[index].key,
                "LABEL_KEY_EXCEPTIONS entry no longer applies; remove it",
            ));
        }
    }
    for (index, used) in allow_used.iter().enumerate() {
        if !used {
            report.violations.push(Violation::new(
                "UX-R-051",
                label_length_allow()[index].key.clone(),
                format!(
                    "copy-allow.toml entry no longer applies; remove it (reason: {})",
                    label_length_allow()[index].reason
                ),
            ));
        }
    }
    for (index, used) in glossary_used.iter().enumerate() {
        if !used {
            report.violations.push(Violation::new(
                "UX-R-042",
                GLOSSARY_EXCEPTIONS[index].0,
                "GLOSSARY_EXCEPTIONS entry no longer applies; remove it",
            ));
        }
    }
    for (index, used) in raw_used.iter().enumerate() {
        if !used {
            report.violations.push(Violation::new(
                "UX-R-045",
                RAW_IDENTIFIER_EXCEPTIONS[index].0,
                "RAW_IDENTIFIER_EXCEPTIONS entry no longer applies; remove it",
            ));
        }
    }
    for (index, used) in banned_used.iter().enumerate() {
        if !used {
            report.violations.push(Violation::new(
                "UX-R-048",
                BANNED_EXCEPTIONS[index].0,
                "BANNED_EXCEPTIONS entry no longer applies; remove it",
            ));
        }
    }

    report.violations.extend(compare_budget(
        "UX-R-043",
        "LEGACY_TIP_BUDGET",
        LEGACY_TIP_BUDGET,
        &report.legacy_tips,
    ));
    report.violations.extend(compare_budget(
        "UX-R-044",
        "LEGACY_TIP_SHAPE_BUDGET",
        LEGACY_TIP_SHAPE_BUDGET,
        &report.legacy_shape,
    ));
    report.violations.extend(compare_budget(
        "UX-R-037",
        "CASE_BUDGET",
        CASE_BUDGET,
        &report.case,
    ));

    report
}

fn print_report(report: &Report) {
    println!("copy lint: {} catalog entries", CATALOG.len());
    println!("tips by reason: {:?}", report.reasons);
    println!("Legacy tips per page prefix:");
    for (prefix, count) in &report.legacy_tips {
        let shape = report.legacy_shape.get(prefix).copied().unwrap_or(0);
        println!("  {prefix}: {count} tips, {shape} break UX-R-044");
    }
    println!("labels not Title Case per page prefix:");
    for (prefix, count) in &report.case {
        println!("  {prefix}: {count}");
    }
    println!(
        "label-vs-key: {} mismatches, {} exceptions in the list ({}/{} used)",
        report.key_mismatches,
        LABEL_KEY_EXCEPTIONS.len(),
        report.key_exceptions_used,
        LABEL_KEY_EXCEPTIONS.len()
    );
    println!(
        "glossary: {} rejected-term hits in the catalog ({} exceptions)",
        report.glossary_hits,
        GLOSSARY_EXCEPTIONS.len()
    );
    println!(
        "label length: {}/{} allow entries in use",
        report.label_allows_used,
        label_length_allow().len()
    );
    println!(
        "raw identifiers: {} exceptions",
        RAW_IDENTIFIER_EXCEPTIONS.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(
        key: &'static str,
        label: &'static str,
        reason: Option<TipReason>,
        tip: &'static str,
    ) -> Entry {
        Entry {
            key,
            label,
            tip: reason.map(|reason| crate::i18n::Tip { reason, text: tip }),
        }
    }

    #[test]
    fn catalog_copy_is_clean() {
        let report = audit();
        print_report(&report);
        assert!(
            report.violations.is_empty(),
            "copy lint found {} violation(s):\n{}",
            report.violations.len(),
            report
                .violations
                .iter()
                .map(|violation| format!(
                    "{} {}: {}",
                    violation.rule, violation.subject, violation.detail
                ))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    fn title_case_accepts_title_case_and_small_words() {
        assert_eq!(title_case_problem("Allow Column Join"), None);
        assert_eq!(title_case_problem("D-pad Right"), None);
        assert_eq!(title_case_problem("Out Of Range"), None);
        assert_eq!(title_case_problem("Speed SOCD"), None);
        assert_eq!(title_case_problem("Press {toggle} To Switch"), None);
        assert_eq!(
            title_case_problem("allow column join").as_deref(),
            Some("allow")
        );
        assert_eq!(
            title_case_problem("Allow Column join").as_deref(),
            Some("join")
        );
    }

    #[test]
    fn key_words_are_the_last_segment_in_title_case() {
        assert_eq!(
            key_words("bars.*.allow_column_join").as_deref(),
            Some("Allow Column Join")
        );
        assert_eq!(
            key_words("gamepad.navi.pointer.accel.smoothing_ms").as_deref(),
            Some("Smoothing Ms")
        );
        assert_eq!(
            key_words("bars.*.scroll_repeat_ms").as_deref(),
            Some("Scroll Repeat Ms")
        );
        assert_eq!(key_words("gamepad.popup.*"), None);
        assert_eq!(key_words("ui.action.save"), None);
    }

    #[test]
    fn tip_shape_flags_length_sentences_and_full_stop() {
        assert!(tip_shape_problems("0 disables the pointer").is_empty());
        let long = "x".repeat(61);
        assert!(
            tip_shape_problems(&long)
                .iter()
                .any(|p| p.contains("cap 60"))
        );
        assert!(
            tip_shape_problems("First fact. Second fact")
                .iter()
                .any(|p| p.contains("sentences"))
        );
        assert!(
            tip_shape_problems("Needs a restart.")
                .iter()
                .any(|p| p.contains("full stop"))
        );
    }

    #[test]
    fn banned_patterns_are_imperatives_and_trailing_punctuation() {
        assert!(banned_pattern("Click to reset").is_some());
        assert!(banned_pattern("Reset…").is_some());
        assert!(banned_pattern("Choices:").is_some());
        assert!(banned_pattern("Click here").is_none());
        assert!(banned_pattern("Reset").is_none());
    }

    #[test]
    fn raw_identifiers_and_code_placeholders_are_flagged() {
        assert_eq!(raw_identifier("Right on BTN_DPAD_RIGHT"), Some("BTN_"));
        assert_eq!(raw_identifier("KEY_A and ABS_Z"), Some("KEY_"));
        assert_eq!(raw_identifier("A button"), None);
        assert!(code_placeholder("{}  ({code})"));
        assert!(code_placeholder("{}  ({button_code})"));
        assert!(!code_placeholder("{name}  ({value})"));
    }

    #[test]
    fn glossary_uses_the_written_term_and_ignores_grammar_words() {
        assert_eq!(glossary_hits("Layer settings"), vec!["modset"]);
        assert_eq!(glossary_hits("Modset activators"), Vec::<&str>::new());
        assert_eq!(glossary_hits("a button below"), Vec::<&str>::new());
        assert_eq!(glossary_hits("Full brake"), vec!["accel-decel"]);
    }

    #[test]
    fn check_entry_flags_one_break_of_each_rule() {
        let violations = check_entry(&entry(
            "ui.test.copy",
            "click to reset:",
            Some(TipReason::Legacy),
            "Click to Reset.",
        ));
        let rules: Vec<&str> = violations.iter().map(|violation| violation.rule).collect();
        for rule in ["UX-R-043", "UX-R-044", "UX-R-048"] {
            assert!(rules.contains(&rule), "missing {rule}: {violations:?}");
        }
    }
}
