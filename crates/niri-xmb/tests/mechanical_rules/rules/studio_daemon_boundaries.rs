//! Studio architecture boundaries:
//!
//! * Theme and TOML parsing stay in `model/patch.rs` and `model/persistence.rs`
//!   (never re-implement TOML theme merging in UI sections; resolve through
//!   `niri_xmb::config::Config`).
//! * Live popup preview (`preview.rs`) delegates to `niri_xmb::preview` and
//!   never imports `niri_xmb::draw` or `niri_xmb::render` directly to fork
//!   popup rendering.

use std::path::Path;

use super::super::{Finding, Rule};
use super::{Node, is_cfg_test, line_of_spanned, studio_local, walk_live_code};

pub const RULE: Rule = Rule {
    name: "studio-daemon-boundaries",
    check,
};

const TOML_ALLOWED_FILES: &[&str] = &["model/patch.rs", "model/persistence.rs", "copy_lint.rs"];

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let Some(local) = studio_local(path) else {
        return Vec::new();
    };
    if local.starts_with("journey/") || local.ends_with("/tests.rs") || local.ends_with("_tests.rs")
    {
        return Vec::new();
    }
    let file = super::parse(path, source);
    let mut findings = Vec::new();

    if !TOML_ALLOWED_FILES.contains(&local.as_str()) {
        walk_live_code(&file, |function, node| {
            let Node::Expr(expr) = node else {
                return;
            };
            let hit = match expr {
                syn::Expr::Path(expr_path) => {
                    let segments: Vec<String> = expr_path
                        .path
                        .segments
                        .iter()
                        .map(|seg| seg.ident.to_string())
                        .collect();
                    segments
                        .windows(2)
                        .any(|pair| pair[0] == "toml" && pair[1] == "from_str")
                        || segments.iter().any(|seg| seg == "DocumentMut")
                }
                syn::Expr::MethodCall(call) => call.turbofish.as_ref().is_some_and(|tf| {
                    tf.args.iter().any(|arg| {
                        matches!(
                            arg,
                            syn::GenericArgument::Type(syn::Type::Path(tp))
                                if tp.path.segments.iter().any(|seg| seg.ident == "DocumentMut")
                        )
                    })
                }),
                _ => false,
            };
            if hit {
                findings.push(Finding::at(
                    line_of_spanned(expr),
                    format!(
                        "in fn {function}: parse TOML and resolve theme precedence in model/patch.rs or via niri_xmb::config::Config, not in studio UI"
                    ),
                ));
            }
        });
    }

    if local == "preview.rs" {
        check_preview_imports(&file.items, &mut findings);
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
            if segments
                .windows(2)
                .any(|pair| pair[0] == "niri_xmb" && matches!(pair[1].as_str(), "draw" | "render"))
            {
                findings.push(Finding::at(
                    line_of_spanned(expr_path),
                    format!(
                        "in fn {function}: preview.rs must delegate to niri_xmb::preview instead of importing niri_xmb::draw or niri_xmb::render"
                    ),
                ));
            }
        });
    }

    findings
}

fn check_preview_imports(items: &[syn::Item], findings: &mut Vec<Finding>) {
    for item in items {
        match item {
            syn::Item::Use(item_use) if !is_cfg_test(&item_use.attrs) => {
                if imports_niri_xmb_sub(&item_use.tree, false) {
                    findings.push(Finding::at(
                        line_of_spanned(item_use),
                        "preview.rs must delegate to niri_xmb::preview instead of importing niri_xmb::draw or niri_xmb::render",
                    ));
                }
            }
            syn::Item::Mod(item_mod) if !is_cfg_test(&item_mod.attrs) => {
                if let Some((_, nested)) = &item_mod.content {
                    check_preview_imports(nested, findings);
                }
            }
            _ => {}
        }
    }
}

fn imports_niri_xmb_sub(tree: &syn::UseTree, after_crate: bool) -> bool {
    match tree {
        syn::UseTree::Path(path) => {
            let ident = path.ident.to_string();
            if after_crate {
                matches!(ident.as_str(), "draw" | "render")
            } else if ident == "niri_xmb" {
                imports_niri_xmb_sub(&path.tree, true)
            } else {
                false
            }
        }
        syn::UseTree::Name(name) if after_crate => {
            matches!(name.ident.to_string().as_str(), "draw" | "render")
        }
        syn::UseTree::Rename(rename) if after_crate => {
            matches!(rename.ident.to_string().as_str(), "draw" | "render")
        }
        syn::UseTree::Group(group) => group
            .items
            .iter()
            .any(|item| imports_niri_xmb_sub(item, after_crate)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_case_allows_model_toml_and_preview_delegation() {
        let model_src = "fn p(s: &str) { let _ = toml::from_str::<toml::Value>(s); }\n";
        assert!(
            check(
                Path::new("crates/niri-xmb-config-studio/src/model/persistence.rs"),
                model_src
            )
            .is_empty()
        );
        let preview_src = "use niri_xmb::preview::PopupPreview;\nfn render() {}\n";
        assert!(
            check(
                Path::new("crates/niri-xmb-config-studio/src/preview.rs"),
                preview_src
            )
            .is_empty()
        );
    }

    #[test]
    fn bad_case_flags_ui_toml_parse_and_preview_renderer_fork() {
        let theme_src = r#"
            fn merge_theme(raw: &str) {
                let _ = toml::from_str::<toml::Value>(raw);
                let _ = raw.parse::<toml_edit::DocumentMut>();
            }
        "#;
        let findings = check(
            Path::new("crates/niri-xmb-config-studio/src/sections/theme.rs"),
            theme_src,
        );
        assert_eq!(findings.len(), 2, "{findings:?}");

        let preview_src = r#"
            use niri_xmb::render::Renderer;
            fn paint() {
                let _ = niri_xmb::draw::Canvas::new(1, 1);
            }
        "#;
        let findings = check(
            Path::new("crates/niri-xmb-config-studio/src/preview.rs"),
            preview_src,
        );
        assert_eq!(findings.len(), 2, "{findings:?}");
    }
}
