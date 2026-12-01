//! Every registered studio Field has a non-pointer activation.
//!
//! Confirm acts on a native stop by focusing it and pressing Enter, which
//! egui treats as a click. A widget that senses only drag (a `Slider`, a
//! `Sense::drag()` area) or only hover never sees that click, so confirm
//! would do nothing. Such a stop must record its field kind with
//! `mark_kind` in the same function, which gives it a step editor.
//!
//! The rule looks at one function at a time: a binding created from a
//! drag-only or hover-only widget and then registered as a stop
//! (`note_content(&x)`, `note_stop(.., &x)`, or `.push((x.id, x.rect))`)
//! needs a `mark_kind` call in that function.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use syn::visit::Visit;

use super::super::{Finding, Rule};

pub const RULE: Rule = Rule {
    name: "studio-field-activation",
    check,
};

const STUDIO_SRC: &str = "crates/niri-xmb-config-studio/src/";

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let relative = path.to_string_lossy().replace('\\', "/");
    if !relative.starts_with(STUDIO_SRC) {
        return Vec::new();
    }
    let file = super::parse(path, source);
    let mut visitor = FnVisitor {
        findings: Vec::new(),
    };
    visitor.visit_file(&file);
    visitor.findings
}

struct FnVisitor {
    findings: Vec<Finding>,
}

impl FnVisitor {
    fn check_body(&mut self, block: &syn::Block) {
        let mut body = BodyVisitor::default();
        body.visit_block(block);
        for (name, line) in body.registered {
            if body.inert.contains(&name) && !body.marked.contains(&name) {
                self.findings.push(Finding::at(
                    line,
                    format!(
                        "`{name}` senses no click, so confirm cannot act on it; record its \
                         field kind with mark_kind or register a clickable widget"
                    ),
                ));
            }
        }
    }
}

impl Visit<'_> for FnVisitor {
    fn visit_item_mod(&mut self, node: &syn::ItemMod) {
        if !super::is_cfg_test(&node.attrs) {
            syn::visit::visit_item_mod(self, node);
        }
    }

    fn visit_item_impl(&mut self, node: &syn::ItemImpl) {
        if !super::is_cfg_test(&node.attrs) {
            syn::visit::visit_item_impl(self, node);
        }
    }

    fn visit_item_fn(&mut self, node: &syn::ItemFn) {
        if !super::is_test_fn(&node.attrs) {
            self.check_body(&node.block);
            syn::visit::visit_item_fn(self, node);
        }
    }

    fn visit_impl_item_fn(&mut self, node: &syn::ImplItemFn) {
        if !super::is_test_fn(&node.attrs) {
            self.check_body(&node.block);
            syn::visit::visit_impl_item_fn(self, node);
        }
    }
}

#[derive(Default)]
struct BodyVisitor {
    /// Bindings created from a drag-only, hover-only, empty-sense, or slider widget.
    inert: BTreeSet<String>,
    /// Bindings registered as stops, with the line of the registration.
    registered: Vec<(String, usize)>,
    /// Bindings whose widget id received a `mark_kind` call in this function.
    marked: BTreeSet<String>,
    /// Simple local aliases such as `let id = slider.id;`.
    aliases: BTreeMap<String, String>,
}

impl BodyVisitor {
    fn record_mark(&mut self, expr: &syn::Expr) {
        let Some(mut name) = root_ident(expr) else {
            return;
        };
        self.marked.insert(name.clone());
        let mut hops = 0;
        while let Some(target) = self.aliases.get(&name) {
            if !self.marked.insert(target.clone()) || hops >= 8 {
                break;
            }
            name = target.clone();
            hops += 1;
        }
    }
}

/// Whether an expression builds a widget that never senses a click.
fn builds_inert_widget(expr: &syn::Expr) -> bool {
    struct Finder(bool);
    impl Visit<'_> for Finder {
        fn visit_expr_call(&mut self, node: &syn::ExprCall) {
            if let syn::Expr::Path(path) = &*node.func {
                let segments: Vec<String> = path
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect();
                let tail: Vec<&str> = segments.iter().rev().take(2).map(String::as_str).collect();
                if matches!(
                    tail.as_slice(),
                    ["drag", "Sense"] | ["hover", "Sense"] | ["empty", "Sense"] | ["new", "Slider"]
                ) {
                    self.0 = true;
                }
            }
            syn::visit::visit_expr_call(self, node);
        }
    }
    let mut finder = Finder(false);
    finder.visit_expr(expr);
    finder.0
}

fn pattern_names(pat: &syn::Pat, out: &mut Vec<String>) {
    match pat {
        syn::Pat::Ident(ident) => out.push(ident.ident.to_string()),
        syn::Pat::Tuple(tuple) => tuple.elems.iter().for_each(|pat| pattern_names(pat, out)),
        syn::Pat::Type(typed) => pattern_names(&typed.pat, out),
        _ => {}
    }
}

/// The identifier behind `x`, `&x`, `x.id` or `x.rect`.
fn root_ident(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Path(path) => path.path.get_ident().map(ToString::to_string),
        syn::Expr::Reference(reference) => root_ident(&reference.expr),
        syn::Expr::Field(field) => root_ident(&field.base),
        _ => None,
    }
}

impl Visit<'_> for BodyVisitor {
    fn visit_item_mod(&mut self, _: &syn::ItemMod) {}
    fn visit_item_impl(&mut self, _: &syn::ItemImpl) {}
    fn visit_item_fn(&mut self, _: &syn::ItemFn) {}
    fn visit_impl_item_fn(&mut self, _: &syn::ImplItemFn) {}

    fn visit_local(&mut self, node: &syn::Local) {
        if let Some(init) = &node.init {
            if builds_inert_widget(&init.expr) {
                let mut names = Vec::new();
                pattern_names(&node.pat, &mut names);
                self.inert.extend(names);
            } else if let syn::Pat::Ident(ident) = &node.pat
                && let Some(root) = root_ident(&init.expr)
            {
                self.aliases.insert(ident.ident.to_string(), root);
            }
        }
        syn::visit::visit_local(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &syn::ExprMethodCall) {
        let method = node.method.to_string();
        let line = super::line_of_spanned(&node.method);
        if method == "mark_kind" {
            let id_arg = if node.args.len() >= 3 {
                node.args.iter().nth(1)
            } else {
                node.args.first()
            };
            if let Some(arg) = id_arg {
                self.record_mark(arg);
            }
        }
        if method == "note_content"
            && let Some(name) = node.args.first().and_then(root_ident)
        {
            self.registered.push((name, line));
        }
        if method == "push"
            && let Some(syn::Expr::Tuple(tuple)) = node.args.first()
            && let Some(name) = tuple.elems.first().and_then(root_ident)
        {
            self.registered.push((name, line));
        }
        syn::visit::visit_expr_method_call(self, node);
    }

    fn visit_expr_call(&mut self, node: &syn::ExprCall) {
        if let syn::Expr::Path(path) = &*node.func
            && let Some(last) = path.path.segments.last()
        {
            let name = last.ident.to_string();
            if name == "mark_kind"
                && let Some(arg) = node.args.iter().nth(1)
            {
                self.record_mark(arg);
            }
            if name == "note_stop"
                && let Some(arg) = node.args.iter().nth(1).and_then(root_ident)
            {
                self.registered
                    .push((arg, super::line_of_spanned(&last.ident)));
            }
        }
        syn::visit::visit_expr_call(self, node);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studio(path: &str) -> &Path {
        Path::new(path)
    }

    #[test]
    fn good_case_clickable_stop_passes() {
        let source = r#"
            fn row(&mut self, ui: &mut Ui) {
                let button = ui.button("Reset");
                self.note_content(&button);
            }
        "#;
        let path = studio("crates/niri-xmb-config-studio/src/sections/example.rs");
        assert!(check(path, source).is_empty());
    }

    #[test]
    fn good_case_marked_slider_passes() {
        let source = r#"
            fn row(&mut self, ui: &mut Ui) {
                let slider = ui.add(egui::Slider::new(&mut value, 0.0..=1.0));
                crate::focus::mark_kind(ui, slider.id, FieldKind::Number);
                slots.push((slider.id, slider.rect));
            }
        "#;
        let path = studio("crates/niri-xmb-config-studio/src/widgets.rs");
        assert!(check(path, source).is_empty());
    }

    #[test]
    fn bad_case_unmarked_slider_stop_fails() {
        let source = r#"
            fn row(&mut self, ui: &mut Ui) {
                let slider = ui.add(egui::Slider::new(&mut value, 0.0..=1.0));
                self.note_content(&slider);
            }
        "#;
        let path = studio("crates/niri-xmb-config-studio/src/sections/example.rs");
        assert_eq!(check(path, source).len(), 1);
    }

    #[test]
    fn bad_case_hover_only_stop_fails() {
        let source = r#"
            fn row(stops: &mut ContentStops, ui: &mut Ui) {
                let (rect, area) = ui.allocate_exact_size(size, Sense::hover());
                note_stop(stops, &area);
                stops.push((area.id, rect));
            }
        "#;
        let path = studio("crates/niri-xmb-config-studio/src/flydigi/example.rs");
        assert_eq!(check(path, source).len(), 2);
    }

    #[test]
    fn other_crates_are_ignored() {
        let source = r#"
            fn row(&mut self, ui: &mut Ui) {
                let slider = ui.add(egui::Slider::new(&mut value, 0.0..=1.0));
                self.note_content(&slider);
            }
        "#;
        assert!(check(studio("crates/niri-xmb/src/render.rs"), source).is_empty());
    }

    #[test]
    fn marking_one_slider_does_not_exempt_second_unmarked_slider() {
        let source = r#"
            fn row(&mut self, ui: &mut Ui) {
                let first = ui.add(egui::Slider::new(&mut a, 0.0..=1.0));
                crate::focus::mark_kind(ui, first.id, FieldKind::Number);
                self.note_content(&first);

                let second = ui.add(egui::Slider::new(&mut b, 0.0..=1.0));
                self.note_content(&second);
            }
        "#;
        let path = studio("crates/niri-xmb-config-studio/src/sections/example.rs");
        let findings = check(path, source);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("`second`"));
    }

    #[test]
    fn nested_fn_marks_do_not_leak_and_findings_are_not_duplicated() {
        let source = r#"
            fn outer(&mut self, ui: &mut Ui) {
                fn helper(ui: &mut Ui) {
                    let ok = ui.add(egui::Slider::new(&mut a, 0.0..=1.0));
                    crate::focus::mark_kind(ui, ok.id, FieldKind::Number);
                    let bad_inner = ui.add(egui::Slider::new(&mut b, 0.0..=1.0));
                    note_stop(stops, &bad_inner);
                }
                let bad_outer = ui.add(egui::Slider::new(&mut c, 0.0..=1.0));
                self.note_content(&bad_outer);
            }
        "#;
        let path = studio("crates/niri-xmb-config-studio/src/sections/example.rs");
        let findings = check(path, source);
        assert_eq!(findings.len(), 2);
        assert!(findings.iter().any(|f| f.message.contains("`bad_inner`")));
        assert!(findings.iter().any(|f| f.message.contains("`bad_outer`")));
    }

    #[test]
    fn test_fns_skipped_while_cfg_not_test_checked() {
        let source = r#"
            #[test]
            fn unit_test(ui: &mut Ui) {
                let slider = ui.add(egui::Slider::new(&mut a, 0.0..=1.0));
                self.note_content(&slider);
            }

            #[cfg(test)]
            fn test_helper(ui: &mut Ui) {
                let slider = ui.add(egui::Slider::new(&mut b, 0.0..=1.0));
                self.note_content(&slider);
            }

            #[cfg(not(test))]
            fn live_fn(&mut self, ui: &mut Ui) {
                let live_slider = ui.add(egui::Slider::new(&mut c, 0.0..=1.0));
                self.note_content(&live_slider);
            }
        "#;
        let path = studio("crates/niri-xmb-config-studio/src/sections/example.rs");
        let findings = check(path, source);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("`live_slider`"));
    }

    #[test]
    fn sense_empty_and_id_alias_handling() {
        let source = r#"
            fn row(&mut self, ui: &mut Ui) {
                let (_, empty_area) = ui.allocate_exact_size(size, Sense::empty());
                self.note_content(&empty_area);

                let slider = ui.add(egui::Slider::new(&mut a, 0.0..=1.0));
                let slider_id = slider.id;
                crate::focus::mark_kind(ui, slider_id, FieldKind::Number);
                self.note_content(&slider);
            }
        "#;
        let path = studio("crates/niri-xmb-config-studio/src/sections/example.rs");
        let findings = check(path, source);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("`empty_area`"));
    }
}
