//! Studio colours come from the palette in `style.rs`.
//!
//! UX_RULES.md UX-R-020 (UI hill climb UIH-2, owner-approved 2026-11-04:
//! "palette-literal ratchet"): a new `Color32` literal outside `style.rs`
//! fails. Drawing files that already paint artwork with literal colours have
//! a budget in `BUDGETS`; the count may fall, never rise. A literal is a
//! `Color32::from_*` call whose first argument is a number, or a named
//! `Color32` constant other than `TRANSPARENT`.

use std::path::Path;

use super::super::{Finding, Rule};
use super::Node;

pub const RULE: Rule = Rule {
    name: "ux-palette-literal",
    check,
};

const PALETTE: &str = "style.rs";

/// `(file under the studio src/, literal colours allowed)`. Lower a budget
/// when literals move into `style.rs`; never raise one.
/// Baseline taken on main 570b45e (2026-11-05).
pub const BUDGETS: &[(&str, usize)] = &[
    ("bindings/dock/mouse.rs", 9),
    ("bindings/dock.rs", 12),
    ("bindings/icons.rs", 1),
    ("bindings/layer_paint.rs", 1),
    ("bindings/links.rs", 5),
    ("controller/artwork.rs", 8),
    ("controller/map.rs", 42),
    ("controller/pods.rs", 2),
    ("controller.rs", 2),
    ("curves.rs", 13),
    ("flydigi/status.rs", 5),
    ("preview.rs", 1),
    ("sections/keyboard.rs", 9),
    ("ui.rs", 7),
    ("widgets/callouts.rs", 17),
    ("widgets.rs", 11),
];

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let Some(local) = super::studio_local(path) else {
        return Vec::new();
    };
    if local == PALETTE {
        return Vec::new();
    }
    let file = super::parse(path, source);
    let mut lines = Vec::new();
    super::walk_live_code(&file, |_, node| {
        if let Node::Expr(expr) = node
            && is_literal_colour(expr)
        {
            lines.push(super::line_of_spanned(expr));
        }
    });
    let budget = BUDGETS
        .iter()
        .find(|(file, _)| *file == local)
        .map_or(0, |(_, budget)| *budget);
    if lines.len() <= budget {
        return Vec::new();
    }
    vec![Finding::at(
        lines[budget],
        format!(
            "{} literal Color32 value(s), budget {budget}; name the colour in style.rs (UX-R-020). Literal lines: {lines:?}",
            lines.len()
        ),
    )]
}

fn is_literal_colour(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Call(call) => {
            let syn::Expr::Path(func) = &*call.func else {
                return false;
            };
            let names: Vec<_> = func
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect();
            matches!(names.as_slice(), [.., ty, ctor] if ty == "Color32" && ctor.starts_with("from_"))
                && call.args.first().is_some_and(is_number)
        }
        syn::Expr::Path(path) => {
            let names: Vec<_> = path
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect();
            matches!(names.as_slice(), [.., ty, name]
                if ty == "Color32"
                    && name != "TRANSPARENT"
                    && name.chars().all(|c| c.is_ascii_uppercase() || c == '_'))
        }
        _ => false,
    }
}

fn is_number(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Lit(lit) => matches!(lit.lit, syn::Lit::Int(_) | syn::Lit::Float(_)),
        syn::Expr::Cast(cast) => is_number(&cast.expr),
        syn::Expr::Paren(paren) => is_number(&paren.expr),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "crates/niri-xmb-config-studio/src/sections/example.rs";

    #[test]
    fn good_case_uses_palette_names() {
        let source = r#"
            fn row(ui: &mut Ui) {
                let fill = ACCENT.gamma_multiply(0.5);
                let soft = Color32::from_rgba_unmultiplied(WARN.r(), WARN.g(), WARN.b(), 40);
                let none = Color32::TRANSPARENT;
            }
        "#;
        assert!(check(Path::new(PAGE), source).is_empty());
    }

    #[test]
    fn bad_case_new_literal_colour() {
        let source = r#"
            fn row(ui: &mut Ui) {
                let a = Color32::from_rgb(10, 20, 30);
                let b = egui::Color32::WHITE;
            }
        "#;
        assert_eq!(check(Path::new(PAGE), source).len(), 1);
    }

    #[test]
    fn palette_file_is_the_home() {
        let source = "pub const BG: Color32 = Color32::from_rgb(1, 2, 3);";
        let path = Path::new("crates/niri-xmb-config-studio/src/style.rs");
        assert!(check(path, source).is_empty());
    }

    #[test]
    fn budget_files_exist() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../niri-xmb-config-studio/src");
        for (file, _) in BUDGETS {
            assert!(src.join(file).is_file(), "{file} is gone");
        }
    }
}
