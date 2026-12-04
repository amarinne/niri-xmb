//! Rule modules and the small AST helpers they share.
//!
//! Rules use the Rust parser (`syn`) rather than line matching, so a string
//! literal or a comment cannot trip them.

pub mod allow_ratchet;
pub mod bin_no_lib_redeclare;
pub mod cli_signed_arg_negative;
pub mod core_ambient_clock;
pub mod daemon_layer_boundaries;
pub mod ipc_command_parity;
pub mod module_import_cycles;
pub mod studio_analog_readonly_bindings;
pub mod studio_daemon_boundaries;
pub mod studio_field_activation;
pub mod studio_glyph;
pub mod studio_numeric_widget;
pub mod studio_pointer_only;
pub mod studio_process_boundary;
pub mod ux_copy;
pub mod ux_inline_warning;
pub mod ux_label_rationale;
pub mod ux_palette_literal;
pub mod ux_scroll_write;

use std::path::Path;

use proc_macro2::Span;

use super::Finding;
use syn::spanned::Spanned;

/// Parse a source file, failing loudly: a rule that cannot see the AST must
/// not silently pass.
pub fn parse(path: &Path, source: &str) -> syn::File {
    syn::parse_file(source).unwrap_or_else(|error| panic!("parse {}: {error}", path.display()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CfgWhenNotTest {
    True,
    False,
    Unknown,
}

fn eval_cfg_when_not_test(meta: &syn::Meta) -> CfgWhenNotTest {
    match meta {
        syn::Meta::Path(path) if path.is_ident("test") => CfgWhenNotTest::False,
        syn::Meta::List(list) => {
            let Ok(args) = list.parse_args_with(
                syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
            ) else {
                return CfgWhenNotTest::Unknown;
            };
            if list.path.is_ident("not") {
                if args.len() != 1 {
                    return CfgWhenNotTest::Unknown;
                }
                match eval_cfg_when_not_test(&args[0]) {
                    CfgWhenNotTest::True => CfgWhenNotTest::False,
                    CfgWhenNotTest::False => CfgWhenNotTest::True,
                    CfgWhenNotTest::Unknown => CfgWhenNotTest::Unknown,
                }
            } else if list.path.is_ident("all") {
                let mut all_true = true;
                for arg in &args {
                    match eval_cfg_when_not_test(arg) {
                        CfgWhenNotTest::False => return CfgWhenNotTest::False,
                        CfgWhenNotTest::True => {}
                        CfgWhenNotTest::Unknown => all_true = false,
                    }
                }
                if all_true {
                    CfgWhenNotTest::True
                } else {
                    CfgWhenNotTest::Unknown
                }
            } else if list.path.is_ident("any") {
                if args.is_empty() {
                    return CfgWhenNotTest::Unknown;
                }
                let mut all_false = true;
                for arg in &args {
                    match eval_cfg_when_not_test(arg) {
                        CfgWhenNotTest::True => return CfgWhenNotTest::True,
                        CfgWhenNotTest::False => {}
                        CfgWhenNotTest::Unknown => all_false = false,
                    }
                }
                if all_false {
                    CfgWhenNotTest::False
                } else {
                    CfgWhenNotTest::Unknown
                }
            } else {
                CfgWhenNotTest::Unknown
            }
        }
        _ => CfgWhenNotTest::Unknown,
    }
}

/// Whether an attribute list marks an item as test-only code.
pub fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && matches!(
                &attr.meta,
                syn::Meta::List(list)
                    if list
                        .parse_args::<syn::Meta>()
                        .is_ok_and(|meta| eval_cfg_when_not_test(&meta) == CfgWhenNotTest::False)
            )
    })
}

pub fn line_of(span: Span) -> usize {
    span.start().line
}

pub fn line_of_spanned(node: &impl Spanned) -> usize {
    line_of(node.span())
}

/// The path below the studio `src/`, or `None` outside the studio crate.
pub fn studio_local(path: &Path) -> Option<String> {
    let relative = path.to_string_lossy().replace('\\', "/");
    relative
        .strip_prefix("crates/niri-xmb-config-studio/src/")
        .map(str::to_string)
}

/// Whether a function is test-only: `#[test]` or `#[cfg(test)]`.
pub fn is_test_fn(attrs: &[syn::Attribute]) -> bool {
    is_cfg_test(attrs) || attrs.iter().any(|attr| attr.path().is_ident("test"))
}

/// String literals inside a macro call (`format!`, `e!`, ...), which syn
/// leaves as raw tokens.
pub fn macro_lit_strs(tokens: proc_macro2::TokenStream, out: &mut Vec<syn::LitStr>) {
    for token in tokens {
        match token {
            proc_macro2::TokenTree::Group(group) => macro_lit_strs(group.stream(), out),
            proc_macro2::TokenTree::Literal(literal) => {
                if let Ok(syn::Lit::Str(text)) = syn::parse_str::<syn::Lit>(&literal.to_string()) {
                    // parse_str loses the span; keep the token's line.
                    out.push(syn::LitStr::new(&text.value(), literal.span()));
                }
            }
            _ => {}
        }
    }
}

/// Whether any path segment or field name in `expr` matches `pick`.
pub fn mentions(expr: &syn::Expr, pick: fn(&str) -> bool) -> bool {
    struct Names {
        pick: fn(&str) -> bool,
        hit: bool,
    }
    impl syn::visit::Visit<'_> for Names {
        fn visit_path_segment(&mut self, node: &syn::PathSegment) {
            self.hit |= (self.pick)(&node.ident.to_string());
            syn::visit::visit_path_segment(self, node);
        }
        fn visit_member(&mut self, node: &syn::Member) {
            if let syn::Member::Named(ident) = node {
                self.hit |= (self.pick)(&ident.to_string());
            }
        }
        fn visit_expr_closure(&mut self, _: &syn::ExprClosure) {}
        fn visit_macro(&mut self, node: &syn::Macro) {
            fn idents(tokens: proc_macro2::TokenStream, pick: fn(&str) -> bool) -> bool {
                tokens.into_iter().any(|token| match token {
                    proc_macro2::TokenTree::Ident(ident) => pick(&ident.to_string()),
                    proc_macro2::TokenTree::Group(group) => idents(group.stream(), pick),
                    // `{error}` inside a format string names a variable too.
                    proc_macro2::TokenTree::Literal(literal) => {
                        literal.to_string().split('{').skip(1).any(|rest| {
                            let name: String = rest
                                .chars()
                                .take_while(|c| c.is_alphanumeric() || *c == '_')
                                .collect();
                            !name.is_empty() && pick(&name)
                        })
                    }
                    _ => false,
                })
            }
            self.hit |= idents(node.tokens.clone(), self.pick);
        }
    }
    let mut names = Names { pick, hit: false };
    syn::visit::Visit::visit_expr(&mut names, expr);
    names.hit
}

/// One owner-visible exception: a function that still breaks a UX rule,
/// with the issue label that tracks its fix. A listed function that no
/// longer breaks the rule fails the run, so the list only shrinks.
pub struct Known {
    pub file: &'static str,
    pub function: &'static str,
    pub issue: &'static str,
}

/// Turn raw `(function, finding)` hits into findings: drop hits in listed
/// functions and report listed functions that no longer hit.
pub fn apply_known(
    local: &str,
    known: &[Known],
    hits: Vec<(String, Finding)>,
    rule: &str,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut used = vec![false; known.len()];
    let mut seen = std::collections::HashSet::new();
    for (function, mut finding) in hits {
        if !seen.insert(finding.line) {
            continue;
        }
        if !function.is_empty() {
            finding.message = format!("in fn {function}: {}", finding.message);
        }
        match known
            .iter()
            .position(|entry| entry.file == local && entry.function == function)
        {
            Some(index) => used[index] = true,
            None => findings.push(finding),
        }
    }
    for (entry, used) in known.iter().zip(used) {
        if entry.file == local && !used {
            findings.push(Finding::at(
                1,
                format!(
                    "{rule}: KNOWN_VIOLATIONS lists {}::{} ({}) but it no longer breaks the rule; remove the entry",
                    entry.file, entry.function, entry.issue
                ),
            ));
        }
    }
    findings
}

/// What a [`walk_live_code`] callback sees.
pub enum Node<'a> {
    Expr(&'a syn::Expr),
    Lit(&'a syn::LitStr),
}

/// Visit every expression, macro call, and string literal of a file outside
/// test code and doc comments, with the name of the enclosing function
/// (`""` at item level).
pub fn walk_live_code(file: &syn::File, mut on: impl FnMut(&str, Node<'_>)) {
    let mut walker = Walker {
        function: String::new(),
        on: &mut on,
    };
    syn::visit::Visit::visit_file(&mut walker, file);
}

struct Walker<'a> {
    function: String,
    on: &'a mut dyn FnMut(&str, Node<'_>),
}

fn expr_attrs(expr: &syn::Expr) -> &[syn::Attribute] {
    match expr {
        syn::Expr::If(node) => &node.attrs,
        syn::Expr::Block(node) => &node.attrs,
        syn::Expr::Call(node) => &node.attrs,
        syn::Expr::MethodCall(node) => &node.attrs,
        syn::Expr::Macro(node) => &node.attrs,
        _ => &[],
    }
}

impl Walker<'_> {
    fn in_function(&mut self, name: String, visit: impl FnOnce(&mut Self)) {
        let previous = std::mem::replace(&mut self.function, name);
        visit(self);
        self.function = previous;
    }
}

impl syn::visit::Visit<'_> for Walker<'_> {
    fn visit_attribute(&mut self, node: &syn::Attribute) {
        if !node.path().is_ident("doc") {
            syn::visit::visit_attribute(self, node);
        }
    }

    fn visit_item_mod(&mut self, node: &syn::ItemMod) {
        if !is_cfg_test(&node.attrs) {
            syn::visit::visit_item_mod(self, node);
        }
    }

    fn visit_item_impl(&mut self, node: &syn::ItemImpl) {
        if !is_cfg_test(&node.attrs) {
            syn::visit::visit_item_impl(self, node);
        }
    }

    fn visit_item_fn(&mut self, node: &syn::ItemFn) {
        if !is_test_fn(&node.attrs) {
            self.in_function(node.sig.ident.to_string(), |walker| {
                syn::visit::visit_item_fn(walker, node)
            });
        }
    }

    fn visit_impl_item_fn(&mut self, node: &syn::ImplItemFn) {
        if !is_test_fn(&node.attrs) {
            self.in_function(node.sig.ident.to_string(), |walker| {
                syn::visit::visit_impl_item_fn(walker, node)
            });
        }
    }

    fn visit_stmt(&mut self, node: &syn::Stmt) {
        let attrs = match node {
            syn::Stmt::Local(local) => &local.attrs[..],
            syn::Stmt::Macro(mac) => &mac.attrs[..],
            _ => &[],
        };
        if !is_cfg_test(attrs) {
            syn::visit::visit_stmt(self, node);
        }
    }

    fn visit_expr(&mut self, node: &syn::Expr) {
        if is_cfg_test(expr_attrs(node)) {
            return;
        }
        (self.on)(&self.function, Node::Expr(node));
        syn::visit::visit_expr(self, node);
    }

    fn visit_macro(&mut self, node: &syn::Macro) {
        let mut literals = Vec::new();
        macro_lit_strs(node.tokens.clone(), &mut literals);
        for literal in &literals {
            (self.on)(&self.function, Node::Lit(literal));
        }
    }

    fn visit_lit_str(&mut self, node: &syn::LitStr) {
        (self.on)(&self.function, Node::Lit(node));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fn_is_cfg_test(item: &str) -> bool {
        let file = syn::parse_file(item).expect("valid rust snippet");
        let syn::Item::Fn(func) = &file.items[0] else {
            panic!("expected fn item");
        };
        is_cfg_test(&func.attrs)
    }

    #[test]
    fn cfg_test_predicates_distinguish_test_only_from_live_code() {
        assert!(fn_is_cfg_test("#[cfg(test)] fn f() {}"));
        assert!(fn_is_cfg_test("#[cfg(all(unix, test))] fn f() {}"));
        assert!(fn_is_cfg_test("#[cfg(not(not(test)))] fn f() {}"));
        assert!(fn_is_cfg_test(
            "#[cfg(any(test, all(unix, test)))] fn f() {}"
        ));
        assert!(fn_is_cfg_test(
            "#[cfg(not(any(unix, not(test))))] fn f() {}"
        ));
        assert!(fn_is_cfg_test("#[cfg(unix)] #[cfg(test)] fn f() {}"));

        assert!(!fn_is_cfg_test("#[cfg(not(test))] fn f() {}"));
        assert!(!fn_is_cfg_test("#[cfg(all(unix, not(test)))] fn f() {}"));
        assert!(!fn_is_cfg_test(
            "#[cfg(any(test, feature = \"bench\"))] fn f() {}"
        ));
        assert!(!fn_is_cfg_test("#[cfg(any(unix, not(test)))] fn f() {}"));
        assert!(!fn_is_cfg_test("#[cfg(not(all(unix, test)))] fn f() {}"));
        assert!(!fn_is_cfg_test("#[cfg(feature = \"test\")] fn f() {}"));
        assert!(!fn_is_cfg_test(
            "#[cfg(feature = \"test_helpers\")] fn f() {}"
        ));
        assert!(!fn_is_cfg_test(
            "#[cfg_attr(test, allow(unused))] fn f() {}"
        ));
    }

    #[test]
    fn walk_live_code_visits_cfg_not_test_and_skips_cfg_test() {
        let file = syn::parse_file(
            r#"
            #[cfg(not(test))]
            fn live() {
                let _ = "live-lit";
            }

            #[cfg(test)]
            fn helper() {
                let _ = "test-lit";
            }
            "#,
        )
        .expect("valid rust");
        let mut lits = Vec::new();
        walk_live_code(&file, |func, node| {
            if let Node::Lit(lit) = node {
                lits.push((func.to_string(), lit.value()));
            }
        });
        assert_eq!(lits, vec![("live".to_string(), "live-lit".to_string())]);
    }
}
