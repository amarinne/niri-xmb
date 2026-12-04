//! Every `ControlCommand` variant must be parsed, serialized, and exercised in
//! `control_protocol.rs::tests::command_serialization_round_trips`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::visit::Visit;

use super::super::{Finding, Rule, WorkspaceFinding, WorkspaceRule};
use super::{is_cfg_test, line_of_spanned};

pub const RULE: Rule = Rule {
    name: "ipc-command-parity",
    check,
};

pub const WORKSPACE_RULE: WorkspaceRule = WorkspaceRule {
    name: "ipc-command-dispatch-parity",
    check: check_workspace,
};

const IPC_FILE: &str = "crates/niri-xmb/src/control_protocol.rs";
const CLI_FILE: &str = "crates/niri-xmb/src/cli.rs";
const CONTROL_FILE: &str = "crates/niri-xmb/src/control.rs";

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

    let mut file_consts: BTreeMap<String, &syn::Expr> = BTreeMap::new();
    collect_const_bindings(&file.items, &mut file_consts);

    let mut parse_hits = BTreeSet::new();
    let mut roundtrip_hits = BTreeSet::new();
    let mut found_parse = false;
    let mut found_roundtrip = false;
    let mut found_roundtrip_loop = false;
    let mut roundtrip_line = 1;

    for item in &file.items {
        match item {
            syn::Item::Fn(func) if func.sig.ident == "parse_command" => {
                found_parse = true;
                collect_control_variants_in_block(&func.block, &mut parse_hits);
            }
            syn::Item::Mod(module) if module.ident == "tests" => {
                if let Some((_, items)) = &module.content {
                    let mut mod_consts = file_consts.clone();
                    collect_const_bindings(items, &mut mod_consts);
                    for sub in items {
                        if let syn::Item::Fn(func) = sub
                            && func.sig.ident == "command_serialization_round_trips"
                        {
                            found_roundtrip = true;
                            roundtrip_line = super::line_of_spanned(func);
                            found_roundtrip_loop = collect_roundtrip_loop_variants(
                                &func.block,
                                &mod_consts,
                                &mut roundtrip_hits,
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let mut findings = Vec::new();
    if !found_parse {
        findings.push(Finding::at(
            1,
            "missing `parse_command` in control_protocol.rs",
        ));
    }
    if !found_roundtrip {
        findings.push(Finding::at(
            1,
            "missing `tests::command_serialization_round_trips` in control_protocol.rs",
        ));
    } else if !found_roundtrip_loop {
        findings.push(Finding::at(
            roundtrip_line,
            "`tests::command_serialization_round_trips` must iterate commands in a `for` loop calling both `serialize_command` and `parse_command`",
        ));
    }
    for (variant, line) in &variants {
        if found_parse && !parse_hits.contains(variant) {
            findings.push(Finding::at(
                *line,
                format!("ControlCommand::{variant} is not constructed by `parse_command`"),
            ));
        }
        if found_roundtrip_loop && !roundtrip_hits.contains(variant) {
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

fn collect_const_bindings<'a>(items: &'a [syn::Item], out: &mut BTreeMap<String, &'a syn::Expr>) {
    for item in items {
        if let syn::Item::Const(item_const) = item {
            out.insert(item_const.ident.to_string(), &item_const.expr);
        }
    }
}

fn collect_roundtrip_loop_variants<'a>(
    block: &'a syn::Block,
    outer_consts: &BTreeMap<String, &'a syn::Expr>,
    out: &mut BTreeSet<String>,
) -> bool {
    struct LoopFinder<'a, 'b> {
        bindings: BTreeMap<String, &'a syn::Expr>,
        found_loop: bool,
        out: &'b mut BTreeSet<String>,
    }

    impl<'a> Visit<'a> for LoopFinder<'a, '_> {
        fn visit_block(&mut self, node: &'a syn::Block) {
            let saved = self.bindings.clone();
            for stmt in &node.stmts {
                match stmt {
                    syn::Stmt::Item(syn::Item::Const(item_const)) => {
                        self.bindings
                            .insert(item_const.ident.to_string(), &item_const.expr);
                    }
                    syn::Stmt::Local(local) => {
                        if let Some(init) = &local.init
                            && let Some(ident) = binding_ident(&local.pat)
                        {
                            self.bindings.insert(ident, &init.expr);
                        }
                    }
                    _ => {}
                }
                self.visit_stmt(stmt);
            }
            self.bindings = saved;
        }

        fn visit_expr_for_loop(&mut self, node: &'a syn::ExprForLoop) {
            if body_calls_roundtrip(&node.body) {
                self.found_loop = true;
                collect_variants_from_iter_expr(&node.expr, &self.bindings, self.out);
            }
            syn::visit::visit_expr_for_loop(self, node);
        }
    }

    let mut finder = LoopFinder {
        bindings: outer_consts.clone(),
        found_loop: false,
        out,
    };
    finder.visit_block(block);
    finder.found_loop
}

fn binding_ident(pat: &syn::Pat) -> Option<String> {
    match pat {
        syn::Pat::Ident(pat_ident) => Some(pat_ident.ident.to_string()),
        syn::Pat::Type(pat_type) => binding_ident(&pat_type.pat),
        syn::Pat::Paren(pat_paren) => binding_ident(&pat_paren.pat),
        _ => None,
    }
}

fn iter_binding_name(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Path(expr_path) if expr_path.qself.is_none() => {
            expr_path.path.get_ident().map(ToString::to_string)
        }
        syn::Expr::Reference(reference) => iter_binding_name(&reference.expr),
        syn::Expr::Paren(paren) => iter_binding_name(&paren.expr),
        syn::Expr::Group(group) => iter_binding_name(&group.expr),
        syn::Expr::MethodCall(call) => iter_binding_name(&call.receiver),
        _ => None,
    }
}

fn collect_variants_from_iter_expr(
    expr: &syn::Expr,
    bindings: &BTreeMap<String, &syn::Expr>,
    out: &mut BTreeSet<String>,
) {
    collect_control_variants_in_expr(expr, out);
    if let Some(name) = iter_binding_name(expr)
        && let Some(bound_expr) = bindings.get(&name)
    {
        collect_control_variants_in_expr(bound_expr, out);
    }
}

fn body_calls_roundtrip(block: &syn::Block) -> bool {
    struct CallChecker {
        calls_serialize: bool,
        calls_parse: bool,
    }

    impl CallChecker {
        fn record(&mut self, name: &str) {
            if name == "serialize_command" {
                self.calls_serialize = true;
            } else if name == "parse_command" {
                self.calls_parse = true;
            }
        }

        fn scan_tokens(&mut self, tokens: TokenStream) {
            let list: Vec<TokenTree> = tokens.into_iter().collect();
            for (index, token) in list.iter().enumerate() {
                match token {
                    TokenTree::Ident(ident) => {
                        let next_is_call = matches!(
                            list.get(index + 1),
                            Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis
                        );
                        if next_is_call {
                            self.record(&ident.to_string());
                        }
                    }
                    TokenTree::Group(group) => self.scan_tokens(group.stream()),
                    _ => {}
                }
            }
        }
    }

    impl Visit<'_> for CallChecker {
        fn visit_expr_call(&mut self, node: &syn::ExprCall) {
            if let syn::Expr::Path(path) = node.func.as_ref()
                && let Some(last) = path.path.segments.last()
            {
                self.record(&last.ident.to_string());
            }
            syn::visit::visit_expr_call(self, node);
        }

        fn visit_macro(&mut self, node: &syn::Macro) {
            self.scan_tokens(node.tokens.clone());
        }
    }

    let mut checker = CallChecker {
        calls_serialize: false,
        calls_parse: false,
    };
    checker.visit_block(block);
    checker.calls_serialize && checker.calls_parse
}

struct VariantVisitor<'a>(&'a mut BTreeSet<String>);

impl VariantVisitor<'_> {
    fn scan_tokens(&mut self, tokens: TokenStream) {
        let list: Vec<TokenTree> = tokens.into_iter().collect();
        for index in 0..list.len() {
            match &list[index] {
                TokenTree::Ident(ident) if ident == "ControlCommand" => {
                    if let (
                        Some(TokenTree::Punct(p1)),
                        Some(TokenTree::Punct(p2)),
                        Some(TokenTree::Ident(variant)),
                    ) = (
                        list.get(index + 1),
                        list.get(index + 2),
                        list.get(index + 3),
                    ) && p1.as_char() == ':'
                        && p2.as_char() == ':'
                    {
                        self.0.insert(variant.to_string());
                    }
                }
                TokenTree::Group(group) => self.scan_tokens(group.stream()),
                _ => {}
            }
        }
    }
}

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

    fn visit_macro(&mut self, node: &syn::Macro) {
        self.scan_tokens(node.tokens.clone());
    }
}

fn collect_control_variants_in_block(block: &syn::Block, out: &mut BTreeSet<String>) {
    VariantVisitor(out).visit_block(block);
}

fn collect_control_variants_in_expr(expr: &syn::Expr, out: &mut BTreeSet<String>) {
    VariantVisitor(out).visit_expr(expr);
}

/// Cross-file parity: every `ControlCommand` variant (except `Subscribe`,
/// which streams via `subscribe::run_subscribe_client`) must be constructed
/// in `cli.rs`, and `control.rs::handle_control` must not use a wildcard arm
/// when dispatching `request.command`.
pub fn check_workspace(sources: &[(String, String)]) -> Vec<WorkspaceFinding> {
    let Some(ipc_src) = sources.iter().find(|(p, _)| p == IPC_FILE).map(|(_, s)| s) else {
        return Vec::new();
    };
    let ipc_file = super::parse(Path::new(IPC_FILE), ipc_src);
    let mut variants = Vec::new();
    for item in &ipc_file.items {
        if let syn::Item::Enum(en) = item
            && en.ident == "ControlCommand"
        {
            for variant in &en.variants {
                variants.push((variant.ident.to_string(), line_of_spanned(variant)));
            }
        }
    }
    if variants.is_empty() {
        return Vec::new();
    }

    let mut findings = Vec::new();

    if let Some(cli_src) = sources.iter().find(|(p, _)| p == CLI_FILE).map(|(_, s)| s) {
        let cli_file = super::parse(Path::new(CLI_FILE), cli_src);
        let mut cli_hits = BTreeSet::new();
        collect_live_control_variants(&cli_file.items, &mut cli_hits);
        for (variant, line) in &variants {
            if variant == "Subscribe" {
                continue;
            }
            if !cli_hits.contains(variant) {
                findings.push(WorkspaceFinding {
                    path: IPC_FILE.to_string(),
                    line: *line,
                    message: format!(
                        "ControlCommand::{variant} is not dispatched from `{CLI_FILE}`"
                    ),
                });
            }
        }
    }

    if let Some(control_src) = sources
        .iter()
        .find(|(p, _)| p == CONTROL_FILE)
        .map(|(_, s)| s)
    {
        let control_file = super::parse(Path::new(CONTROL_FILE), control_src);
        let mut wildcard_lines = Vec::new();
        find_control_match_wildcards(&control_file, &mut wildcard_lines);
        for line in wildcard_lines {
            findings.push(WorkspaceFinding {
                path: CONTROL_FILE.to_string(),
                line,
                message: "handle_control match on `request.command` must not use a wildcard `_` arm; handle every ControlCommand variant explicitly".to_string(),
            });
        }
    }

    findings
}

fn collect_live_control_variants(items: &[syn::Item], out: &mut BTreeSet<String>) {
    for item in items {
        match item {
            syn::Item::Mod(m) if is_cfg_test(&m.attrs) => {}
            syn::Item::Fn(f) if super::is_test_fn(&f.attrs) => {}
            syn::Item::Impl(imp) if is_cfg_test(&imp.attrs) => {}
            syn::Item::Mod(m) => {
                if let Some((_, nested)) = &m.content {
                    collect_live_control_variants(nested, out);
                }
            }
            other => VariantVisitor(out).visit_item(other),
        }
    }
}

fn find_control_match_wildcards(file: &syn::File, out: &mut Vec<usize>) {
    struct Finder<'a>(&'a mut Vec<usize>);
    impl Visit<'_> for Finder<'_> {
        fn visit_item_mod(&mut self, node: &syn::ItemMod) {
            if !is_cfg_test(&node.attrs) {
                syn::visit::visit_item_mod(self, node);
            }
        }
        fn visit_impl_item_fn(&mut self, node: &syn::ImplItemFn) {
            if node.sig.ident == "handle_control" {
                syn::visit::visit_block(self, &node.block);
            }
        }
        fn visit_expr_match(&mut self, node: &syn::ExprMatch) {
            let is_request_command = matches!(
                node.expr.as_ref(),
                syn::Expr::Field(field)
                    if matches!(&field.member, syn::Member::Named(id) if id == "command")
            );
            if is_request_command {
                for arm in &node.arms {
                    if matches!(arm.pat, syn::Pat::Wild(_)) {
                        self.0.push(line_of_spanned(&arm.pat));
                    }
                }
            }
            syn::visit::visit_expr_match(self, node);
        }
    }
    Finder(out).visit_file(file);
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
                    let commands = [ControlCommand::Show, ControlCommand::Quit];
                    for command in commands {
                        assert_eq!(
                            parse_command(&serialize_command(command.clone())),
                            Ok(command)
                        );
                    }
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
                    let _ = [ControlCommand::Quit];
                    for command in [ControlCommand::Show] {
                        let wire = serialize_command(command.clone());
                        assert_eq!(parse_command(&wire), Ok(command));
                    }
                }
            }
        "#;
        let findings = check(Path::new(IPC_FILE), source);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("Quit"));
    }

    #[test]
    fn bad_case_rejects_discarded_variant_array() {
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
        let findings = check(Path::new(IPC_FILE), source);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("for"));
    }

    #[test]
    fn good_case_workspace_dispatch_parity() {
        let sources = vec![
            (
                IPC_FILE.to_string(),
                "pub enum ControlCommand { Show, Subscribe { client: String }, Quit }\n".to_string(),
            ),
            (
                CLI_FILE.to_string(),
                "fn run() { let _ = (ControlCommand::Show, ControlCommand::Quit); }\n".to_string(),
            ),
            (
                CONTROL_FILE.to_string(),
                "impl DaemonCore { fn handle_control(&mut self, request: Req) { match request.command { ControlCommand::Show => {}, ControlCommand::Subscribe { .. } => {}, ControlCommand::Quit => {} } } }\n".to_string(),
            ),
        ];
        assert!(check_workspace(&sources).is_empty());
    }

    #[test]
    fn bad_case_workspace_flags_missing_cli_and_wildcard_control() {
        let sources = vec![
            (
                IPC_FILE.to_string(),
                "pub enum ControlCommand { Show, Ping }\n".to_string(),
            ),
            (
                CLI_FILE.to_string(),
                "fn run() { let _ = ControlCommand::Show; }\n".to_string(),
            ),
            (
                CONTROL_FILE.to_string(),
                "impl DaemonCore { fn handle_control(&mut self, request: Req) { match request.command { ControlCommand::Show => {}, _ => {} } } }\n".to_string(),
            ),
        ];
        let findings = check_workspace(&sources);
        assert_eq!(findings.len(), 2, "{findings:?}");
        assert!(findings.iter().any(|f| f.message.contains("Ping")));
        assert!(findings.iter().any(|f| f.message.contains("wildcard")));
    }
}
