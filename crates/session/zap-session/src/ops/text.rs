//! Places and numbers in source text.

use zap_base::diag::TextEdit;

pub(crate) fn edit(start: usize, end: usize, insert: impl Into<String>) -> TextEdit {
    TextEdit {
        start: start as u32,
        end: end as u32,
        insert: insert.into(),
    }
}

pub(crate) fn line_start(text: &str, at: usize) -> usize {
    text.get(..at).and_then(|s| s.rfind('\n')).map_or(0, |i| i + 1)
}

/// The offset of the `\n` ending the line of `at`, or the end of the text.
pub(crate) fn line_end(text: &str, at: usize) -> usize {
    text.get(at..)
        .and_then(|s| s.find('\n'))
        .map_or(text.len(), |i| at + i)
}

/// The end of `node`, or of a comment on the same line after it.
pub(crate) fn end_with_trailing_comment(text: &str, node_end: usize) -> usize {
    let rest = text.get(node_end..line_end(text, node_end)).unwrap_or("");
    let trimmed = rest.trim_start_matches([' ', '\t']);
    if trimmed.starts_with("//") {
        node_end + rest.trim_end().len()
    } else {
        node_end
    }
}

/// `v` in units of `1/scale` as a decimal with `unit`: `12_500_000` nm is `12.5mm`.
pub(crate) fn decimal(v: i64, scale: u64, digits: usize, unit: &str) -> String {
    let a = v.unsigned_abs();
    let (int, frac) = (a / scale, a % scale);
    let sign = if v < 0 { "-" } else { "" };
    if frac == 0 {
        format!("{sign}{int}{unit}")
    } else {
        let f = format!("{frac:0digits$}");
        format!("{sign}{int}.{}{unit}", f.trim_end_matches('0'))
    }
}
