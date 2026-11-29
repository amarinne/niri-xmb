//! Studio gestures that only a pointer can make live in a short list of files.
//!
//! The studio must be operable from the keyboard and the pad. A right click,
//! double click, middle click or drag has no keyboard twin unless the file
//! provides one. New gestures outside the listed files fail this rule, so a
//! pointer-only action cannot appear unnoticed.

use std::path::Path;

use syn::visit::Visit;

use super::super::{Finding, Rule};

pub const RULE: Rule = Rule {
    name: "studio-pointer-only",
    check,
};

const STUDIO_SRC: &str = "crates/niri-xmb-config-studio/src/";

const GESTURES: &[&str] = &[
    "secondary_clicked",
    "middle_clicked",
    "double_clicked",
    "triple_clicked",
    "drag_started",
    "drag_stopped",
    "dragged",
];

/// File and the keyboard twin of every gesture in it. Add a file only with
/// a reason that names the keyboard path.
const KEYBOARD_TWINS: &[(&str, &str)] = &[
    (
        "bindings/dock.rs",
        "right-click assign: Enter on a dock pick assigns the item",
    ),
    (
        "widgets/callouts.rs",
        "double click on the modifier glyph: Enter on its modset chip opens the page; \
         right-click trash: Enter on the dock trash clears the same binding",
    ),
    (
        "bindings/page.rs",
        "drag-swap: pointer-only, the eight pad verbs have no pick-up/lift verb; \
         right-click trash twin is Enter on the dock trash",
    ),
    (
        "colour_editor.rs",
        "slider drags: Up/Down pick a row and Left/Right change it",
    ),
];

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let relative = path.to_string_lossy().replace('\\', "/");
    let Some(local) = relative.strip_prefix(STUDIO_SRC) else {
        return Vec::new();
    };
    if KEYBOARD_TWINS.iter().any(|(file, _)| *file == local) {
        return Vec::new();
    }
    let file = super::parse(path, source);
    let mut visitor = GestureVisitor {
        findings: Vec::new(),
        curves_file: local == "curves.rs",
        in_curve_graph: false,
    };
    visitor.visit_file(&file);
    visitor.findings
}

struct GestureVisitor {
    findings: Vec<Finding>,
    curves_file: bool,
    in_curve_graph: bool,
}

impl Visit<'_> for GestureVisitor {
    fn visit_item_mod(&mut self, node: &syn::ItemMod) {
        if !super::is_cfg_test(&node.attrs) {
            syn::visit::visit_item_mod(self, node);
        }
    }

    fn visit_impl_item_fn(&mut self, node: &syn::ImplItemFn) {
        let previous = self.in_curve_graph;
        self.in_curve_graph = self.curves_file && node.sig.ident == "trigger_graph";
        syn::visit::visit_impl_item_fn(self, node);
        self.in_curve_graph = previous;
    }

    fn visit_expr_method_call(&mut self, node: &syn::ExprMethodCall) {
        // Only these existing graph gestures retain mouse twins. Pull,
        // Output, deadzone, cap, and multiplier numbers cover drags;
        // + Point and Delete point cover double/right click. S7a's analog
        // journeys exercise both curves. Other functions in curves.rs and
        // new gesture kinds still fail, unlike a whole-file exemption.
        let curve_twin = self.in_curve_graph
            && ["dragged", "double_clicked", "secondary_clicked"]
                .iter()
                .any(|name| node.method == name);
        if GESTURES.iter().any(|name| node.method == name) && !curve_twin {
            self.findings.push(Finding::at(
                super::line_of_spanned(&node.method),
                format!(
                    "`{}` is a pointer-only gesture; give it a keyboard twin and list the file in KEYBOARD_TWINS",
                    node.method
                ),
            ));
        }
        syn::visit::visit_expr_method_call(self, node);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
        fn row(response: Response) {
            if response.secondary_clicked() {}
        }
    "#;

    #[test]
    fn good_case_plain_click_passes() {
        let source = "fn row(response: Response) { if response.clicked() {} }";
        let path = Path::new("crates/niri-xmb-config-studio/src/sections/example.rs");
        assert!(check(path, source).is_empty());
    }

    #[test]
    fn bad_case_right_click_outside_the_list_fails() {
        let path = Path::new("crates/niri-xmb-config-studio/src/sections/example.rs");
        assert_eq!(check(path, SOURCE).len(), 1);
    }

    #[test]
    fn listed_file_is_allowed() {
        let path = Path::new("crates/niri-xmb-config-studio/src/bindings/dock.rs");
        assert!(check(path, SOURCE).is_empty());
    }

    #[test]
    fn curve_twins_are_scoped_to_existing_graph_gestures() {
        let path = Path::new("crates/niri-xmb-config-studio/src/curves.rs");
        assert!(check(path, "impl App { fn trigger_graph(r: Response) { r.dragged(); r.double_clicked(); r.secondary_clicked(); } }").is_empty());
        assert_eq!(
            check(
                path,
                "impl App { fn another_editor(r: Response) { r.dragged(); } }"
            )
            .len(),
            1
        );
        assert_eq!(
            check(
                path,
                "impl App { fn trigger_graph(r: Response) { r.middle_clicked(); } }"
            )
            .len(),
            1
        );
    }

    #[test]
    fn other_crates_are_ignored() {
        let path = Path::new("crates/niri-xmb/src/render.rs");
        assert!(check(path, SOURCE).is_empty());
    }
}
