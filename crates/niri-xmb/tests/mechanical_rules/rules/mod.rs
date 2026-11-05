//! Rule modules and the small AST helpers they share.
//!
//! Rules use the Rust parser (`syn`) rather than line matching, so a string
//! literal or a comment cannot trip them.

pub mod core_ambient_clock;
pub mod studio_field_activation;
pub mod studio_glyph;
pub mod studio_numeric_widget;
pub mod studio_pointer_only;

use std::path::Path;

use proc_macro2::Span;
use syn::spanned::Spanned;

/// Parse a source file, failing loudly: a rule that cannot see the AST must
/// not silently pass.
pub fn parse(path: &Path, source: &str) -> syn::File {
    syn::parse_file(source).unwrap_or_else(|error| panic!("parse {}: {error}", path.display()))
}

/// Whether an attribute list marks an item as test-only code.
pub fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && matches!(
                &attr.meta,
                syn::Meta::List(list) if list.tokens.to_string().contains("test")
            )
    })
}

pub fn line_of(span: Span) -> usize {
    span.start().line
}

pub fn line_of_spanned(node: &impl Spanned) -> usize {
    line_of(node.span())
}
