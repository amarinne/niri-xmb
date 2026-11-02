//! The studio font lacks these glyphs; text literals must not draw boxes.
//!
//! AGENTS.md, "Font glyphs": the font lacks `☷ ✓ ✕ →`. Use text or painted
//! icons. Only string literals are checked, so documentation comments may
//! still name the code points.

use std::path::Path;

use syn::visit::Visit;

use super::super::{Finding, Rule};

pub const RULE: Rule = Rule {
    name: "studio-glyph",
    check,
};

const STUDIO_SRC: &str = "crates/niri-xmb-config-studio/src/";
const FORBIDDEN: &[char] = &['\u{2637}', '\u{2713}', '\u{2715}', '\u{2192}'];

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let relative = path.to_string_lossy().replace('\\', "/");
    if !relative.starts_with(STUDIO_SRC) {
        return Vec::new();
    }
    let file = super::parse(path, source);
    let mut visitor = GlyphVisitor {
        findings: Vec::new(),
    };
    visitor.visit_file(&file);
    visitor.findings
}

struct GlyphVisitor {
    findings: Vec<Finding>,
}

impl Visit<'_> for GlyphVisitor {
    /// `///` and `//!` comments parse as `#[doc = "..."]`; they are prose, not UI text.
    fn visit_attribute(&mut self, node: &syn::Attribute) {
        if !node.path().is_ident("doc") {
            syn::visit::visit_attribute(self, node);
        }
    }

    fn visit_lit_str(&mut self, node: &syn::LitStr) {
        if let Some(glyph) = node.value().chars().find(|c| FORBIDDEN.contains(c)) {
            self.findings.push(Finding::at(
                super::line_of_spanned(node),
                format!(
                    "U+{:04X} {glyph} is missing from the studio font; use text or a painted icon",
                    glyph as u32
                ),
            ));
        }
        syn::visit::visit_lit_str(self, node);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_case_uses_supported_text() {
        let source = r#"const LABEL: &str = "Apply";"#;
        let path = Path::new("crates/niri-xmb-config-studio/src/sections/example.rs");
        assert!(check(path, source).is_empty());
    }

    #[test]
    fn bad_case_uses_a_missing_glyph() {
        let source = r#"const LABEL: &str = "Apply ✓";"#;
        let path = Path::new("crates/niri-xmb-config-studio/src/sections/example.rs");
        assert_eq!(check(path, source).len(), 1);
    }

    #[test]
    fn a_doc_comment_may_name_the_glyph() {
        let source = r#"
            /// Draws the mark because the font has no ✕ glyph.
            fn mark() {}
        "#;
        let path = Path::new("crates/niri-xmb-config-studio/src/sections/example.rs");
        assert!(check(path, source).is_empty());
    }

    #[test]
    fn a_comment_may_name_the_glyph() {
        let source = r#"
            // The old label used ✓ and drew a box.
            const LABEL: &str = "Apply";
        "#;
        let path = Path::new("crates/niri-xmb-config-studio/src/sections/example.rs");
        assert!(check(path, source).is_empty());
    }
}
