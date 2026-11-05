//! Display copy rules over studio string literals.
//!
//! UX_RULES.md copy block (owner, 2026-11-06):
//!
//! * UX-R-042: one term per concept; `copy-glossary.toml` lists rejected
//!   alternates.
//! * UX-R-044: a hover text has no trailing full stop.
//! * UX-R-045: no raw evdev identifier (`BTN_`, `KEY_`, `ABS_`) next to a
//!   friendly name, and no `({code})` beside a label.
//! * UX-R-046: no legend note for a dot, colour, or badge.
//! * UX-R-048: no "Click to…", trailing ellipsis, or trailing colon.
//! * UX-R-050: no unit typed into a label.
//! * UX-R-035: a hover text does not repeat its own label.
//!
//! Only literals passed to the egui text calls (or reached through them,
//! including `format!`, the FlyDigi `t(key, fallback)` helper, and a local
//! `const &str`) are checked. Existing breaks are a per-file budget in
//! `KNOWN`; the budget only falls. `OWNER_CASES` names the two owner-flagged
//! breaks that a later slice fixes.

use std::path::Path;

use super::super::{Finding, Rule};
use super::{Node, line_of_spanned, macro_lit_strs};

pub const RULE: Rule = Rule {
    name: "ux-copy",
    check,
};

const GLOSSARY_TOML: &str = include_str!("../../../../../copy-glossary.toml");

/// egui calls whose first text argument is a label. The name is matched on
/// the method or the last path segment.
const LABEL_CALLS: &[&str] = &["label", "button", "heading", "selectable_label"];

/// `(file under the studio src/, literal findings allowed, issue label)`.
/// Lower a budget with the page rewrite; never raise one.
pub const KNOWN: &[(&str, usize, &str)] = &[
    ("bindings/dock.rs", 2, "COPY-2b (OWNER-2)"),
    ("bindings/xhb.rs", 1, "COPY-2b"),
    ("bindings.rs", 2, "COPY-2b"),
    ("controller/pods.rs", 3, "COPY-2b"),
    ("flydigi/fields.rs", 0, "COPY-2b"),
    ("flydigi/mapping.rs", 0, "COPY-2b"),
    ("flydigi/profile.rs", 0, "COPY-2b"),
    ("flydigi/status.rs", 0, "COPY-2b"),
    ("live.rs", 1, "COPY-2b"),
    ("ui.rs", 3, "COPY-2b"),
    ("widgets/callouts.rs", 4, "COPY-2b (OWNER-1)"),
];

/// Owner-flagged breaks that stay visible in this list until their slice
/// fixes them. `(file, text the finding must mention, issue label)`.
pub const OWNER_CASES: &[(&str, &str, &str)] = &[
    (
        "widgets/callouts.rs",
        "Blue dot: differs from the default.",
        "OWNER-1",
    ),
    ("bindings/dock.rs", "({code})", "OWNER-2"),
];

struct Glossary {
    concepts: Vec<(String, Vec<String>)>,
    case_sensitive: Vec<String>,
}

fn glossary() -> Glossary {
    let doc: toml::Value = toml::from_str(GLOSSARY_TOML).expect("copy-glossary.toml parses");
    let case_sensitive = doc
        .get("case")
        .and_then(|case| case.get("case_sensitive"))
        .and_then(toml::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(toml::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let concepts = doc
        .get("concept")
        .and_then(toml::Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|table| {
                    let id = table
                        .get("id")
                        .and_then(toml::Value::as_str)
                        .unwrap_or("concept")
                        .to_string();
                    let rejected = table
                        .get("rejected")
                        .and_then(toml::Value::as_array)
                        .map(|terms| {
                            terms
                                .iter()
                                .filter_map(toml::Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    (id, rejected)
                })
                .collect()
        })
        .unwrap_or_default();
    Glossary {
        concepts,
        case_sensitive,
    }
}

fn contains_term(text: &str, term: &str, case_sensitive: bool) -> bool {
    let (haystack, needle) = if case_sensitive {
        (text.to_string(), term.to_string())
    } else {
        (text.to_lowercase(), term.to_lowercase())
    };
    let mut start = 0;
    while let Some(offset) = haystack[start..].find(&needle) {
        let at = start + offset;
        let before = haystack[..at].chars().next_back();
        let after = haystack[at + needle.len()..].chars().next();
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        if !word(before) && !word(after) {
            return true;
        }
        start = at + needle.len().max(1);
        if start >= haystack.len() {
            break;
        }
    }
    false
}

fn glossary_hits(text: &str) -> Vec<String> {
    let glossary = glossary();
    let mut hits = Vec::new();
    for (id, terms) in &glossary.concepts {
        for term in terms {
            let case_sensitive = glossary.case_sensitive.iter().any(|listed| listed == term);
            if contains_term(text, term, case_sensitive) {
                hits.push(id.clone());
            }
        }
    }
    hits
}

fn banned_pattern(text: &str) -> Option<&'static str> {
    if text.contains("Click to") {
        return Some("starts like \"Click to\"");
    }
    let trimmed = text.trim_end();
    if trimmed.ends_with('…') || trimmed.ends_with("...") {
        return Some("ends with an ellipsis");
    }
    if trimmed.ends_with(':') {
        return Some("ends with a colon");
    }
    None
}

fn raw_identifier(text: &str) -> Option<&'static str> {
    ["BTN_", "KEY_", "ABS_"].into_iter().find(|prefix| {
        let mut start = 0;
        while let Some(offset) = text[start..].find(prefix) {
            let at = start + offset;
            let before = text[..at].chars().next_back();
            if !before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                return true;
            }
            start = at + prefix.len();
            if start >= text.len() {
                break;
            }
        }
        false
    })
}

fn code_placeholder(text: &str) -> bool {
    let mut rest = text;
    while let Some(open) = rest.find("({") {
        let after = &rest[open + 2..];
        if let Some(close) = after.find("})")
            && after[..close].to_lowercase().contains("code")
        {
            return true;
        }
        rest = after;
        if rest.is_empty() {
            break;
        }
    }
    false
}

fn unit_in_label(text: &str) -> Option<&'static str> {
    if text.contains('%') {
        return Some("%");
    }
    ["ms", "px", "steps/s"]
        .into_iter()
        .find(|unit| contains_term(text, unit, false))
}

/// A legend note names a marker and then explains it ("Blue dot: …").
fn legend_note(text: &str) -> bool {
    let lower = text.to_lowercase();
    let Some(colon) = lower.find(':') else {
        return false;
    };
    let head = &lower[..colon];
    let colour = [
        "blue", "red", "green", "orange", "yellow", "grey", "gray", "purple", "accent",
    ]
    .iter()
    .any(|colour| head.starts_with(colour));
    let marker = ["dot", "badge", "marker", "colour", "color", "line"]
        .iter()
        .any(|marker| head.contains(marker));
    colour && marker
}

/// Catalog-key-shaped literals are lookups, not display text.
fn looks_like_key(text: &str) -> bool {
    if !text.contains('.') || text.contains([' ', '/', '{', '}']) {
        return false;
    }
    let prefixes = [
        "ui",
        "gamepad",
        "bars",
        "popup",
        "behavior",
        "peek",
        "animation",
        "style",
        "theme",
        "bars_enabled",
    ];
    let mut segments = text.split('.');
    let first = segments.next().unwrap_or_default();
    prefixes.contains(&first)
        && segments.all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '*')
        })
}

struct Literals<'a> {
    consts: &'a std::collections::HashMap<String, String>,
    out: Vec<(String, usize)>,
}

impl<'a> Literals<'a> {
    fn push(&mut self, text: String, line: usize) {
        if !looks_like_key(&text) && !text.is_empty() {
            self.out.push((text, line));
        }
    }
}

impl syn::visit::Visit<'_> for Literals<'_> {
    fn visit_expr_lit(&mut self, node: &syn::ExprLit) {
        if let syn::Lit::Str(text) = &node.lit {
            self.push(text.value(), line_of_spanned(text));
        }
    }

    fn visit_expr_path(&mut self, node: &syn::ExprPath) {
        if let Some(ident) = node.path.get_ident()
            && let Some(text) = self.consts.get(&ident.to_string())
        {
            self.push(text.clone(), line_of_spanned(node));
        }
    }

    fn visit_expr_macro(&mut self, node: &syn::ExprMacro) {
        let mut literals = Vec::new();
        macro_lit_strs(node.mac.tokens.clone(), &mut literals);
        for literal in literals {
            self.push(literal.value(), line_of_spanned(&literal));
        }
        syn::visit::visit_expr_macro(self, node);
    }
}

fn literals(
    expr: &syn::Expr,
    consts: &std::collections::HashMap<String, String>,
) -> Vec<(String, usize)> {
    let mut visitor = Literals {
        consts,
        out: Vec::new(),
    };
    syn::visit::Visit::visit_expr(&mut visitor, expr);
    visitor.out
}

fn string_consts(file: &syn::File) -> std::collections::HashMap<String, String> {
    let mut consts = std::collections::HashMap::new();
    for item in &file.items {
        if let syn::Item::Const(node) = item
            && let syn::Expr::Lit(lit) = &*node.expr
            && let syn::Lit::Str(text) = &lit.lit
        {
            consts.insert(node.ident.to_string(), text.value());
        }
    }
    consts
}

fn method_argument(call: &syn::ExprMethodCall) -> Option<&syn::Expr> {
    match call.method.to_string().as_str() {
        "selectable_label" => call.args.get(1),
        _ => call.args.first(),
    }
}

fn is_ui_receiver(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Path(path) => path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "ui"),
        syn::Expr::Paren(paren) => is_ui_receiver(&paren.expr),
        _ => false,
    }
}

fn is_new_call(expr: &syn::Expr, type_name: &str) -> bool {
    let syn::Expr::Call(call) = expr else {
        return false;
    };
    let syn::Expr::Path(func) = &*call.func else {
        return false;
    };
    let names: Vec<String> = func
        .path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect();
    matches!(names.as_slice(), [.., ty, new] if ty == type_name && new == "new")
}

fn call_text_argument(expr: &syn::Expr) -> Option<&syn::Expr> {
    let syn::Expr::Call(call) = expr else {
        return None;
    };
    call.args.first()
}

/// Collect the label text a widget call chain shows, so a hover can be
/// compared with its own label.
fn label_literals(
    expr: &syn::Expr,
    consts: &std::collections::HashMap<String, String>,
) -> Vec<String> {
    let mut out = Vec::new();
    match expr {
        syn::Expr::MethodCall(call) => {
            let method = call.method.to_string();
            if LABEL_CALLS.contains(&method.as_str())
                && is_ui_receiver(&call.receiver)
                && let Some(argument) = method_argument(call)
            {
                out.extend(literals(argument, consts).into_iter().map(|(text, _)| text));
            }
            out.extend(label_literals(&call.receiver, consts));
            for argument in &call.args {
                out.extend(label_literals(argument, consts));
            }
        }
        syn::Expr::Call(call) => {
            if (is_new_call(expr, "Label")
                || is_new_call(expr, "RichText")
                || is_new_call(expr, "Button"))
                && let Some(argument) = call_text_argument(expr)
            {
                out.extend(literals(argument, consts).into_iter().map(|(text, _)| text));
            }
            for argument in &call.args {
                out.extend(label_literals(argument, consts));
            }
        }
        syn::Expr::Paren(paren) => out.extend(label_literals(&paren.expr, consts)),
        syn::Expr::Reference(reference) => out.extend(label_literals(&reference.expr, consts)),
        _ => {}
    }
    out
}

fn restates(hover: &str, labels: &[String]) -> Option<String> {
    let hover = hover.to_lowercase();
    labels
        .iter()
        .map(|label| {
            label
                .trim()
                .trim_end_matches(['.', '!', '?', ':'])
                .to_lowercase()
        })
        .find(|label| label.len() >= 3 && hover.contains(label))
}

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let Some(local) = super::studio_local(path) else {
        return Vec::new();
    };
    let file = super::parse(path, source);
    if local == "i18n.rs" || local == "i18n/catalog.rs" {
        // The catalog has its own typed lint in the studio crate.
        return Vec::new();
    }
    let consts = string_consts(&file);
    let mut hits = std::collections::BTreeSet::new();
    super::walk_live_code(&file, |_, node| {
        let Node::Expr(expr) = node else {
            return;
        };
        match expr {
            syn::Expr::MethodCall(call) => {
                let method = call.method.to_string();
                if method == "on_hover_text"
                    && let Some(argument) = call.args.first()
                {
                    let labels = label_literals(&call.receiver, &consts);
                    for (text, line) in literals(argument, &consts) {
                        check_hover(&local, &text, line, &labels, &mut hits);
                    }
                } else if LABEL_CALLS.contains(&method.as_str())
                    && is_ui_receiver(&call.receiver)
                    && let Some(argument) = method_argument(call)
                {
                    for (text, line) in literals(argument, &consts) {
                        check_label(&local, &text, line, &mut hits);
                    }
                }
            }
            syn::Expr::Call(_) => {
                if (is_new_call(expr, "Label")
                    || is_new_call(expr, "RichText")
                    || is_new_call(expr, "Button"))
                    && let Some(argument) = call_text_argument(expr)
                {
                    for (text, line) in literals(argument, &consts) {
                        check_label(&local, &text, line, &mut hits);
                    }
                }
            }
            _ => {}
        }
    });

    let mut findings: Vec<(usize, String)> = hits.into_iter().collect();
    findings.sort();
    let budget = KNOWN
        .iter()
        .find(|(file, _, _)| *file == local)
        .map_or(0, |(_, count, _)| *count);
    let mut out = Vec::new();
    if findings.len() > budget {
        let lines: Vec<usize> = findings.iter().map(|(line, _)| *line).collect();
        out.push(Finding::at(
            findings[budget].0,
            format!(
                "{} literal copy finding(s), budget {budget} (lower the budget with the page rewrite, never raise it). Findings: {findings:?}; lines: {lines:?}",
                findings.len()
            ),
        ));
    } else if findings.len() < budget {
        out.push(Finding::at(
            1,
            format!(
                "KNOWN lists {budget} literal copy finding(s) for {local}, but the file now has {}; lower the budget",
                findings.len()
            ),
        ));
    }
    for (file, needle, issue) in OWNER_CASES {
        if *file == local && !findings.iter().any(|(_, message)| message.contains(needle)) {
            out.push(Finding::at(
                1,
                format!("{issue}: {needle:?} is no longer reported; remove the OWNER_CASES entry"),
            ));
        }
    }
    out
}

fn push(hits: &mut std::collections::BTreeSet<(usize, String)>, line: usize, message: String) {
    hits.insert((line, message));
}

fn check_label(
    local: &str,
    text: &str,
    line: usize,
    hits: &mut std::collections::BTreeSet<(usize, String)>,
) {
    if let Some(pattern) = banned_pattern(text) {
        push(
            hits,
            line,
            format!("{local}:{line} label {pattern}: {text:?} (UX-R-048)"),
        );
    }
    if let Some(prefix) = raw_identifier(text) {
        push(
            hits,
            line,
            format!("{local}:{line} label names {prefix}*: {text:?} (UX-R-045)"),
        );
    }
    if code_placeholder(text) {
        push(
            hits,
            line,
            format!("{local}:{line} label shows a raw code in parentheses: {text:?} (UX-R-045)"),
        );
    }
    for concept in glossary_hits(text) {
        push(
            hits,
            line,
            format!("{local}:{line} label uses a rejected {concept} term: {text:?} (UX-R-042)"),
        );
    }
    if let Some(unit) = unit_in_label(text) {
        push(
            hits,
            line,
            format!("{local}:{line} label types the unit {unit:?}: {text:?} (UX-R-050)"),
        );
    }
    if legend_note(text) {
        push(
            hits,
            line,
            format!("{local}:{line} legend note for a marker: {text:?} (UX-R-046)"),
        );
    }
}

fn check_hover(
    local: &str,
    text: &str,
    line: usize,
    labels: &[String],
    hits: &mut std::collections::BTreeSet<(usize, String)>,
) {
    if let Some(pattern) = banned_pattern(text) {
        push(
            hits,
            line,
            format!("{local}:{line} hover {pattern}: {text:?} (UX-R-048)"),
        );
    }
    if let Some(prefix) = raw_identifier(text) {
        push(
            hits,
            line,
            format!("{local}:{line} hover names {prefix}*: {text:?} (UX-R-045)"),
        );
    }
    if code_placeholder(text) {
        push(
            hits,
            line,
            format!("{local}:{line} hover shows a raw code in parentheses: {text:?} (UX-R-045)"),
        );
    }
    if text.trim_end().ends_with('.') {
        push(
            hits,
            line,
            format!("{local}:{line} hover ends with a full stop: {text:?} (UX-R-044)"),
        );
    }
    if let Some(label) = restates(text, labels) {
        push(
            hits,
            line,
            format!("{local}:{line} hover repeats its label {label:?}: {text:?} (UX-R-035)"),
        );
    }
    for concept in glossary_hits(text) {
        push(
            hits,
            line,
            format!("{local}:{line} hover uses a rejected {concept} term: {text:?} (UX-R-042)"),
        );
    }
    if legend_note(text) {
        push(
            hits,
            line,
            format!("{local}:{line} legend note for a marker: {text:?} (UX-R-046)"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "crates/niri-xmb-config-studio/src/sections/example.rs";

    fn findings(source: &str) -> Vec<Finding> {
        check(Path::new(PAGE), source)
    }

    #[test]
    fn good_case_is_quiet() {
        let source = r#"
            fn row(ui: &mut Ui) {
                ui.label("Deadzone");
                ui.label(RichText::new("Speed"));
                ui.selectable_label(selected, "Accel");
                ui.button("Delete");
                ui.label("Accel").on_hover_text("Ramps over the set time");
            }
        "#;
        assert!(findings(source).is_empty());
    }

    #[test]
    fn bad_case_flags_copy_rules() {
        let source = r#"
            fn row(ui: &mut Ui) {
                ui.label("Click to reset:");
                ui.label("Duration ms");
                ui.label("Layers");
                ui.label("Right BTN_DPAD_RIGHT");
                ui.label("Speed").on_hover_text("Speed.");
                ui.label("Enabled").on_hover_text("Blue dot: differs from the default.");
                ui.label("Face").on_hover_text(format!("{}  ({code})", name));
            }
        "#;
        let found = findings(source);
        assert!(!found.is_empty());
        // The default KNOWN budget is zero in this synthetic page.
        assert!(found.len() == 1, "one budget finding: {found:?}");
        let message = &found[0].message;
        for needle in [
            "UX-R-048", "UX-R-050", "UX-R-042", "UX-R-045", "UX-R-044", "UX-R-035", "UX-R-046",
        ] {
            assert!(message.contains(needle), "missing {needle}: {message}");
        }
    }

    #[test]
    fn format_and_const_text_is_checked() {
        let source = r#"
            const NOTE: &str = "Blue dot: differs from the default.";
            fn row(ui: &mut Ui, code: &str) {
                ui.label("Face").on_hover_text(NOTE);
                ui.label("Face").on_hover_text(format!("{}  ({code})", name));
                ui.label(format!("{} ms", rate));
            }
        "#;
        let found = findings(source);
        assert!(!found.is_empty());
    }

    #[test]
    fn catalog_keys_are_not_display_text() {
        let source = r#"
            fn row(ui: &mut Ui) {
                ui.label(i18n::label_for_key("ui.action.save", "Save"));
            }
        "#;
        assert!(findings(source).is_empty());
    }
}
