//! Warning, validation, and error text never takes layout space.
//!
//! UX_RULES.md UX-R-001 (owner, 2026-11-05): "any warning texts should be a
//! hover card. it should never appear inline and morph ui." The studio shows
//! such text only through the shared hover helper (`WARNING_HELPERS`), which
//! paints a fixed marker or border and puts the message in a hover card.
//!
//! The rule fails closed. Outside a helper it flags:
//! - text coloured with the warning palette (`.color(WARN | ERROR)`,
//!   `colored_label(WARN | ERROR, ..)`);
//! - a `label`, `Label::new`, or `RichText::new` whose text comes from a
//!   value named `error`, `warning`, or `*_error` (`ui.label(&error.message)`).
//!
//! Painted text (`painter.text`) and stroke colours do not allocate layout,
//! so they are not checked here; the runtime lint `ux_warning_keeps_layout`
//! checks the layout itself.

use std::path::Path;

use super::super::{Finding, Rule};
use super::{Known, Node};

pub const RULE: Rule = Rule {
    name: "ux-inline-warning",
    check,
};

/// Functions that may draw warning text: the shared hover helper.
/// `(file under the studio src/, function)`.
pub const WARNING_HELPERS: &[(&str, &str)] = &[("widgets.rs", "warn_hover")];

/// Text that is always drawn in the same place, where only the colour
/// shows a state, so a change never moves the layout.
/// `(file, function, what the colour shows)`.
pub const STATUS_COLOUR_SITES: &[(&str, &str, &str)] = &[
    (
        "main.rs",
        "change_row",
        "Changes popover: a removed key's new value",
    ),
    (
        "sections/keyboard.rs",
        "keymap_toolbar",
        "binding count, or \"config error\" in the same slot with the error on hover",
    ),
    (
        "sections/keyboard.rs",
        "keymap_row",
        "duplicate or shadowed binding source cell",
    ),
    ("flydigi/status.rs", "slot_bar", "unsaved slot state label"),
    (
        "flydigi/status.rs",
        "write_bar",
        "title of the write confirmation the owner asked for (UX-77)",
    ),
];

/// Palette constants that colour warnings and errors.
const WARNING_COLOURS: &[&str] = &["WARN", "ERROR"];

/// Existing inline warnings, each tracked by an issue label. Remove an entry
/// when its function moves to the hover helper.
pub const KNOWN_VIOLATIONS: &[Known] = &[
    Known {
        file: "bindings/activator.rs",
        function: "modset_activator_field",
        issue: "UXF-3 modset activator note under the chips (owner screenshot 2026-11-05)",
    },
    Known {
        file: "bindings/combo.rs",
        function: "dock_combo",
        issue: "UXF-3 combo error in the dock",
    },
    Known {
        file: "bindings/popup.rs",
        function: "studio_key_warning",
        issue: "UXF-3 unreadable-key warning under the popup key list",
    },
    Known {
        file: "controller/pods.rs",
        function: "pull_shape_fields",
        issue: "UXF-3 curve point error under the Analog fields",
    },
    Known {
        file: "controller.rs",
        function: "controller_stage_header",
        issue: "UXF-3 live input error in the controller header",
    },
    Known {
        file: "flydigi/macros.rs",
        function: "macros_card",
        issue: "UXF-3 macro step error",
    },
    Known {
        file: "flydigi/profile.rs",
        function: "profile_card",
        issue: "UXF-3 FlyDigi profile errors",
    },
    Known {
        file: "flydigi/status.rs",
        function: "status_card",
        issue: "UXF-3 FlyDigi device error",
    },
    Known {
        file: "main.rs",
        function: "show_field_error",
        issue: "UXF-3 field error under the input",
    },
    Known {
        file: "main.rs",
        function: "show_exact_field_error",
        issue: "UXF-3 field error under the input",
    },
    Known {
        file: "main.rs",
        function: "show_errors_for_prefix",
        issue: "UXF-3 field errors under a group",
    },
    Known {
        file: "preview.rs",
        function: "popup_preview_meta",
        issue: "UXF-3 simulated-urgent note under the preview",
    },
    Known {
        file: "preview.rs",
        function: "live_xmb_preview",
        issue: "UXF-3 preview render error and theme note",
    },
    Known {
        file: "ui.rs",
        function: "error_banner",
        issue: "UXF-3 error banner above the page",
    },
    Known {
        file: "ui.rs",
        function: "input_banner",
        issue: "UXF-3 daemon-down / no-input banner above the page",
    },
];

fn is_warning_colour(name: &str) -> bool {
    WARNING_COLOURS.contains(&name)
}

fn is_warning_value(name: &str) -> bool {
    ["error", "errors", "warning", "warnings"]
        .iter()
        .any(|word| name == *word || name.ends_with(&format!("_{word}")))
}

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let Some(local) = super::studio_local(path) else {
        return Vec::new();
    };
    let file = super::parse(path, source);
    let mut hits = Vec::new();
    super::walk_live_code(&file, |function, node| {
        if WARNING_HELPERS
            .iter()
            .any(|(file, helper)| *file == local && *helper == function)
            || STATUS_COLOUR_SITES
                .iter()
                .any(|(file, site, _)| *file == local && *site == function)
        {
            return;
        }
        let Node::Expr(expr) = node else {
            return;
        };
        let line = super::line_of_spanned(expr);
        let message = match expr {
            syn::Expr::MethodCall(call)
                if call.method == "color"
                    && call.args.len() == 1
                    && super::mentions(&call.args[0], is_warning_colour) =>
            {
                Some("text in a warning colour")
            }
            syn::Expr::MethodCall(call)
                if call.method == "colored_label"
                    && call
                        .args
                        .first()
                        .is_some_and(|colour| super::mentions(colour, is_warning_colour)) =>
            {
                Some("a label in a warning colour")
            }
            syn::Expr::MethodCall(call)
                if call.method == "label"
                    && call
                        .args
                        .first()
                        .is_some_and(|text| super::mentions(text, is_warning_value)) =>
            {
                Some("a label that shows an error or warning value")
            }
            syn::Expr::Call(call)
                if is_text_constructor(&call.func)
                    && call
                        .args
                        .first()
                        .is_some_and(|text| super::mentions(text, is_warning_value)) =>
            {
                Some("a text widget that shows an error or warning value")
            }
            _ => None,
        };
        if let Some(message) = message {
            hits.push((
                function.to_string(),
                Finding::at(
                    line,
                    format!(
                        "{message} takes layout space; show it with widgets::warn_hover (UX-R-001)"
                    ),
                ),
            ));
        }
    });
    super::apply_known(&local, KNOWN_VIOLATIONS, hits, RULE.name)
}

/// `RichText::new` or `Label::new`, with or without a path prefix.
fn is_text_constructor(func: &syn::Expr) -> bool {
    let syn::Expr::Path(path) = func else {
        return false;
    };
    let segments: Vec<_> = path
        .path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect();
    matches!(
        segments.as_slice(),
        [.., kind, new] if new == "new" && (kind == "RichText" || kind == "Label")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "crates/niri-xmb-config-studio/src/sections/example.rs";

    fn findings(source: &str) -> usize {
        check(Path::new(PAGE), source).len()
    }

    #[test]
    fn good_case_routes_the_message_through_the_helper() {
        let source = r#"
            fn row(ui: &mut Ui, rect: Rect, error: &str) {
                crate::widgets::warn_hover(ui, rect, error);
                ui.label(RichText::new("Deadzone").color(TEXT_DIM));
            }
        "#;
        assert_eq!(findings(source), 0);
    }

    #[test]
    fn bad_case_warning_coloured_label() {
        let source = r#"
            fn row(ui: &mut Ui, text: &str) {
                ui.label(RichText::new(text).size(10.0).color(ERROR));
                ui.label(RichText::new(text).color(if bad { WARN } else { TEXT }));
                ui.colored_label(crate::ERROR, text);
            }
        "#;
        assert_eq!(findings(source), 3);
    }

    #[test]
    fn bad_case_label_shows_an_error_value() {
        let source = r#"
            fn row(ui: &mut Ui, live: &Live, point_error: &str) {
                ui.label(&live.error);
                ui.add(egui::Label::new(point_error));
                ui.label(format!("failed: {error}"));
            }
        "#;
        assert_eq!(findings(source), 3);
    }

    #[test]
    fn helper_and_test_code_are_allowed() {
        let helper = r#"
            pub fn warn_hover(ui: &mut Ui, rect: Rect, message: &str) {
                ui.label(RichText::new(message).color(WARN));
            }
        "#;
        let path = Path::new("crates/niri-xmb-config-studio/src/widgets.rs");
        assert!(check(path, helper).is_empty());
        let test = r#"
            #[cfg(test)]
            mod tests { fn t(ui: &mut Ui) { ui.label(RichText::new("x").color(ERROR)); } }
        "#;
        assert_eq!(findings(test), 0);
    }

    #[test]
    fn known_entries_name_real_files() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../niri-xmb-config-studio/src");
        for entry in KNOWN_VIOLATIONS {
            assert!(src.join(entry.file).is_file(), "{} is gone", entry.file);
        }
        for (file, _) in WARNING_HELPERS {
            assert!(src.join(file).is_file(), "{file} is gone");
        }
        for (file, _, _) in STATUS_COLOUR_SITES {
            assert!(src.join(file).is_file(), "{file} is gone");
        }
    }
}
