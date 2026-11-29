//! The `niri-xmb` binary imports shared library modules from `niri_xmb::*`
//! instead of redeclaring them with `mod` or `#[path = ...]`.
//!
//! Redeclaring a library module inside the binary compiles it twice, runs its
//! tests twice, creates distinct Rust types for the same structs, and forces
//! `dead_code` suppressions on library APIs used only by the config studio.

use std::collections::BTreeSet;
use std::path::Path;

use super::super::{Finding, Rule};
use super::line_of_spanned;

pub const RULE: Rule = Rule {
    name: "bin-no-lib-redeclare",
    check,
};

const LIB_SOURCE: &str = include_str!("../../../src/lib.rs");

fn lib_modules(lib_source: &str) -> BTreeSet<String> {
    let file = super::parse(Path::new("crates/niri-xmb/src/lib.rs"), lib_source);
    file.items
        .into_iter()
        .filter_map(|item| match item {
            syn::Item::Mod(item_mod) if item_mod.content.is_none() => {
                Some(item_mod.ident.to_string())
            }
            _ => None,
        })
        .collect()
}

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    check_with_lib(path, source, LIB_SOURCE)
}

fn check_with_lib(path: &Path, source: &str, lib_source: &str) -> Vec<Finding> {
    let relative = path.to_string_lossy().replace('\\', "/");
    if !relative.starts_with("crates/niri-xmb/src/") {
        return Vec::new();
    }
    let file = super::parse(path, source);
    let mut findings = Vec::new();

    // No non-test `#[path = ...]` module includes in `niri-xmb/src/` (prevents
    // dual compilation of one source file under two module paths).
    for item in &file.items {
        let syn::Item::Mod(item_mod) = item else {
            continue;
        };
        if item_mod.content.is_some() || super::is_cfg_test(&item_mod.attrs) {
            continue;
        }
        if let Some(attr) = item_mod
            .attrs
            .iter()
            .find(|attr| attr.path().is_ident("path"))
        {
            findings.push(Finding::at(
                line_of_spanned(attr),
                format!(
                    "avoid #[path = ...] on `mod {}`; declare shared modules once in lib.rs and import from `niri_xmb`",
                    item_mod.ident
                ),
            ));
        }
    }

    // `main.rs` must not redeclare any module already compiled into `lib.rs`.
    if relative == "crates/niri-xmb/src/main.rs" {
        let lib_mods = lib_modules(lib_source);
        for item in &file.items {
            let syn::Item::Mod(item_mod) = item else {
                continue;
            };
            if item_mod.content.is_some() {
                continue;
            }
            let name = item_mod.ident.to_string();
            if lib_mods.contains(&name) {
                findings.push(Finding::at(
                    line_of_spanned(item_mod),
                    format!(
                        "`mod {name};` redeclares a module already exported by lib.rs; import `niri_xmb::{name}` instead"
                    ),
                ));
            }
        }
    }

    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_case_imports_library_module() {
        let lib = "pub mod flydigi;\npub mod config;\n";
        let main = "mod cli;\nuse niri_xmb::{config, flydigi};\n";
        assert!(check_with_lib(Path::new("crates/niri-xmb/src/main.rs"), main, lib).is_empty());
    }

    #[test]
    fn bad_case_flags_redeclared_lib_module_in_main() {
        let lib = "pub mod flydigi;\n";
        let main = "mod flydigi;\n";
        let findings = check_with_lib(Path::new("crates/niri-xmb/src/main.rs"), main, lib);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("niri_xmb::flydigi"));
    }

    #[test]
    fn bad_case_flags_path_attribute_dual_include() {
        let lib = "pub mod pad_probe;\n";
        let file = "#[path = \"gamepad/shared.rs\"]\npub mod pad_probe;\n";
        let findings = check_with_lib(Path::new("crates/niri-xmb/src/lib.rs"), file, lib);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("#[path"));
    }
}
