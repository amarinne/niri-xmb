//! Rule-runner plumbing: scan the workspace and collect findings.
//!
//! There is no baseline. Any finding fails the run.

use std::path::{Path, PathBuf};

pub mod rules;

/// One violation, located for the failure message.
#[derive(Debug)]
pub struct Finding {
    pub line: usize,
    pub message: String,
}

impl Finding {
    pub fn at(line: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }
}

/// A rule is a pure function over one source file.
pub struct Rule {
    pub name: &'static str,
    pub check: fn(&Path, &str) -> Vec<Finding>,
}

fn all() -> &'static [Rule] {
    &[
        rules::allow_ratchet::RULE,
        rules::bin_no_lib_redeclare::RULE,
        rules::cli_signed_arg_negative::RULE,
        rules::ipc_command_parity::RULE,
        rules::studio_numeric_widget::RULE,
        rules::studio_pointer_only::RULE,
        rules::studio_glyph::RULE,
        rules::studio_field_activation::RULE,
        rules::studio_process_boundary::RULE,
        rules::core_ambient_clock::RULE,
        rules::daemon_layer_boundaries::RULE,
        rules::ux_inline_warning::RULE,
        rules::ux_scroll_write::RULE,
        rules::ux_palette_literal::RULE,
        rules::ux_label_rationale::RULE,
        rules::ux_copy::RULE,
    ]
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every Rust source in the workspace, sorted and repo-relative.
fn rust_sources() -> Vec<(String, String)> {
    let root = repo_root();
    let mut paths = Vec::new();
    collect_rust(&root.join("crates"), &mut paths);
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let source = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
            let relative = path
                .strip_prefix(&root)
                .expect("source under repo root")
                .to_string_lossy()
                .replace('\\', "/");
            (relative, source)
        })
        .collect()
}

fn collect_rust(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in
        std::fs::read_dir(dir).unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
    {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rust(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

pub fn assert_no_findings() {
    assert_registry();
    let mut failures = Vec::new();
    for (relative, source) in rust_sources() {
        let path = Path::new(&relative);
        for rule in all() {
            for finding in (rule.check)(path, &source) {
                failures.push(format!(
                    "{} {} line {}: {}",
                    rule.name, relative, finding.line, finding.message
                ));
            }
        }
    }
    if !failures.is_empty() {
        panic!(
            "mechanical rules found {} violation(s):\n\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
}

fn assert_registry() {
    let names: Vec<_> = all().iter().map(|rule| rule.name).collect();
    let mut unique = names.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(names.len(), unique.len(), "duplicate rule names: {names:?}");
    for name in &names {
        assert!(
            !name.contains('\t'),
            "rule name may not contain a tab: {name}"
        );
    }
}
