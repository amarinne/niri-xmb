//! Rule-runner plumbing: scan, aggregate, and ratchet against the baseline.
//!
//! Baseline lines are `rule<TAB>path<TAB>count`. Counts must match exactly:
//! a new finding fails, and a fixed finding fails until the baseline is
//! refrozen. That is the point of the ratchet.

use std::collections::BTreeMap;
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

pub fn all() -> &'static [Rule] {
    &[
        rules::file_length::RULE,
        rules::studio_numeric_widget::RULE,
        rules::studio_glyph::RULE,
        rules::core_ambient_clock::RULE,
    ]
}

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn baseline_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mechanical_rules/baseline.tsv")
}

/// Every Rust source in the workspace, sorted and repo-relative.
pub fn rust_sources() -> Vec<(String, String)> {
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

type Key = (String, String);

fn read_baseline() -> BTreeMap<Key, usize> {
    let path = baseline_path();
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "read baseline {}: {error}\nRefreeze with UPDATE_RULES_BASELINE=1 cargo test -p niri-xmb --test mechanical_rules",
            path.display()
        )
    });
    let mut baseline = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split('\t');
        let (Some(rule), Some(file), Some(count)) = (fields.next(), fields.next(), fields.next())
        else {
            panic!(
                "baseline line {}: expected rule<TAB>path<TAB>count",
                index + 1
            );
        };
        assert!(
            fields.next().is_none(),
            "baseline line {}: extra fields",
            index + 1
        );
        let count: usize = count
            .parse()
            .unwrap_or_else(|_| panic!("baseline line {}: count is not a number", index + 1));
        baseline.insert((rule.to_string(), file.to_string()), count);
    }
    baseline
}

fn collect_findings() -> BTreeMap<Key, Vec<Finding>> {
    let sources = rust_sources();
    let mut findings: BTreeMap<Key, Vec<Finding>> = BTreeMap::new();
    for rule in all() {
        for (relative, source) in &sources {
            let path = Path::new(relative);
            for finding in (rule.check)(path, source) {
                findings
                    .entry((rule.name.to_string(), relative.clone()))
                    .or_default()
                    .push(finding);
            }
        }
    }
    findings
}

pub fn assert_matches_baseline() {
    assert_registry();
    let findings = collect_findings();
    let current: BTreeMap<Key, usize> = findings
        .iter()
        .map(|(key, found)| (key.clone(), found.len()))
        .collect();
    if std::env::var_os("UPDATE_RULES_BASELINE").is_some() {
        write_baseline(&current);
        return;
    }
    let baseline = read_baseline();
    if findings.is_empty() && baseline.is_empty() {
        return;
    }
    let mut failures = Vec::new();
    for (key, count) in &current {
        match baseline.get(key) {
            None => failures.push(format!(
                "new violation: {} {} ({}x)\n{}",
                key.0,
                key.1,
                count,
                describe(&findings[key])
            )),
            Some(expected) if count > expected => failures.push(format!(
                "violation count rose: {} {} ({} -> {})\n{}",
                key.0,
                key.1,
                expected,
                count,
                describe(&findings[key])
            )),
            Some(_) => {}
        }
    }
    for (key, expected) in &baseline {
        match current.get(key) {
            None => failures.push(format!(
                "stale baseline entry: {} {} ({} -> 0). Lower the baseline.",
                key.0, key.1, expected
            )),
            Some(count) if count < expected => failures.push(format!(
                "violation count fell: {} {} ({} -> {}). Lower the baseline.",
                key.0, key.1, expected, count
            )),
            Some(_) => {}
        }
    }
    if !failures.is_empty() {
        panic!(
            "mechanical rules do not match tests/mechanical_rules/baseline.tsv\n\n{}\n\n\
             Fix the code; never add an entry to pass new code. When a fix removes a\n\
             violation, refreeze with:\n  \
             UPDATE_RULES_BASELINE=1 cargo test -p niri-xmb --test mechanical_rules",
            failures.join("\n\n")
        );
    }
}

fn describe(findings: &[Finding]) -> String {
    findings
        .iter()
        .map(|finding| format!("  line {}: {}", finding.line, finding.message))
        .collect::<Vec<_>>()
        .join("\n")
}

fn write_baseline(counts: &BTreeMap<Key, usize>) {
    let mut text = String::from(
        "# Mechanical-rule ratchet. Generated by UPDATE_RULES_BASELINE=1.\n\
         # Lower entries when fixing code; never add an entry to pass new code.\n",
    );
    for ((rule, file), count) in counts {
        text.push_str(&format!("{rule}\t{file}\t{count}\n"));
    }
    std::fs::write(baseline_path(), text).expect("write mechanical rules baseline");
    eprintln!("refroze {}", baseline_path().display());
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
