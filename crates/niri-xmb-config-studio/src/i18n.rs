//! Display-text catalog and translation template.
//!
//! egui has no built-in internationalisation. The Rust ecosystem offers
//! Mozilla Fluent (via `i18n-embed` / `fluent-templates`, `.ftl` files) and
//! gettext (`.po` files); both add a runtime and a dependency this app does
//! not need yet, because no translation exists. This module is the
//! convention until one does:
//!
//! * Every user-visible string has a stable key here. Field keys are the
//!   config path itself (`gamepad.navi.pointer.deadzone`); everything else
//!   lives under `ui.` (`ui.action.save`, `ui.card.pointer`, …).
//! * [`CATALOG`] is the English source of truth. The field helpers resolve
//!   their displayed label and hover text from it by config path, so the
//!   text on screen and the text in the template cannot drift apart.
//! * Hover text is opt-in (`UX_RULES.md` UX-R-043): an entry has a label and
//!   an optional [`Tip`]. A tip exists only when it states one fact the label
//!   cannot: a side effect, a special value, a consequence, or a constraint.
//!   Every tip carries its [`TipReason`]; `Legacy` marks the pre-2026-11-06
//!   text that page rewrites still have to decide about.
//! * [`en_template_json`] renders the catalog as `locales/en.json`, in the
//!   same `{ label, description?, reason? }` shape as the Noctalia plugin's
//!   `translations/en.json` in this repo. A test keeps the file in sync;
//!   regenerate it with `UPDATE_LOCALES=1 cargo test -p
//!   niri-xmb-config-studio i18n` or `--print-strings`.
//! * To translate later: copy `locales/en.json` to `locales/<lang>.json`,
//!   translate the values, keep the keys. A runtime loader then only has
//!   to look keys up in that file with English fallback — or the same
//!   stable keys can be moved into Fluent `.ftl` files mechanically.

use serde_json::{Map, Value, json};

/// Why a hover tip exists. A tip must name the one fact its label cannot
/// state; `Legacy` is the transitional tag on the existing catalog text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipReason {
    /// The control changes something outside its own value.
    SideEffect,
    /// A special value has a meaning of its own ("0 disables").
    SpecialValue,
    /// The value has a consequence the label cannot show ("needs restart").
    Consequence,
    /// A constraint or range beyond what the widget shows.
    Constraint,
    /// Existing hover text from before UX-R-043. Page rewrites replace it.
    Legacy,
}

impl TipReason {
    /// Every reason, so the template can prove the tag it renders is a
    /// reason the enum knows.
    pub const ALL: [Self; 5] = [
        Self::SideEffect,
        Self::SpecialValue,
        Self::Consequence,
        Self::Constraint,
        Self::Legacy,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SideEffect => "side-effect",
            Self::SpecialValue => "special-value",
            Self::Consequence => "consequence",
            Self::Constraint => "constraint",
            Self::Legacy => "legacy",
        }
    }
}

/// One opt-in hover tip and the reason it exists.
#[derive(Clone, Copy, Debug)]
pub struct Tip {
    pub reason: TipReason,
    pub text: &'static str,
}

/// One display string: stable key, English label, optional hover tip.
pub struct Entry {
    pub key: &'static str,
    pub label: &'static str,
    pub tip: Option<Tip>,
}

/// Catalog entry with no hover tip (`UX_RULES.md` UX-R-043). Page rewrites
/// use it as they drop `Legacy` tips; the current catalog still has one tip
/// per entry.
#[allow(unused_macros)]
macro_rules! e {
    ($key:expr, $label:expr) => {
        Entry {
            key: $key,
            label: $label,
            tip: None,
        }
    };
}

/// Catalog entry with a typed hover tip.
macro_rules! t {
    ($key:expr, $label:expr, $reason:ident, $text:expr) => {
        Entry {
            key: $key,
            label: $label,
            tip: Some(Tip {
                reason: TipReason::$reason,
                text: $text,
            }),
        }
    };
}

mod catalog;

pub use catalog::CATALOG;

/// Replace dynamic path segments with `*`: numeric indices.
pub fn normalize_path(path: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for part in path.split('.') {
        let dynamic = part.parse::<usize>().is_ok()
            || out.iter().map(String::as_str).eq(["gamepad", "popup"]);
        out.push(if dynamic {
            "*".into()
        } else {
            part.to_string()
        });
    }
    out.join(".")
}

/// Catalog entry for a config path, dynamic segments allowed.
pub fn entry_for_path(path: &str) -> Option<&'static Entry> {
    let normalized = normalize_path(path);
    CATALOG.iter().find(|entry| entry.key == normalized)
}

/// First catalog entry with this exact English label.
pub fn entry_for_label(label: &str) -> Option<&'static Entry> {
    CATALOG.iter().find(|entry| entry.label == label)
}

/// Displayed label for a field: catalog by path, else the fallback literal.
pub fn label_for_path<'a>(path: &str, fallback: &'a str) -> &'a str {
    entry_for_path(path).map_or(fallback, |entry| entry.label)
}

/// Displayed label for a `ui.*` key, else the fallback literal.
pub fn label_for_key<'a>(key: &str, fallback: &'a str) -> &'a str {
    CATALOG
        .iter()
        .find(|entry| entry.key == key)
        .map_or(fallback, |entry| entry.label)
}

/// Hover text for a widget: catalog by config path first, then by label.
/// Returns nothing when the entry has no tip, so no widget gets an empty
/// hover card.
pub fn hover_for(path: Option<&str>, label: &str) -> Option<&'static str> {
    path.and_then(entry_for_path)
        .or_else(|| entry_for_label(label))
        .and_then(tip_text)
}

/// Hover text by stable `ui.*` key, for non-field widgets.
pub fn hover_for_key(key: &str) -> Option<&'static str> {
    CATALOG
        .iter()
        .find(|entry| entry.key == key)
        .and_then(tip_text)
}

fn tip_text(entry: &Entry) -> Option<&'static str> {
    entry.tip.map(|tip| tip.text)
}

/// Render the English translation template (`locales/en.json`).
pub fn en_template_json() -> String {
    let messages: Map<String, Value> = CATALOG
        .iter()
        .map(|entry| {
            let mut message = Map::new();
            message.insert("label".into(), json!(entry.label));
            if let Some(tip) = entry.tip {
                debug_assert!(
                    TipReason::ALL.contains(&tip.reason),
                    "unknown tip reason for {}",
                    entry.key
                );
                message.insert("description".into(), json!(tip.text));
                message.insert("reason".into(), json!(tip.reason.as_str()));
            }
            (entry.key.to_string(), Value::Object(message))
        })
        .collect();
    let doc = json!({
        "locale": "en",
        "fallback": "en",
        "messages": Value::Object(messages),
    });
    serde_json::to_string_pretty(&doc).expect("template serializes") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn catalog_keys_are_unique_and_complete() {
        let mut seen = BTreeSet::new();
        for entry in CATALOG {
            assert!(seen.insert(entry.key), "duplicate key {}", entry.key);
            assert!(!entry.label.is_empty(), "empty label for {}", entry.key);
            if let Some(tip) = entry.tip {
                assert!(
                    !tip.text.is_empty(),
                    "empty tip for {}; use e! instead",
                    entry.key
                );
            }
        }
    }

    #[test]
    fn hover_is_opt_in() {
        let without = e!("ui.test.without_tip", "No Tip");
        assert_eq!(tip_text(&without), None);
        let with = t!(
            "ui.test.with_tip",
            "With Tip",
            Constraint,
            "Rounded to whole percent"
        );
        assert_eq!(tip_text(&with), Some("Rounded to whole percent"));
        assert_eq!(with.tip.map(|tip| tip.reason), Some(TipReason::Constraint));
    }

    #[test]
    fn pointer_field_labels_name_their_keys() {
        // The Analog page names each control after its config key; the graph
        // shapes explain themselves, so only the two special values keep a tip.
        for (path, label) in [
            ("gamepad.navi.pointer.stick", "Stick"),
            ("gamepad.navi.pointer.deadzone", "Deadzone"),
            ("gamepad.navi.pointer.curve", "Curve"),
            ("gamepad.navi.pointer.speed", "Speed"),
            ("gamepad.navi.pointer.max_step", "Max Step"),
            ("gamepad.navi.pointer.invert_x", "Invert X"),
            ("gamepad.navi.pointer.invert_y", "Invert Y"),
        ] {
            let entry = entry_for_path(path).expect(path);
            assert_eq!(entry.label, label, "{path}");
        }
        assert_eq!(
            hover_for(Some("gamepad.navi.pointer.max_step"), "Max Step"),
            Some("0 disables the cap")
        );
        assert_eq!(
            hover_for(Some("gamepad.navi.pointer.deadzone"), "Deadzone"),
            None
        );
    }

    #[test]
    fn flydigi_stick_edge_label_resolves_to_its_own_entry() {
        // The FlyDigi row has no config path, so its hover falls back to the
        // first catalog label. "Edge" also names the bar's screen edge, so
        // the label must stay unique.
        let entry = entry_for_path("ui.flydigi.edge").expect("ui.flydigi.edge");
        assert_eq!(entry.label, "Stick Edge");
        assert_eq!(
            entry_for_label("Stick Edge").map(|entry| entry.key),
            Some("ui.flydigi.edge")
        );
        assert_eq!(hover_for(None, "Stick Edge"), None);
    }

    #[test]
    fn flydigi_labels_apply_the_copy_rules() {
        // UX-R-036 keeps the key words where a Space Station proposal
        // renames the concept; UX-R-035 keeps "Mode" where the block
        // heading already names it.
        for (key, label) in [
            ("ui.flydigi.section.sticks", "Stick Curve"),
            ("ui.flydigi.section.motion", "Motion Sensing"),
            ("ui.flydigi.macro_trigger", "Trigger Type"),
            ("ui.flydigi.led_mode", "LED Mode"),
            ("ui.flydigi.round_type", "Round Type"),
            ("ui.flydigi.motor_vibr", "Vibration Limit"),
            ("ui.flydigi.auto_mode", "Mode"),
            ("ui.flydigi.motion_mode", "Mode"),
        ] {
            let entry = entry_for_path(key).expect(key);
            assert_eq!(entry.label, label, "{key}");
        }
    }

    #[test]
    fn dynamic_paths_normalize_to_catalog_keys() {
        assert_eq!(normalize_path("bars.2.output"), "bars.*.output");
        assert_eq!(
            normalize_path("gamepad.navi.modset.2.activator"),
            "gamepad.navi.modset.*.activator"
        );
        assert!(entry_for_path("bars.0.scroll_repeat_ms").is_some());
        assert!(entry_for_path("popup.placements.1.margin").is_some());
    }

    #[test]
    fn catalog_covers_field_paths_used_in_studio_sources() {
        // Scan every crate source file so a widget moved into its own module
        // can never silently drop catalog coverage. Locale data is generated
        // from the catalog and the `i18n` module holds the catalog itself, so
        // both are skipped.
        fn rust_sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("read studio src dir") {
                let path = entry.expect("read studio src entry").path();
                if path.is_dir() {
                    if path.file_name().is_some_and(|name| name == "i18n") {
                        continue;
                    }
                    rust_sources(&path, out);
                } else if path.extension().is_some_and(|ext| ext == "rs")
                    && path.file_name().is_some_and(|name| name != "i18n.rs")
                {
                    out.push(path);
                }
            }
        }
        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut paths = Vec::new();
        rust_sources(&src_dir, &mut paths);
        paths.sort();
        assert!(
            paths.len() > 1,
            "expected several studio sources: {paths:?}"
        );
        let src = paths
            .iter()
            .map(|path| std::fs::read_to_string(path).expect("read studio source"))
            .collect::<Vec<_>>()
            .join("\n");
        // Non-field paths that share a config prefix (maps, model indexing).
        const NON_FIELD: &[&str] = &[
            "gamepad.popup",
            "gamepad.navi",
            "gamepad.navi.bindings",
            "gamepad.navi.xhb",
            "gamepad.navi.modset",
            "gamepad.navi.modset.",
            "gamepad.navi.modset.0.bindings",
            "gamepad.navi.pointer",
            "gamepad.navi.pointer.trigger_",
            "gamepad.navi.pointer.scroll_trigger_",
            "gamepad.navi.pointer.trigger_points",
            "gamepad.navi.pointer.scroll_trigger_points",
            "gamepad.navi.pointer.trigger_deadzone",
            "gamepad.navi.pointer.accel",
            "gamepad.navi.pointer.scroll_accel",
            "popup.placements",
            "gamepad.mode",
            // A modset list path from a patch test fixture, not a field.
            // Path-prefix literals used when building longer paths.
            "gamepad.",
        ];
        let mut missing = Vec::new();
        let mut i = 0;
        let bytes = src.as_bytes();
        while i < bytes.len() {
            if bytes[i] == b'"' {
                let start = i + 1;
                let mut j = start;
                while j < bytes.len() && bytes[j] != b'"' {
                    j += 1;
                }
                let literal = &src[start..j];
                let is_path = literal.contains('.')
                    && !literal.contains(['{', ' ', '/'])
                    && literal.split('.').all(|p| {
                        p.chars()
                            .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit())
                    });
                let fieldish = [
                    "gamepad.",
                    "behavior.",
                    "popup.",
                    "peek.",
                    "animation.",
                    "style.",
                ]
                .iter()
                .any(|prefix| literal.starts_with(prefix))
                    || literal == "theme"
                    || literal == "bars_enabled";
                if is_path && fieldish && !NON_FIELD.contains(&literal) {
                    // Trigger paths are covered concretely, not by format base.
                    if entry_for_path(literal).is_none() {
                        missing.push(literal.to_string());
                    }
                }
                i = j;
            }
            i += 1;
        }
        missing.sort();
        missing.dedup();
        assert!(
            missing.is_empty(),
            "field paths missing from i18n catalog: {missing:?}"
        );
    }

    #[test]
    fn tips_state_function_not_slider_design_notes() {
        // Owner guidance: tooltips say what a setting does. Tuning notes,
        // "snappy" ranges and design rationale belong in the design process,
        // not in the shipped UI.
        const BANNED: &[&str] = &[
            "slider is tuned",
            "slider is centered",
            "slider keeps",
            "slider covers",
            "tuned for",
            "easy to reach",
            "still being tuned",
            "working principle",
            "design principle",
            "snappy 50",
        ];
        for entry in CATALOG {
            let Some(tip) = entry.tip else { continue };
            let text = tip.text.to_lowercase();
            for phrase in BANNED {
                assert!(
                    !text.contains(phrase),
                    "{} tip contains design-rationale wording: {phrase:?}",
                    entry.key
                );
            }
        }
    }

    #[test]
    fn locales_en_json_matches_catalog() {
        let path = format!("{}/locales/en.json", env!("CARGO_MANIFEST_DIR"));
        let expected = en_template_json();
        if std::env::var_os("UPDATE_LOCALES").is_some() {
            std::fs::create_dir_all(format!("{}/locales", env!("CARGO_MANIFEST_DIR")))
                .expect("create locales dir");
            std::fs::write(&path, &expected).expect("write locales/en.json");
            return;
        }
        let actual = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!("read {path}: {error}; regenerate with UPDATE_LOCALES=1 cargo test -p niri-xmb-config-studio i18n")
        });
        assert_eq!(
            actual, expected,
            "locales/en.json is stale; regenerate with UPDATE_LOCALES=1 cargo test -p niri-xmb-config-studio i18n"
        );
    }
}
