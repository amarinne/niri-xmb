//! Whole-crate module import cycle detector (shrink-only).
//!
//! Parses live `use crate::...` statements across `crates/niri-xmb/src/` and
//! `crates/niri-xmb-config-studio/src/` (ignoring `#[cfg(test)]` items and
//! test files) and computes strongly connected components of top-level modules.
//!
//! Existing cycles stay in `KNOWN_CYCLES` and may only shrink. Adding a new
//! cycle or growing an existing one fails the run; fixing a listed cycle fails
//! until its entry is removed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::super::{WorkspaceFinding, WorkspaceRule};
use super::is_cfg_test;

pub const WORKSPACE_RULE: WorkspaceRule = WorkspaceRule {
    name: "module-import-cycles",
    check,
};

struct KnownCycle {
    crate_name: &'static str,
    modules: &'static [&'static str],
}

const KNOWN_CYCLES: &[KnownCycle] = &[
    KnownCycle {
        crate_name: "niri-xmb",
        modules: &["daemon_core", "status"],
    },
    KnownCycle {
        crate_name: "niri-xmb-config-studio",
        modules: &["bindings", "controller"],
    },
];

pub fn check(sources: &[(String, String)]) -> Vec<WorkspaceFinding> {
    check_with_known(sources, KNOWN_CYCLES)
}

fn check_with_known(sources: &[(String, String)], known: &[KnownCycle]) -> Vec<WorkspaceFinding> {
    let mut findings = Vec::new();
    for (crate_name, prefix) in [
        ("niri-xmb", "crates/niri-xmb/src/"),
        (
            "niri-xmb-config-studio",
            "crates/niri-xmb-config-studio/src/",
        ),
    ] {
        let edges = collect_crate_edges(sources, prefix);
        let sccs = non_trivial_sccs(&edges);
        let mut used = vec![false; known.len()];

        for scc in sccs {
            let matched = known.iter().position(|entry| {
                entry.crate_name == crate_name
                    && entry.modules.len() == scc.len()
                    && entry.modules.iter().zip(&scc).all(|(a, b)| a == b)
            });
            match matched {
                Some(index) => used[index] = true,
                None => findings.push(WorkspaceFinding {
                    path: prefix.to_string(),
                    line: 1,
                    message: format!(
                        "new module import cycle in `{crate_name}`: {}",
                        scc.join(" <-> ")
                    ),
                }),
            }
        }

        for (entry, was_used) in known.iter().zip(used) {
            if entry.crate_name == crate_name && !was_used && !edges.is_empty() {
                findings.push(WorkspaceFinding {
                    path: prefix.to_string(),
                    line: 1,
                    message: format!(
                        "KNOWN_CYCLES lists `{crate_name}` cycle ({}) that no longer exists; remove it",
                        entry.modules.join(" <-> ")
                    ),
                });
            }
        }
    }
    findings
}

fn collect_crate_edges(
    sources: &[(String, String)],
    prefix: &str,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut known_modules = BTreeSet::new();
    let mut crate_files = Vec::new();
    for (relative, source) in sources {
        let Some(local) = relative.strip_prefix(prefix) else {
            continue;
        };
        if is_test_source(local) {
            continue;
        }
        let Some(module) = top_level_module(local) else {
            continue;
        };
        known_modules.insert(module.to_string());
        crate_files.push((relative.as_str(), module.to_string(), source.as_str()));
    }

    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for module in &known_modules {
        edges.entry(module.clone()).or_default();
    }
    for (relative, module, source) in crate_files {
        let file = super::parse(Path::new(relative), source);
        let mut imports = BTreeSet::new();
        collect_crate_imports(&file.items, &mut imports);
        let entry = edges.entry(module.clone()).or_default();
        for target in imports {
            if target != module && known_modules.contains(&target) {
                entry.insert(target);
            }
        }
    }
    edges
}

fn is_test_source(local: &str) -> bool {
    local.ends_with("/tests.rs")
        || local.ends_with("_tests.rs")
        || local.starts_with("journey/")
        || local.starts_with("bin/")
        || local == "test_fixtures.rs"
}

fn top_level_module(local: &str) -> Option<&str> {
    let first = local.split('/').next()?;
    let stem = first.strip_suffix(".rs").unwrap_or(first);
    if matches!(stem, "main" | "lib") {
        None
    } else {
        Some(stem)
    }
}

fn collect_crate_imports(items: &[syn::Item], out: &mut BTreeSet<String>) {
    for item in items {
        match item {
            syn::Item::Use(item_use) if !is_cfg_test(&item_use.attrs) => {
                collect_use_tree(&item_use.tree, false, out);
            }
            syn::Item::Mod(item_mod) if !is_cfg_test(&item_mod.attrs) => {
                if let Some((_, nested)) = &item_mod.content {
                    collect_crate_imports(nested, out);
                }
            }
            _ => {}
        }
    }
}

fn collect_use_tree(tree: &syn::UseTree, after_crate: bool, out: &mut BTreeSet<String>) {
    match tree {
        syn::UseTree::Path(path) => {
            let ident = path.ident.to_string();
            if after_crate {
                out.insert(ident);
            } else if ident == "crate" {
                collect_use_tree(&path.tree, true, out);
            }
        }
        syn::UseTree::Name(name) if after_crate => {
            out.insert(name.ident.to_string());
        }
        syn::UseTree::Rename(rename) if after_crate => {
            out.insert(rename.ident.to_string());
        }
        syn::UseTree::Group(group) => {
            for item in &group.items {
                collect_use_tree(item, after_crate, out);
            }
        }
        _ => {}
    }
}

/// Tarjan's algorithm: return all strongly connected components of size >= 2,
/// each sorted alphabetically, and the list itself sorted.
fn non_trivial_sccs(edges: &BTreeMap<String, BTreeSet<String>>) -> Vec<Vec<String>> {
    struct Tarjan<'a> {
        edges: &'a BTreeMap<String, BTreeSet<String>>,
        index: usize,
        indices: BTreeMap<String, usize>,
        lowlink: BTreeMap<String, usize>,
        stack: Vec<String>,
        on_stack: BTreeSet<String>,
        sccs: Vec<Vec<String>>,
    }

    impl Tarjan<'_> {
        fn strongconnect(&mut self, v: &str) {
            let v_idx = self.index;
            self.index += 1;
            self.indices.insert(v.to_string(), v_idx);
            self.lowlink.insert(v.to_string(), v_idx);
            self.stack.push(v.to_string());
            self.on_stack.insert(v.to_string());

            if let Some(neighbors) = self.edges.get(v) {
                for w in neighbors {
                    if !self.indices.contains_key(w) {
                        self.strongconnect(w);
                        let low = self.lowlink[v].min(self.lowlink[w]);
                        self.lowlink.insert(v.to_string(), low);
                    } else if self.on_stack.contains(w) {
                        let low = self.lowlink[v].min(self.indices[w]);
                        self.lowlink.insert(v.to_string(), low);
                    }
                }
            }

            if self.lowlink[v] == v_idx {
                let mut component = Vec::new();
                while let Some(w) = self.stack.pop() {
                    self.on_stack.remove(&w);
                    let done = w == v;
                    component.push(w);
                    if done {
                        break;
                    }
                }
                if component.len() >= 2 {
                    component.sort();
                    self.sccs.push(component);
                }
            }
        }
    }

    let mut tarjan = Tarjan {
        edges,
        index: 0,
        indices: BTreeMap::new(),
        lowlink: BTreeMap::new(),
        stack: Vec::new(),
        on_stack: BTreeSet::new(),
        sccs: Vec::new(),
    };

    for node in edges.keys() {
        if !tarjan.indices.contains_key(node) {
            tarjan.strongconnect(node);
        }
    }
    tarjan.sccs.sort();
    tarjan.sccs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(path, src)| ((*path).to_string(), (*src).to_string()))
            .collect()
    }

    #[test]
    fn good_case_acyclic_dag_passes() {
        let files = sources(&[
            ("crates/niri-xmb/src/a.rs", "use crate::b::B;\n"),
            ("crates/niri-xmb/src/b.rs", "use crate::c::C;\n"),
            ("crates/niri-xmb/src/c.rs", "pub struct C;\n"),
        ]);
        assert!(check_with_known(&files, &[]).is_empty());
    }

    #[test]
    fn bad_case_detects_two_and_three_node_cycles() {
        let two = sources(&[
            ("crates/niri-xmb/src/a.rs", "use crate::b::B;\n"),
            ("crates/niri-xmb/src/b.rs", "use crate::a::A;\n"),
        ]);
        let findings = check_with_known(&two, &[]);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("a <-> b"));

        let three = sources(&[
            (
                "crates/niri-xmb-config-studio/src/x.rs",
                "use crate::y::Y;\n",
            ),
            (
                "crates/niri-xmb-config-studio/src/y.rs",
                "use crate::z::Z;\n",
            ),
            (
                "crates/niri-xmb-config-studio/src/z.rs",
                "use crate::x::X;\n",
            ),
        ]);
        let findings = check_with_known(&three, &[]);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("x <-> y <-> z"));
    }

    #[test]
    fn good_case_ignores_cfg_test_back_edges() {
        let files = sources(&[
            ("crates/niri-xmb/src/a.rs", "use crate::b::B;\n"),
            (
                "crates/niri-xmb/src/b.rs",
                "#[cfg(test)]\nmod tests { use crate::a::A; }\n",
            ),
        ]);
        assert!(check_with_known(&files, &[]).is_empty());
    }

    #[test]
    fn bad_case_flags_resolved_known_cycle() {
        let files = sources(&[
            ("crates/niri-xmb/src/a.rs", "use crate::b::B;\n"),
            ("crates/niri-xmb/src/b.rs", "pub struct B;\n"),
        ]);
        let known = [KnownCycle {
            crate_name: "niri-xmb",
            modules: &["a", "b"],
        }];
        let findings = check_with_known(&files, &known);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("no longer exists"));
    }
}
