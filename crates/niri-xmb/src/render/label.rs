use crate::text::TextRenderer;
use std::borrow::Cow;

pub(super) fn truncate_label(label: &str, max_chars: usize) -> Cow<'_, str> {
    let mut chars = label.char_indices();
    for _ in 0..max_chars {
        if chars.next().is_none() {
            return Cow::Borrowed(label);
        }
    }
    if let Some((byte_idx, _)) = chars.next() {
        let mut truncated = String::with_capacity(byte_idx + '…'.len_utf8());
        truncated.push_str(&label[..byte_idx]);
        truncated.push('…');
        Cow::Owned(truncated)
    } else {
        Cow::Borrowed(label)
    }
}

/// Truncate a title to the space available beside a vertically stacked icon.
/// Text is measured with the active font because character count alone does
/// not keep wide glyphs inside a compact portrait canvas.
pub(super) fn truncate_label_to_width<'a>(
    text: &mut TextRenderer,
    label: &'a str,
    max_width: f32,
    size: f32,
) -> Cow<'a, str> {
    if max_width <= 0.0 || label.is_empty() {
        return Cow::Borrowed("");
    }
    if text.measure(label, size) <= max_width {
        return Cow::Borrowed(label);
    }
    const ELLIPSIS: &str = "…";
    if text.measure(ELLIPSIS, size) > max_width {
        return Cow::Borrowed("");
    }

    let mut boundaries: Vec<usize> = label.char_indices().map(|(at, _)| at).collect();
    boundaries.push(label.len());
    let mut candidate = String::with_capacity(label.len() + ELLIPSIS.len());
    let mut fits = 0usize;
    let mut over = boundaries.len() - 1;
    while over - fits > 1 {
        let middle = fits + (over - fits) / 2;
        candidate.clear();
        candidate.push_str(&label[..boundaries[middle]]);
        candidate.push_str(ELLIPSIS);
        if text.measure(&candidate, size) <= max_width {
            fits = middle;
        } else {
            over = middle;
        }
    }

    if fits == 0 {
        Cow::Borrowed(ELLIPSIS)
    } else {
        let mut result = String::with_capacity(boundaries[fits] + ELLIPSIS.len());
        result.push_str(&label[..boundaries[fits]]);
        result.push_str(ELLIPSIS);
        Cow::Owned(result)
    }
}
