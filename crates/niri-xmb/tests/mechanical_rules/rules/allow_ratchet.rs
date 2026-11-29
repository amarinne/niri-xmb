//! Reject `dead_code` and `clippy::too_many_arguments` allow attributes
//! across the workspace using the Rust AST.
//!
//! Covers inner (`#![...]`) and outer (`#[...]`) attributes on files, modules,
//! items, expressions, and blocks, including combined lists and `cfg_attr`
//! wrappers. Comments and string literals are ignored by AST parsing.

use std::path::Path;

use syn::punctuated::Punctuated;
use syn::visit::Visit;

use super::super::{Finding, Rule};

pub const RULE: Rule = Rule {
    name: "allow-ratchet",
    check,
};

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let file = super::parse(path, source);
    let mut visitor = AllowVisitor {
        findings: Vec::new(),
    };
    visitor.visit_file(&file);
    visitor.findings
}

struct AllowVisitor {
    findings: Vec<Finding>,
}

impl Visit<'_> for AllowVisitor {
    fn visit_attribute(&mut self, node: &syn::Attribute) {
        let line = super::line_of_spanned(node);
        inspect_meta(&node.meta, line, &mut self.findings);
    }
}

fn inspect_meta(meta: &syn::Meta, fallback_line: usize, findings: &mut Vec<Finding>) {
    let syn::Meta::List(list) = meta else {
        return;
    };
    if list.path.is_ident("allow") {
        let Ok(nested) =
            list.parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
        else {
            return;
        };
        for item in &nested {
            if let Some(lint) = disallowed_lint(item.path()) {
                let line = super::line_of_spanned(item);
                let line = if line == 0 { fallback_line } else { line };
                findings.push(Finding::at(
                    line,
                    format!("disallowed lint suppression `{lint}` in allow attribute"),
                ));
            }
        }
    } else if list.path.is_ident("cfg_attr") {
        let Ok(nested) =
            list.parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
        else {
            return;
        };
        for attr_meta in nested.iter().skip(1) {
            inspect_meta(attr_meta, fallback_line, findings);
        }
    }
}

fn disallowed_lint(path: &syn::Path) -> Option<&'static str> {
    let segments: Vec<String> = path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect();
    match segments.as_slice() {
        [single] if single == "dead_code" => Some("dead_code"),
        [prefix, lint] if prefix == "clippy" && lint == "too_many_arguments" => {
            Some("clippy::too_many_arguments")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_FILE: &str = "crates/niri-xmb/src/example.rs";

    #[test]
    fn bad_case_plain_allows() {
        let dead = concat!("#[", "allow(dead_code)]\nfn unused() {}");
        let findings = check(Path::new(TEST_FILE), dead);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("dead_code"));

        let args = concat!(
            "#[",
            "allow(clippy::too_many_arguments)]\nfn many(a: u8, b: u8) { let _ = (a, b); }"
        );
        let findings = check(Path::new(TEST_FILE), args);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("clippy::too_many_arguments"));
    }

    #[test]
    fn bad_case_crate_level_and_block_inner_allows() {
        let source = concat!(
            "#![",
            "allow(dead_code)]\n",
            "fn f() {\n",
            "    {#![",
            "allow(clippy::too_many_arguments)]}\n",
            "}\n",
        );
        let findings = check(Path::new(TEST_FILE), source);
        assert_eq!(findings.len(), 2);
        assert!(findings[0].message.contains("dead_code"));
        assert!(findings[1].message.contains("clippy::too_many_arguments"));
    }

    #[test]
    fn bad_case_combined_allow_list() {
        let source = concat!(
            "#[",
            "allow(unused, dead_code, clippy::too_many_arguments)]\n",
            "fn f() {}\n",
        );
        let findings = check(Path::new(TEST_FILE), source);
        assert_eq!(findings.len(), 2);
        assert!(findings[0].message.contains("dead_code"));
        assert!(findings[1].message.contains("clippy::too_many_arguments"));
    }

    #[test]
    fn bad_case_cfg_attr_nested_allow() {
        let source = concat!(
            "#[cfg_attr(test, ",
            "allow(dead_code))]\n",
            "#[cfg_attr(unix, cfg_attr(debug_assertions, ",
            "allow(unused, clippy::too_many_arguments)))]\n",
            "fn f() {}\n",
        );
        let findings = check(Path::new(TEST_FILE), source);
        assert_eq!(findings.len(), 2);
        assert!(findings[0].message.contains("dead_code"));
        assert!(findings[1].message.contains("clippy::too_many_arguments"));
    }

    #[test]
    fn good_case_ignores_comments_strings_and_other_allows() {
        let source = concat!(
            "// #[",
            "allow(dead_code)]\n",
            "/* #[",
            "allow(clippy::too_many_arguments)] */\n",
            "#[allow(unused_variables)]\n",
            "fn f() {\n",
            "    let _s = \"#[",
            "allow(dead_code)] #[",
            "allow(clippy::too_many_arguments)]\";\n",
            "}\n",
        );
        assert!(check(Path::new(TEST_FILE), source).is_empty());
    }
}
