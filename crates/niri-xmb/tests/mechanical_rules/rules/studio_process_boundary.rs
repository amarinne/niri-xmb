//! Studio subprocess spawns stay at the dedicated I/O boundaries (`model.rs`
//! for daemon CLI save/restart/load, `changes.rs` for `xdg-open`).
//!
//! Spawning `Command::new` directly from UI widgets creates unreaped child
//! processes and bypasses the control socket. Existing sites are tracked in
//! `KNOWN_VIOLATIONS` and may only shrink.

use std::path::Path;

use super::super::{Finding, Rule};
use super::{Known, Node, apply_known, line_of_spanned, studio_local, walk_live_code};

pub const RULE: Rule = Rule {
    name: "studio-process-boundary",
    check,
};

const ALLOWED_FILES: &[&str] = &["model.rs", "changes.rs"];

const KNOWN_VIOLATIONS: &[Known] = &[Known {
    file: "preview.rs",
    function: "preview_click",
    issue: "SLICE-4",
}];

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let Some(local) = studio_local(path) else {
        return Vec::new();
    };
    if local.starts_with("journey/")
        || local.ends_with("/tests.rs")
        || local.ends_with("_tests.rs")
        || ALLOWED_FILES.contains(&local.as_str())
    {
        return Vec::new();
    }
    let file = super::parse(path, source);
    let mut hits = Vec::new();
    walk_live_code(&file, |function, node| {
        let Node::Expr(syn::Expr::Path(expr_path)) = node else {
            return;
        };
        let segments: Vec<String> = expr_path
            .path
            .segments
            .iter()
            .map(|seg| seg.ident.to_string())
            .collect();
        let is_command_new = segments
            .windows(2)
            .any(|pair| pair[0] == "Command" && pair[1] == "new");
        if is_command_new {
            hits.push((
                function.to_string(),
                Finding::at(
                    line_of_spanned(expr_path),
                    "subprocess spawns belong in model.rs or changes.rs, or use the control socket",
                ),
            ));
        }
    });
    apply_known(&local, KNOWN_VIOLATIONS, hits, RULE.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_case_allows_model_and_changes() {
        let source = r#"
            fn run() {
                let _ = std::process::Command::new("niri-xmb");
            }
        "#;
        assert!(
            check(
                Path::new("crates/niri-xmb-config-studio/src/model.rs"),
                source
            )
            .is_empty()
        );
        assert!(
            check(
                Path::new("crates/niri-xmb-config-studio/src/changes.rs"),
                source
            )
            .is_empty()
        );
    }

    #[test]
    fn bad_case_flags_command_new_in_ui_module() {
        let source = r#"
            fn clicked() {
                let _ = Command::new("niri-xmb").spawn();
            }
        "#;
        let path = Path::new("crates/niri-xmb-config-studio/src/sections/popup.rs");
        assert_eq!(check(path, source).len(), 1);
    }
}
