//! Source files stay at or below 2500 lines.
//!
//! `scripts/check.sh` has warned about this limit since the first split; the
//! rule makes it fail. The two files already over it are baselined, so new
//! growth in either is allowed up to the current size (the count is one per
//! file), while a third oversized file fails immediately.

use std::path::Path;

use super::super::{Finding, Rule};

pub const RULE: Rule = Rule {
    name: "file-length",
    check,
};

pub const LIMIT: usize = 2500;

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let lines = source.lines().count();
    if lines > LIMIT {
        vec![Finding::at(
            LIMIT + 1,
            format!(
                "{} has {lines} lines; split it (limit {LIMIT})",
                path.display()
            ),
        )]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source_with_lines(lines: usize) -> String {
        vec!["fn item() {}"; lines].join("\n")
    }

    #[test]
    fn good_case_is_at_the_limit() {
        let source = source_with_lines(LIMIT);
        assert!(check(Path::new("crates/ok.rs"), &source).is_empty());
    }

    #[test]
    fn bad_case_is_one_line_over() {
        let source = source_with_lines(LIMIT + 1);
        assert_eq!(check(Path::new("crates/long.rs"), &source).len(), 1);
    }
}
