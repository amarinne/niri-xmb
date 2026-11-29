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

use std::collections::BTreeSet;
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
        aliases: BTreeSet::new(),
        findings: Vec::new(),
    };
    visitor.visit_file(&file);
    visitor.findings
}

struct ClockVisitor {
    aliases: BTreeSet<String>,
    findings: Vec<Finding>,
}

fn is_clock_type_name(name: &str, aliases: &BTreeSet<String>) -> bool {
    name == "Instant" || name == "SystemTime" || aliases.contains(name)
}

fn collect_use_tree_aliases(tree: &syn::UseTree, aliases: &mut BTreeSet<String>) {
    match tree {
        syn::UseTree::Path(path) => collect_use_tree_aliases(&path.tree, aliases),
        syn::UseTree::Group(group) => {
            for item in &group.items {
                collect_use_tree_aliases(item, aliases);
            }
        }
        syn::UseTree::Rename(rename) => {
            let orig = rename.ident.to_string();
            if is_clock_type_name(&orig, aliases) {
                aliases.insert(rename.rename.to_string());
            }
        }
        syn::UseTree::Name(_) | syn::UseTree::Glob(_) => {}
    }
}

fn type_refers_to_clock(ty: &syn::Type, aliases: &BTreeSet<String>) -> bool {
    match ty {
        syn::Type::Path(type_path) => type_path
            .path
            .segments
            .last()
            .is_some_and(|seg| is_clock_type_name(&seg.ident.to_string(), aliases)),
        syn::Type::Group(group) => type_refers_to_clock(&group.elem, aliases),
        syn::Type::Paren(paren) => type_refers_to_clock(&paren.elem, aliases),
        _ => false,
    }
}

fn collect_aliases_from_items<'a>(
    items: impl IntoIterator<Item = &'a syn::Item>,
    aliases: &mut BTreeSet<String>,
) {
    let mut type_aliases = Vec::new();
    for item in items {
        match item {
            syn::Item::Use(item_use) if !super::is_cfg_test(&item_use.attrs) => {
                collect_use_tree_aliases(&item_use.tree, aliases);
            }
            syn::Item::Type(item_type) if !super::is_cfg_test(&item_type.attrs) => {
                type_aliases.push(item_type);
            }
            _ => {}
        }
    }
    loop {
        let mut changed = false;
        for item_type in &type_aliases {
            let name = item_type.ident.to_string();
            if !aliases.contains(&name) && type_refers_to_clock(&item_type.ty, aliases) {
                aliases.insert(name);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

impl Visit<'_> for ClockVisitor {
    fn visit_file(&mut self, node: &syn::File) {
        let saved = self.aliases.clone();
        collect_aliases_from_items(&node.items, &mut self.aliases);
        syn::visit::visit_file(self, node);
        self.aliases = saved;
    }

    fn visit_item_mod(&mut self, node: &syn::ItemMod) {
        if super::is_cfg_test(&node.attrs) {
            return;
        }
        let saved = self.aliases.clone();
        if let Some((_, items)) = &node.content {
            collect_aliases_from_items(items, &mut self.aliases);
        }
        syn::visit::visit_item_mod(self, node);
        self.aliases = saved;
    }

    fn visit_block(&mut self, node: &syn::Block) {
        let saved = self.aliases.clone();
        let stmt_items = node.stmts.iter().filter_map(|stmt| match stmt {
            syn::Stmt::Item(item) => Some(item),
            _ => None,
        });
        collect_aliases_from_items(stmt_items, &mut self.aliases);
        syn::visit::visit_block(self, node);
        self.aliases = saved;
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
        let reads_now = segments.len() >= 2 && segments.last().is_some_and(|s| s == "now");
        let clock = reads_now
            && segments[..segments.len() - 1]
                .iter()
                .any(|segment| is_clock_type_name(segment, &self.aliases));
        if clock {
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
    fn bad_case_tracks_imported_use_alias() {
        let source = r#"
            use std::time::Instant as Clock;

            fn submitted_at() -> Clock {
                Clock::now()
            }
        "#;
        assert_eq!(check(Path::new(CORE_FILE), source).len(), 1);
    }

    #[test]
    fn bad_case_tracks_grouped_use_alias_and_type_alias() {
        let source = r#"
            use std::time::{Instant as MonoClock};
            type SysClock = std::time::SystemTime;

            fn mono() -> MonoClock {
                MonoClock::now()
            }

            fn wall() -> SysClock {
                SysClock::now()
            }
        "#;
        assert_eq!(check(Path::new(CORE_FILE), source).len(), 2);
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
