//! Signed numeric clap arguments must opt into `allow_negative_numbers = true`.
//!
//! AGENTS.md, "Adding a control command": any numeric arg that may be negative
//! (deltas, offsets, coordinates) needs `#[arg(long, allow_negative_numbers = true)]`
//! in clap, or `-1` fails with "unexpected argument".

use std::path::Path;

use syn::visit::Visit;

use super::super::{Finding, Rule};

pub const RULE: Rule = Rule {
    name: "cli-signed-arg-negative",
    check,
};

const CLI_PREFIX: &str = "crates/niri-xmb/src/";

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let relative = path.to_string_lossy().replace('\\', "/");
    if !relative.starts_with(CLI_PREFIX) || relative.ends_with("/tests.rs") {
        return Vec::new();
    }
    let file = super::parse(path, source);
    let mut visitor = ClapVisitor {
        findings: Vec::new(),
    };
    visitor.visit_file(&file);
    visitor.findings
}

struct ClapVisitor {
    findings: Vec<Finding>,
}

fn has_clap_derive(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("derive") {
            return false;
        }
        let Ok(list) = attr.meta.require_list() else {
            return false;
        };
        list.tokens.clone().into_iter().any(|token| {
            matches!(
                token,
                proc_macro2::TokenTree::Ident(ident)
                    if matches!(ident.to_string().as_str(), "Parser" | "Subcommand" | "Args")
            )
        })
    })
}

fn is_signed_numeric(ty: &syn::Type) -> bool {
    let syn::Type::Path(path) = ty else {
        return false;
    };
    let Some(last) = path.path.segments.last() else {
        return false;
    };
    match last.ident.to_string().as_str() {
        "i8" | "i16" | "i32" | "i64" | "isize" | "f32" | "f64" => true,
        "Option" | "Vec" => {
            if let syn::PathArguments::AngleBracketed(args) = &last.arguments {
                args.args
                    .iter()
                    .any(|arg| matches!(arg, syn::GenericArgument::Type(inner) if is_signed_numeric(inner)))
            } else {
                false
            }
        }
        _ => false,
    }
}

fn allows_negative_numbers(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("arg") {
            return false;
        }
        let Ok(list) = attr.meta.require_list() else {
            return false;
        };
        let mut tokens = list.tokens.clone().into_iter().peekable();
        while let Some(token) = tokens.next() {
            if let proc_macro2::TokenTree::Ident(ident) = token
                && ident == "allow_negative_numbers"
            {
                match tokens.peek() {
                    Some(proc_macro2::TokenTree::Punct(p)) if p.as_char() == '=' => {
                        tokens.next();
                        if matches!(
                            tokens.next(),
                            Some(proc_macro2::TokenTree::Ident(val)) if val == "true"
                        ) {
                            return true;
                        }
                    }
                    _ => return true,
                }
            }
        }
        false
    })
}

fn check_fields(fields: &syn::Fields, findings: &mut Vec<Finding>) {
    for field in fields {
        if !is_signed_numeric(&field.ty) {
            continue;
        }
        if !allows_negative_numbers(&field.attrs) {
            let name = field
                .ident
                .as_ref()
                .map_or_else(|| "tuple field".to_string(), ToString::to_string);
            findings.push(Finding::at(
                super::line_of_spanned(field),
                format!(
                    "signed clap argument `{name}` must set `#[arg(..., allow_negative_numbers = true)]`"
                ),
            ));
        }
    }
}

impl Visit<'_> for ClapVisitor {
    fn visit_item_mod(&mut self, node: &syn::ItemMod) {
        if !super::is_cfg_test(&node.attrs) {
            syn::visit::visit_item_mod(self, node);
        }
    }

    fn visit_item_struct(&mut self, node: &syn::ItemStruct) {
        if !super::is_cfg_test(&node.attrs) && has_clap_derive(&node.attrs) {
            check_fields(&node.fields, &mut self.findings);
        }
    }

    fn visit_item_enum(&mut self, node: &syn::ItemEnum) {
        if !super::is_cfg_test(&node.attrs) && has_clap_derive(&node.attrs) {
            for variant in &node.variants {
                check_fields(&variant.fields, &mut self.findings);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLI_FILE: &str = "crates/niri-xmb/src/cli.rs";

    #[test]
    fn good_case_sets_allow_negative_numbers() {
        let source = r#"
            #[derive(Subcommand)]
            enum Command {
                Cycle {
                    #[arg(long, allow_negative_numbers = true)]
                    delta: i32,
                    #[arg(long, allow_negative_numbers = true)]
                    cursor_x: Option<f64>,
                    #[arg(long)]
                    window_id: u64,
                },
            }
        "#;
        assert!(check(Path::new(CLI_FILE), source).is_empty());
    }

    #[test]
    fn bad_case_missing_allow_negative_numbers() {
        let source = r#"
            #[derive(Subcommand)]
            enum Command {
                Cycle {
                    #[arg(long)]
                    delta: i32,
                    #[arg(long)]
                    cursor_x: Option<f64>,
                },
            }
        "#;
        assert_eq!(check(Path::new(CLI_FILE), source).len(), 2);
    }
}
