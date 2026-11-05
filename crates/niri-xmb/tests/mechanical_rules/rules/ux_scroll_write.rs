//! Only verb and key moves scroll the studio page.
//!
//! UX_RULES.md UX-R-002 (owner, 2026-11-05): "right now when i click some
//! item it force scroll down. that cause unexpected behaviour ui should not
//! move like that user should feel in control." A programmatic scroll is
//! allowed only at the sites in `ALLOWED_SITES`, each driven by a verb or a
//! page key. The runtime lint `ux_pointer_click_never_scrolls` proves that a
//! pointer click does not reach them.

use std::path::Path;

use super::super::{Finding, Rule};
use super::{Known, Node};

pub const RULE: Rule = Rule {
    name: "ux-scroll-write",
    check,
};

/// egui calls that move a scroll area.
const SCROLL_WRITES: &[&str] = &[
    "scroll_to_rect",
    "scroll_to_rect_animation",
    "scroll_to_cursor",
    "scroll_to_cursor_animation",
    "scroll_to_me",
    "scroll_to_me_animation",
    "scroll_with_delta",
    "scroll_with_delta_animation",
    "vertical_scroll_offset",
    "horizontal_scroll_offset",
    "scroll_offset",
];

/// `(file under the studio src/, function, what drives it)`.
pub const ALLOWED_SITES: &[(&str, &str, &str)] = &[
    (
        "focus.rs",
        "reveal_focus",
        "the ring moved by a verb scrolls into view when it is outside the viewport",
    ),
    (
        "ui.rs",
        "paint_page_ring",
        "the ring moved by a verb or key scrolls into view",
    ),
    ("ui.rs", "content", "PageUp and PageDown scroll the page"),
];

/// Existing scroll writes outside the allowed sites, each tracked by an
/// issue label. Remove an entry when its function stops scrolling.
pub const KNOWN_VIOLATIONS: &[Known] = &[
    Known {
        file: "bindings.rs",
        function: "buttons_dock",
        issue: "UXF-2 opening the dock scrolls the page to it",
    },
    Known {
        file: "sections/keyboard.rs",
        function: "keymap_list",
        issue: "UXF-2 Keyboard results scroll to the focused row",
    },
];

pub fn check(path: &Path, source: &str) -> Vec<Finding> {
    let Some(local) = super::studio_local(path) else {
        return Vec::new();
    };
    let file = super::parse(path, source);
    let mut hits = Vec::new();
    super::walk_live_code(&file, |function, node| {
        let Node::Expr(syn::Expr::MethodCall(call)) = node else {
            return;
        };
        if !SCROLL_WRITES.iter().any(|name| call.method == name) {
            return;
        }
        if ALLOWED_SITES
            .iter()
            .any(|(file, site, _)| *file == local && *site == function)
        {
            return;
        }
        hits.push((
            function.to_string(),
            Finding::at(
                super::line_of_spanned(&call.method),
                format!(
                    "`{}` scrolls the page outside a verb-driven site; only verb and key moves scroll (UX-R-002)",
                    call.method
                ),
            ),
        ));
    });
    super::apply_known(&local, KNOWN_VIOLATIONS, hits, RULE.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "crates/niri-xmb-config-studio/src/sections/example.rs";

    #[test]
    fn good_case_no_programmatic_scroll() {
        let source = "fn row(ui: &mut Ui) { if ui.button(\"Open\").clicked() { open(); } }";
        assert!(check(Path::new(PAGE), source).is_empty());
    }

    #[test]
    fn bad_case_click_scrolls_the_page() {
        let source = r#"
            fn row(ui: &mut Ui, rect: Rect) {
                if ui.button("Open").clicked() { ui.scroll_to_rect(rect, None); }
                ScrollArea::vertical().vertical_scroll_offset(0.0).show(ui, |_| {});
            }
        "#;
        assert_eq!(check(Path::new(PAGE), source).len(), 2);
    }

    #[test]
    fn allowed_site_and_test_code_pass() {
        let ring = "impl App { fn paint_page_ring(&self, ui: &mut Ui, r: Rect) { ui.scroll_to_rect(r, None); } }";
        let path = Path::new("crates/niri-xmb-config-studio/src/ui.rs");
        assert!(check(path, ring).is_empty());
        let test = r#"
            fn row(ui: &mut Ui, rect: Rect) {
                #[cfg(test)]
                if probe() { ui.scroll_to_rect(rect, None); }
            }
        "#;
        assert!(check(Path::new(PAGE), test).is_empty());
    }

    #[test]
    fn known_and_allowed_entries_name_real_files() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../niri-xmb-config-studio/src");
        for entry in KNOWN_VIOLATIONS {
            assert!(src.join(entry.file).is_file(), "{} is gone", entry.file);
        }
        for (file, _, _) in ALLOWED_SITES {
            assert!(src.join(file).is_file(), "{file} is gone");
        }
    }
}
