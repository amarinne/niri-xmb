//! Core logic takes time as a parameter; it never reads the ambient clock.
//!
//! INTERACTION_DESIGN.md asks for a pure drop planner, and the drop
//! transaction's own tests already pass `now` into `reconcile` and
//! `record_action_result`. `submit` was the last core call site reading
//! `Instant::now`; it now takes `now` from the event loop.
//!
//! "Core" is the state and planning layer that tests drive directly. Runtime
//! services (navi tracker, subscription hub, event loop) own the clock and are
//! not listed here. `anim.rs` is also excluded: `Animator::advance(dt)` is the
//! tested pure step, and `Animator::tick` is the single clock boundary above
//! it.

use std::path::Path;

use syn::visit::Visit;

use super::super::{Finding, Rule};

pub const RULE: Rule = Rule {
    name: "core-ambient-clock",
    check,
};

const CORE: &[&str] = &[
    "crates/niri-xmb/src/control.rs",
    "crates/niri-xmb/src/daemon_core.rs",
    "crates/niri-xmb/src/drop_plan.rs",
    "crates/niri-xmb/src/focus.rs",
    "crates/niri-xmb/src/gamepad/context.rs",
    "crates/niri-xmb/src/gamepad/navi.rs",
    "crates/niri-xmb/src/input.rs",
    "crates/niri-xmb/src/model.rs",
    "crates/niri-xmb/src/config/",
    "crates/niri-xmb/src/selection.rs",
    "crates/niri-xmb/src/wire.rs",
    "crates/niri-xmb/src/panel.rs",
    "crates/niri-xmb/src/drop_transaction.rs",
];

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let relative = path.to_string_lossy().replace('\\', "/");
    // A `tests.rs` file is a `#[cfg(test)] mod tests;` declared in its parent.
    if relative.ends_with("/tests.rs") || !CORE.iter().any(|core| relative.starts_with(core)) {
        return Vec::new();
    }
    let file = super::parse(path, source);
    let mut visitor = ClockVisitor {
        findings: Vec::new(),
    };
    visitor.visit_file(&file);
    visitor.findings
}

struct ClockVisitor {
    findings: Vec<Finding>,
}

impl Visit<'_> for ClockVisitor {
    fn visit_item_mod(&mut self, node: &syn::ItemMod) {
        if super::is_cfg_test(&node.attrs) {
            return;
        }
        syn::visit::visit_item_mod(self, node);
    }

    fn visit_item_fn(&mut self, node: &syn::ItemFn) {
        if super::is_cfg_test(&node.attrs) {
            return;
        }
        syn::visit::visit_item_fn(self, node);
    }

    fn visit_expr_path(&mut self, node: &syn::ExprPath) {
        let segments: Vec<String> = node
            .path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        let clock = segments
            .iter()
            .any(|segment| segment == "Instant" || segment == "SystemTime");
        let reads_now = segments.last().is_some_and(|segment| segment == "now");
        if clock && reads_now {
            self.findings.push(Finding::at(
                super::line_of_spanned(node),
                "read the clock at the event-loop boundary and pass `now` in; core logic must stay deterministic",
            ));
        }
        syn::visit::visit_expr_path(self, node);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CORE_FILE: &str = "crates/niri-xmb/src/drop_transaction.rs";

    #[test]
    fn good_case_takes_time_as_a_parameter() {
        let source = r#"
            fn elapsed(now: std::time::Instant, then: std::time::Instant) -> u128 {
                now.duration_since(then).as_millis()
            }
        "#;
        assert!(check(Path::new(CORE_FILE), source).is_empty());
    }

    #[test]
    fn bad_case_reads_the_ambient_clock() {
        let source = r#"
            fn submitted_at() -> std::time::Instant {
                std::time::Instant::now()
            }
        "#;
        assert_eq!(check(Path::new(CORE_FILE), source).len(), 1);
    }

    #[test]
    fn test_modules_may_read_the_clock() {
        let source = r#"
            fn submitted_at(now: std::time::Instant) -> std::time::Instant { now }

            #[cfg(test)]
            mod tests {
                #[test]
                fn fixture() {
                    let _now = std::time::Instant::now();
                }
            }
        "#;
        assert!(check(Path::new(CORE_FILE), source).is_empty());
    }

    #[test]
    fn core_directories_are_scanned_except_their_tests_file() {
        let source = r#"
            fn tick() -> std::time::Instant { std::time::Instant::now() }
        "#;
        let module = Path::new("crates/niri-xmb/src/config/validate.rs");
        let tests = Path::new("crates/niri-xmb/src/config/tests.rs");
        assert_eq!(check(module, source).len(), 1);
        assert!(check(tests, source).is_empty());
    }

    #[test]
    fn non_core_files_are_not_scanned() {
        let source = r#"
            fn tick() -> std::time::Instant { std::time::Instant::now() }
        "#;
        assert!(check(Path::new("crates/niri-xmb/src/main.rs"), source).is_empty());
    }
}
