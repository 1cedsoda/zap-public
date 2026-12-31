//! Line and column lookup for byte offsets.

use std::fmt;
use std::ops::Range;

#[cfg(test)]
mod tests;

/// A zero-based line and column. The column counts chars (Unicode scalar values) from the line start.
/// `Display` prints the one-based `line:column` that editors and rendered diagnostics show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LineCol {
    pub line: u32,
    pub column: u32,
}

/// How a column counts: bytes (UTF-8 code units), UTF-16 code units (LSP), or chars (Unicode scalar
/// values, what [`LineIndex::line_col`] and rendered diagnostics use).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Encoding {
    Utf8,
    Utf16,
    Chars,
}

impl Encoding {
    fn width(self, c: char) -> usize {
        match self {
            Encoding::Utf8 => c.len_utf8(),
            Encoding::Utf16 => c.len_utf16(),
            Encoding::Chars => 1,
        }
    }
}

impl fmt::Display for LineCol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", u64::from(self.line) + 1, u64::from(self.column) + 1)
    }
}

/// The line starts of one text. A line ends at `\n`; a `\r` right before it belongs to the line break.
/// Offsets past the end are clamped to the end, offsets inside a char down to its first byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineIndex<'a> {
    text: &'a str,
    /// Byte offset of every line start; the first is 0.
    starts: Vec<usize>,
}

impl<'a> LineIndex<'a> {
    pub fn new(text: &'a str) -> LineIndex<'a> {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        LineIndex { text, starts }
    }

    pub fn text(&self) -> &'a str {
        self.text
    }

    /// Number of lines. An empty text has one line; a text ending in `\n` has an empty last line.
    pub fn line_count(&self) -> u32 {
        to_u32(self.starts.len())
    }

    /// `offset` clamped into the text and down to a char boundary.
    pub fn clamp(&self, offset: u32) -> usize {
        clamp(self.text, offset)
    }

    /// The zero-based line that contains `offset`.
    pub fn line_of(&self, offset: u32) -> u32 {
        to_u32(self.line_of_byte(self.clamp(offset)))
    }

    pub fn line_col(&self, offset: u32) -> LineCol {
        self.line_col_in(offset, Encoding::Chars)
    }

    /// Like [`LineIndex::line_col`], with the column counted in `encoding`.
    pub fn line_col_in(&self, offset: u32, encoding: Encoding) -> LineCol {
        let offset = self.clamp(offset);
        let line = self.line_of_byte(offset);
        let start = self.starts.get(line).copied().unwrap_or(0);
        let column = self
            .text
            .get(start..offset)
            .map_or(0, |s| s.chars().map(|c| encoding.width(c)).sum());
        LineCol {
            line: to_u32(line),
            column: to_u32(column),
        }
    }

    /// The byte range of `line` without its line break; `None` past the last line.
    pub fn line_range(&self, line: u32) -> Option<Range<usize>> {
        let line = line as usize;
        let start = *self.starts.get(line)?;
        let mut end = match self.starts.get(line + 1) {
            Some(&next) => next - 1,
            None => self.text.len(),
        };
        if end > start && self.text.as_bytes().get(end - 1) == Some(&b'\r') {
            end -= 1;
        }
        Some(start..end)
    }

    /// The text of `line` without its line break.
    pub fn line_text(&self, line: u32) -> Option<&'a str> {
        self.line_range(line).and_then(|range| self.text.get(range))
    }

    /// The byte offset where `line` starts.
    pub fn line_start(&self, line: u32) -> Option<u32> {
        self.starts.get(line as usize).map(|&start| to_u32(start))
    }

    /// The byte offset of `position`. A column past the end of its line gives the line end; a line past
    /// the last gives `None`.
    pub fn offset(&self, position: LineCol) -> Option<u32> {
        self.offset_in(position, Encoding::Chars)
    }

    /// Like [`LineIndex::offset`], with the column counted in `encoding`. A column inside a char (a UTF-16
    /// surrogate pair, a UTF-8 continuation byte) gives the start of that char.
    pub fn offset_in(&self, position: LineCol, encoding: Encoding) -> Option<u32> {
        let range = self.line_range(position.line)?;
        let line = self.text.get(range.clone())?;
        let target = position.column as usize;
        let mut units = 0;
        let mut byte = line.len();
        for (i, c) in line.char_indices() {
            let next = units + encoding.width(c);
            if next > target {
                byte = i;
                break;
            }
            units = next;
        }
        Some(to_u32(range.start + byte))
    }

    fn line_of_byte(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|&start| start <= offset)
            .saturating_sub(1)
    }
}

/// `offset` clamped into `text` and down to a char boundary.
pub(crate) fn clamp(text: &str, offset: u32) -> usize {
    let mut offset = (offset as usize).min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}
