//! Numeric boxes go through the shared widgets in `widgets.rs`.
//!
//! AGENTS.md, "Numeric boxes": every one shows its unit and uses the same
//! alignment; do not add a bespoke `DragValue` per section.

use std::path::Path;

use syn::visit::Visit;

use super::super::{Finding, Rule};

pub const RULE: Rule = Rule {
    name: "studio-numeric-widget",
    check,
};

const STUDIO_SRC: &str = "crates/niri-xmb-config-studio/src/";
const ALLOWED: &str = "crates/niri-xmb-config-studio/src/widgets.rs";

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let relative = path.to_string_lossy().replace('\\', "/");
    if !relative.starts_with(STUDIO_SRC) || relative == ALLOWED {
        return Vec::new();
    }
    let file = super::parse(path, source);
    let mut visitor = DragValueVisitor {
        findings: Vec::new(),
    };
    visitor.visit_file(&file);
    visitor.findings
}

struct DragValueVisitor {
    findings: Vec<Finding>,
}

impl Visit<'_> for DragValueVisitor {
    fn visit_expr_path(&mut self, node: &syn::ExprPath) {
        if node
            .path
            .segments
            .iter()
            .any(|segment| segment.ident == "DragValue")
        {
            self.findings.push(Finding::at(
                super::line_of_spanned(node),
                "use the shared numeric widget in widgets.rs instead of a bespoke DragValue",
            ));
        }
        syn::visit::visit_expr_path(self, node);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_case_uses_the_shared_widget() {
        let source = r#"
            fn row(ui: &mut Ui, value: &mut f32) {
                ui.add(crate::widgets::numeric(ui, value));
            }
        "#;
        let path = Path::new("crates/niri-xmb-config-studio/src/sections/example.rs");
        assert!(check(path, source).is_empty());
    }

    #[test]
    fn bad_case_uses_a_bespoke_drag_value() {
        let source = r#"
            fn row(ui: &mut Ui, value: &mut f32) {
                ui.add(DragValue::new(value));
            }
        "#;
        let path = Path::new("crates/niri-xmb-config-studio/src/sections/example.rs");
        assert_eq!(check(path, source).len(), 1);
    }

    #[test]
    fn widgets_rs_is_the_allowed_home() {
        let source = r#"
            fn row(ui: &mut Ui, value: &mut f32) {
                ui.add(DragValue::new(value));
            }
        "#;
        assert!(check(Path::new(ALLOWED), source).is_empty());
    }
}
