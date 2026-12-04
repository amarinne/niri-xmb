//! Bindings stay in one place (owner, 2026-11-14): `Controller › Analog`
//! (`controller/pods.rs`) shows stick sources and Decel/Accel pedal inputs as
//! plain read-only text with no redirect button to `Controller › Buttons`.

use std::path::Path;

use super::super::{Finding, Rule};
use super::{Node, line_of_spanned, studio_local, walk_live_code};

pub const RULE: Rule = Rule {
    name: "studio-analog-readonly-bindings",
    check,
};

const PODS_LOCAL: &str = "controller/pods.rs";

const FORBIDDEN_WRITE_KEYS: &[&str] = &[
    "decel_axis",
    "accel_axis",
    "pointer.source",
    "scroll_source",
    "gamepad.navi.bindings",
    "gamepad.navi.modset",
];

const READONLY_UI_FNS: &[&str] = &["pedal_input_row", "consumer_card"];

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    if studio_local(path).as_deref() != Some(PODS_LOCAL) {
        return Vec::new();
    }
    let file = super::parse(path, source);
    let mut findings = Vec::new();
    walk_live_code(&file, |function, node| {
        let Node::Expr(expr) = node else {
            return;
        };
        match expr {
            syn::Expr::Call(call) => {
                if is_call_named(call, "set_json_path") {
                    for arg in &call.args {
                        if let Some(key) = forbidden_assignment_key(arg) {
                            findings.push(Finding::at(
                                line_of_spanned(call),
                                format!(
                                    "in fn {function}: Analog page must not write input assignment `{key}`; bindings stay on Controller > Buttons"
                                ),
                            ));
                        }
                    }
                }
            }
            syn::Expr::Path(expr_path) => {
                let segments: Vec<String> = expr_path
                    .path
                    .segments
                    .iter()
                    .map(|seg| seg.ident.to_string())
                    .collect();
                if segments
                    .windows(2)
                    .any(|pair| pair[0] == "ControllerTab" && pair[1] == "Bindings")
                {
                    findings.push(Finding::at(
                        line_of_spanned(expr_path),
                        format!(
                            "in fn {function}: Analog page must not redirect to Controller > Buttons (owner, 2026-11-14)"
                        ),
                    ));
                }
                if READONLY_UI_FNS.contains(&function)
                    && segments.iter().any(|seg| seg == "ComboBox")
                {
                    findings.push(Finding::at(
                        line_of_spanned(expr_path),
                        format!(
                            "in fn {function}: stick source and pedal inputs must stay plain read-only text on Analog"
                        ),
                    ));
                }
            }
            _ => {}
        }
    });
    findings
}

fn is_call_named(call: &syn::ExprCall, target: &str) -> bool {
    let syn::Expr::Path(path) = call.func.as_ref() else {
        return false;
    };
    path.path
        .segments
        .last()
        .is_some_and(|seg| seg.ident == target)
}

fn forbidden_assignment_key(expr: &syn::Expr) -> Option<&'static str> {
    let mut literals = Vec::new();
    collect_expr_literals(expr, &mut literals);
    for lit in literals {
        for key in FORBIDDEN_WRITE_KEYS {
            if lit.contains(key) {
                return Some(key);
            }
        }
    }
    None
}

fn collect_expr_literals(expr: &syn::Expr, out: &mut Vec<String>) {
    match expr {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(s),
            ..
        }) => out.push(s.value()),
        syn::Expr::Reference(r) => collect_expr_literals(&r.expr, out),
        syn::Expr::Macro(m) => {
            let mut lits = Vec::new();
            super::macro_lit_strs(m.mac.tokens.clone(), &mut lits);
            out.extend(lits.into_iter().map(|lit| lit.value()));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PODS_PATH: &str = "crates/niri-xmb-config-studio/src/controller/pods.rs";

    #[test]
    fn good_case_allows_tuning_writes_and_readonly_labels() {
        let source = r#"
            fn consumer_card(&mut self, ui: &mut Ui) {
                set_json_path(&mut self.model, "gamepad.navi.pointer.enabled", true);
                ui.label("Left Stick");
            }
            fn pedal_input_row(&mut self, ui: &mut Ui) {
                ui.label("L2");
            }
        "#;
        assert!(check(Path::new(PODS_PATH), source).is_empty());
    }

    #[test]
    fn bad_case_flags_assignment_writes_redirect_and_combo() {
        let source = r#"
            fn consumer_card(&mut self, ui: &mut Ui) {
                set_json_path(&mut self.model, "gamepad.navi.pointer.source", "left_stick");
                ComboBox::from_id_salt("src").show_ui(ui, |_| {});
                if ui.button("Edit on Buttons").clicked() {
                    self.controller_tab = ControllerTab::Bindings;
                }
            }
            fn pedal_input_row(&mut self, ui: &mut Ui) {
                set_json_path(&mut self.model, "gamepad.navi.pointer.decel_axis", "ABS_Z");
                ComboBox::from_id_salt("pedal").show_ui(ui, |_| {});
            }
        "#;
        let findings = check(Path::new(PODS_PATH), source);
        assert_eq!(findings.len(), 5, "{findings:?}");
    }
}
