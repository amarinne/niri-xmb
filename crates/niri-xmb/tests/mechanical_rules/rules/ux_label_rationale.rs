//! Studio text states facts, not design rationale.
//!
//! UX_RULES.md UX-R-012 (owner, 2026-10-31): "remove these texts they are
//! slop. those are current working principles i outline while designing,
//! not meant to be written out." AGENTS.md: labels and tooltips state facts
//! about a field. This is a heuristic: it flags string literals in studio
//! code (labels, tooltips, the i18n catalog, `format!` text) that contain a
//! rationale phrase. Review still owns prose quality. A literal that uses a
//! phrase as a fact goes, verbatim, into `ux_label_rationale_allow.txt`.

use std::path::Path;

use super::super::{Finding, Rule};
use super::Node;

pub const RULE: Rule = Rule {
    name: "ux-label-rationale",
    check,
};

/// Lower-case phrases that introduce a reason, a recommendation, or a
/// design note. The last group repeats the i18n test's catalog phrases so
/// they also cover text outside the catalog.
const PHRASES: &[&str] = &[
    "because",
    "so that",
    "in order to",
    "to avoid",
    "we recommend",
    "recommended",
    "this keeps",
    "this lets",
    "this ensures",
    "designed to",
    "on purpose",
    "for safety",
    "slider is tuned",
    "slider is centered",
    "slider keeps",
    "slider covers",
    "tuned for",
    "easy to reach",
    "still being tuned",
    "working principle",
    "design principle",
];

const ALLOW: &str = include_str!("ux_label_rationale_allow.txt");

fn allowed() -> impl Iterator<Item = &'static str> {
    ALLOW
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
}

/// The first phrase in `text` that starts and ends on a word boundary.
fn rationale_phrase(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    PHRASES.iter().copied().find(|phrase| {
        lower.match_indices(phrase).any(|(start, _)| {
            let before = lower[..start].chars().next_back();
            let after = lower[start + phrase.len()..].chars().next();
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        })
    })
}

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    if super::studio_local(path).is_none() {
        return Vec::new();
    }
    let file = super::parse(path, source);
    let mut findings = Vec::new();
    super::walk_live_code(&file, |_, node| {
        let Node::Lit(literal) = node else {
            return;
        };
        let text = literal.value();
        if let Some(phrase) = rationale_phrase(&text)
            && !allowed().any(|line| line == text)
        {
            findings.push(Finding::at(
                super::line_of_spanned(literal),
                format!(
                    "text {text:?} contains the rationale phrase {phrase:?}; state what the control does (UX-R-012)"
                ),
            ));
        }
    });
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "crates/niri-xmb-config-studio/src/sections/example.rs";

    #[test]
    fn good_case_states_a_fact() {
        let source = r#"
            fn row(ui: &mut Ui) {
                ui.label("Deadzone").on_hover_text("Stick travel ignored around the centre, in percent.");
            }
        "#;
        assert!(check(Path::new(PAGE), source).is_empty());
    }

    #[test]
    fn bad_case_explains_the_design() {
        let source = r#"
            fn row(ui: &mut Ui) {
                ui.label("Rate").on_hover_text("The slider keeps 50-200 ms easy to reach.");
                ui.label(format!("{} ms, recommended because it feels snappy", rate));
                e!("ui.x", "X", "Off by default to avoid accidental presses.");
            }
        "#;
        assert_eq!(check(Path::new(PAGE), source).len(), 3);
    }

    #[test]
    fn word_boundaries_and_comments_are_respected() {
        let source = r#"
            /// Shown because the owner asked: comments are not UI text.
            fn row(ui: &mut Ui) { ui.label("Unrecommendedness"); }
        "#;
        assert!(check(Path::new(PAGE), source).is_empty());
    }
}
