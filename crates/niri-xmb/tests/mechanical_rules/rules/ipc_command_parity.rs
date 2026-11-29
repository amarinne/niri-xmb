//! Every `ControlCommand` variant must be parsed, serialized, and exercised in
//! `control_protocol.rs::tests::command_serialization_round_trips`.

use std::collections::BTreeSet;
use std::path::Path;

use syn::visit::Visit;

use super::super::{Finding, Rule};

pub const RULE: Rule = Rule {
    name: "ipc-command-parity",
    check,
};

const IPC_FILE: &str = "crates/niri-xmb/src/control_protocol.rs";

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let relative = path.to_string_lossy().replace('\\', "/");
    if relative != IPC_FILE {
        return Vec::new();
    }
    let file = super::parse(path, source);

    let mut variants = Vec::new();
    for item in &file.items {
        if let syn::Item::Enum(en) = item
            && en.ident == "ControlCommand"
        {
            for variant in &en.variants {
                variants.push((variant.ident.to_string(), super::line_of_spanned(variant)));
            }
        }
    }
    if variants.is_empty() {
        return Vec::new();
    }

    let mut parse_hits = BTreeSet::new();
    let mut roundtrip_hits = BTreeSet::new();
    let mut found_parse = false;
    let mut found_roundtrip = false;

    for item in &file.items {
        match item {
            syn::Item::Fn(func) if func.sig.ident == "parse_command" => {
                found_parse = true;
                collect_control_variants(&func.block, &mut parse_hits);
            }
            syn::Item::Mod(module) if module.ident == "tests" => {
                if let Some((_, items)) = &module.content {
                    for sub in items {
                        if let syn::Item::Fn(func) = sub
                            && func.sig.ident == "command_serialization_round_trips"
                        {
                            found_roundtrip = true;
                            collect_control_variants(&func.block, &mut roundtrip_hits);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let mut findings = Vec::new();
    if !found_parse {
        findings.push(Finding::at(1, "missing `parse_command` in ipc.rs"));
    }
    if !found_roundtrip {
        findings.push(Finding::at(
            1,
            "missing `tests::command_serialization_round_trips` in ipc.rs",
        ));
    }
    for (variant, line) in &variants {
        if found_parse && !parse_hits.contains(variant) {
            findings.push(Finding::at(
                *line,
                format!("ControlCommand::{variant} is not constructed by `parse_command`"),
            ));
        }
        if found_roundtrip && !roundtrip_hits.contains(variant) {
            findings.push(Finding::at(
                *line,
                format!(
                    "ControlCommand::{variant} is missing from `tests::command_serialization_round_trips`"
                ),
            ));
        }
    }
    findings
}

fn collect_control_variants(block: &syn::Block, out: &mut BTreeSet<String>) {
    struct VariantVisitor<'a>(&'a mut BTreeSet<String>);

    impl Visit<'_> for VariantVisitor<'_> {
        fn visit_path(&mut self, node: &syn::Path) {
            let segments: Vec<String> = node
                .segments
                .iter()
                .map(|seg| seg.ident.to_string())
                .collect();
            for pair in segments.windows(2) {
                if pair[0] == "ControlCommand" {
                    self.0.insert(pair[1].clone());
                }
            }
            syn::visit::visit_path(self, node);
        }
    }

    VariantVisitor(out).visit_block(block);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_case_covers_every_variant() {
        let source = r#"
            pub enum ControlCommand { Show, Quit }
            fn parse_command(s: &str) -> Result<ControlCommand, String> {
                match s {
                    "show" => Ok(ControlCommand::Show),
                    _ => Ok(ControlCommand::Quit),
                }
            }
            #[cfg(test)]
            mod tests {
                #[test]
                fn command_serialization_round_trips() {
                    let _ = [ControlCommand::Show, ControlCommand::Quit];
                }
            }
        "#;
        assert!(check(Path::new(IPC_FILE), source).is_empty());
    }

    #[test]
    fn bad_case_flags_missing_roundtrip_variant() {
        let source = r#"
            pub enum ControlCommand { Show, Quit }
            fn parse_command(s: &str) -> Result<ControlCommand, String> {
                match s {
                    "show" => Ok(ControlCommand::Show),
                    _ => Ok(ControlCommand::Quit),
                }
            }
            #[cfg(test)]
            mod tests {
                #[test]
                fn command_serialization_round_trips() {
                    let _ = [ControlCommand::Show];
                }
            }
        "#;
        let findings = check(Path::new(IPC_FILE), source);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("Quit"));
    }
}
