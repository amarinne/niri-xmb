//! Acyclic daemon layer boundaries and root-wildcard ban.
//!
//! Enforces the directional dependency graph established during architectural
//! cleanup:
//!
//! * Non-Wayland daemon modules (`niri`, `ipc`, `subscribe`, `gamepad/*`,
//!   `daemon_core`, `surface_sink`, `panel`, `focus`, `selection`, `drop_plan`,
//!   `drop_transaction`, `drag_preview`, `mirror`, `status`, `wake`) must not
//!   import `crate::wayland` in non-test code.
//! * `panel.rs` must not import `crate::daemon_core` (breaks `daemon_core <-> panel`).
//! * `daemon_core.rs` must not import `crate::input` or `crate::control`.
//! * `subscribe.rs` must not import `crate::ipc` (breaks `ipc <-> subscribe`).
//! * `control.rs` must not import `crate::input` (breaks `control <-> input`).
//! * No crate module in live code may slurp the root namespace via `use crate::*`,
//!   and root daemon modules must not slurp `main.rs` via `use super::*`.

use std::path::Path;

use super::super::{Finding, Rule};
use super::{is_cfg_test, line_of_spanned};

pub const RULE: Rule = Rule {
    name: "daemon-layer-boundaries",
    check,
};

const NO_WAYLAND_MODULES: &[&str] = &[
    "daemon_core.rs",
    "drag_preview.rs",
    "drop_plan.rs",
    "drop_transaction.rs",
    "focus.rs",
    "ipc.rs",
    "mirror.rs",
    "niri.rs",
    "panel.rs",
    "selection.rs",
    "status.rs",
    "subscribe.rs",
    "surface_sink.rs",
    "wake.rs",
];

/// Forbidden `(relative module path under crates/niri-xmb/src/, forbidden crate:: prefix, reason)`.
const FORBIDDEN_IMPORTS: &[(&str, &str, &str)] = &[
    (
        "panel.rs",
        "daemon_core",
        "panel.rs is a lower layer than daemon_core; keep PopupMode and panel predicates in panel.rs",
    ),
    (
        "daemon_core.rs",
        "input",
        "daemon_core.rs must not import input; move shared predicates to panel.rs or daemon_core.rs",
    ),
    (
        "daemon_core.rs",
        "control",
        "daemon_core.rs must not import control; control sits above daemon_core",
    ),
    (
        "subscribe.rs",
        "ipc",
        "subscribe.rs must not import ipc; use niri_xmb::paths for socket_path",
    ),
    (
        "control.rs",
        "input",
        "control.rs must not import input; move shared popup predicates to panel.rs",
    ),
];

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let relative = path.to_string_lossy().replace('\\', "/");
    let daemon_local = relative.strip_prefix("crates/niri-xmb/src/");
    let studio_local = relative.strip_prefix("crates/niri-xmb-config-studio/src/");
    if daemon_local.is_none() && studio_local.is_none() {
        return Vec::new();
    }
    let is_test_file = relative.ends_with("/tests.rs")
        || relative.ends_with("_tests.rs")
        || studio_local.is_some_and(|local| local.starts_with("journey/"));
    if is_test_file {
        return Vec::new();
    }

    let forbid_wayland = daemon_local
        .is_some_and(|local| NO_WAYLAND_MODULES.contains(&local) || local.starts_with("gamepad/"));
    let forbid_root_super_glob = daemon_local.is_some_and(|local| !local.contains('/'));
    let extra_forbidden: Vec<_> = daemon_local
        .map(|local| {
            FORBIDDEN_IMPORTS
                .iter()
                .filter(|(file, _, _)| *file == local)
                .copied()
                .collect()
        })
        .unwrap_or_default();

    let file = super::parse(path, source);
    let mut findings = Vec::new();
    check_items(
        &file.items,
        forbid_wayland,
        forbid_root_super_glob,
        &extra_forbidden,
        &mut findings,
    );
    findings
}

fn check_items(
    items: &[syn::Item],
    forbid_wayland: bool,
    forbid_root_super_glob: bool,
    extra_forbidden: &[(&str, &str, &str)],
    findings: &mut Vec<Finding>,
) {
    for item in items {
        match item {
            syn::Item::Use(item_use) => {
                if is_cfg_test(&item_use.attrs) {
                    continue;
                }
                if has_glob_from(&item_use.tree, "crate") {
                    findings.push(Finding::at(
                        line_of_spanned(item_use),
                        "do not use `use crate::*` in live code; import dependencies explicitly",
                    ));
                }
                if forbid_root_super_glob && has_glob_from(&item_use.tree, "super") {
                    findings.push(Finding::at(
                        line_of_spanned(item_use),
                        "root daemon module must not use `use super::*`; import dependencies explicitly",
                    ));
                }
                let mut prefixes = Vec::new();
                collect_crate_roots(&item_use.tree, None, &mut prefixes);
                for target in prefixes {
                    if forbid_wayland && target == "wayland" {
                        findings.push(Finding::at(
                            line_of_spanned(item_use),
                            "non-Wayland daemon module must not import `crate::wayland`; use `crate::wake` or `niri_xmb::surface`",
                        ));
                    }
                    for (_, forbidden, reason) in extra_forbidden {
                        if target == *forbidden {
                            findings.push(Finding::at(line_of_spanned(item_use), *reason));
                        }
                    }
                }
            }
            syn::Item::Mod(item_mod) => {
                if is_cfg_test(&item_mod.attrs) {
                    continue;
                }
                if let Some((_, nested)) = &item_mod.content {
                    // Inside an inline submodule, `use super::*` imports the enclosing file,
                    // not `main.rs`, while `use crate::*` and layer-boundary bans still apply.
                    check_items(nested, forbid_wayland, false, extra_forbidden, findings);
                }
            }
            _ => {}
        }
    }
}

fn has_glob_from(tree: &syn::UseTree, root: &str) -> bool {
    match tree {
        syn::UseTree::Path(path) if path.ident == root => {
            matches!(&*path.tree, syn::UseTree::Glob(_))
        }
        syn::UseTree::Group(group) => group.items.iter().any(|item| has_glob_from(item, root)),
        _ => false,
    }
}

fn collect_crate_roots(tree: &syn::UseTree, prev: Option<&str>, out: &mut Vec<String>) {
    match tree {
        syn::UseTree::Path(path) => {
            let ident = path.ident.to_string();
            if prev == Some("crate") || prev == Some("super") {
                out.push(ident);
            } else if ident == "crate" || ident == "super" {
                collect_crate_roots(&path.tree, Some(&ident), out);
            }
        }
        syn::UseTree::Name(name) => {
            if prev == Some("crate") || prev == Some("super") {
                out.push(name.ident.to_string());
            }
        }
        syn::UseTree::Rename(rename) => {
            if prev == Some("crate") || prev == Some("super") {
                out.push(rename.ident.to_string());
            }
        }
        syn::UseTree::Group(group) => {
            for item in &group.items {
                collect_crate_roots(item, prev, out);
            }
        }
        syn::UseTree::Glob(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_case_uses_wake_and_surface() {
        let src = "use crate::wake::WakeHandle;\nuse niri_xmb::surface::PopupInput;\n";
        assert!(check(Path::new("crates/niri-xmb/src/niri.rs"), src).is_empty());
        assert!(check(Path::new("crates/niri-xmb/src/daemon_core.rs"), src).is_empty());
    }

    #[test]
    fn bad_case_flags_wayland_in_non_wayland_module() {
        let src = "use crate::wayland::WakeHandle;\n";
        let findings = check(Path::new("crates/niri-xmb/src/niri.rs"), src);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("crate::wayland"));
    }

    #[test]
    fn bad_case_flags_broken_cycles() {
        assert_eq!(
            check(
                Path::new("crates/niri-xmb/src/panel.rs"),
                "use crate::daemon_core::PopupMode;\n"
            )
            .len(),
            1
        );
        assert_eq!(
            check(
                Path::new("crates/niri-xmb/src/subscribe.rs"),
                "use crate::{config::PopupVerb, ipc};\n"
            )
            .len(),
            1
        );
        assert_eq!(
            check(
                Path::new("crates/niri-xmb/src/daemon_core.rs"),
                "use crate::input;\n"
            )
            .len(),
            1
        );
    }

    #[test]
    fn bad_case_flags_root_wildcards() {
        assert_eq!(
            check(
                Path::new("crates/niri-xmb-config-studio/src/ui.rs"),
                "use crate::*;\n"
            )
            .len(),
            1
        );
        assert_eq!(
            check(
                Path::new("crates/niri-xmb/src/control.rs"),
                "use super::*;\n"
            )
            .len(),
            1
        );
        assert!(
            check(
                Path::new("crates/niri-xmb/src/wayland/panels.rs"),
                "use super::*;\n"
            )
            .is_empty()
        );
        assert_eq!(
            check(
                Path::new("crates/niri-xmb-config-studio/src/ui.rs"),
                "mod inline_live { use crate::*; }\n#[cfg(test)] mod tests { use crate::*; }\n"
            )
            .len(),
            1
        );
    }
}
