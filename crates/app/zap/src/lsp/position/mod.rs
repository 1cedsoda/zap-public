//! Byte offsets (`zap_base::diag` spans) to LSP positions and back. LSP counts columns in UTF-16 code units (the
//! default position encoding, which every client supports).

use lsp_types::{Position, Range};

#[cfg(test)]
mod tests;

/// The line starts of one text.
#[derive(Clone, Debug)]
pub struct LineMap<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> LineMap<'a> {
    pub fn new(text: &'a str) -> LineMap<'a> {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        LineMap { text, starts }
    }

    /// The position of a byte offset; offsets past the end or inside a char are clamped down.
    pub fn position(&self, offset: u32) -> Position {
        let mut offset = (offset as usize).min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        let line = self.starts.partition_point(|s| *s <= offset).saturating_sub(1);
        let start = self.starts.get(line).copied().unwrap_or(0);
        let column: usize = self
            .text
            .get(start..offset)
            .unwrap_or("")
            .chars()
            .map(char::len_utf16)
            .sum();
        Position::new(to_u32(line), to_u32(column))
    }

    /// The byte offset of a position. A line past the end gives the end of the text, a column past the end
    /// of its line the end of the line (before the line break), a column inside a surrogate pair the char.
    pub fn offset(&self, position: Position) -> u32 {
        let Some(start) = self.starts.get(position.line as usize).copied() else {
            return to_u32(self.text.len());
        };
        let line = self.text.get(start..).unwrap_or("");
        let line = line.split('\n').next().unwrap_or("");
        let line = line.strip_suffix('\r').unwrap_or(line);
        let mut units = 0u32;
        for (i, c) in line.char_indices() {
            if units >= position.character {
                return to_u32(start + i);
            }
            units += to_u32(c.len_utf16());
            if units > position.character {
                return to_u32(start + i);
            }
        }
        to_u32(start + line.len())
    }

    pub fn range(&self, start: u32, end: u32) -> Range {
        Range::new(self.position(start), self.position(end))
    }

    /// The range of the whole text.
    pub fn full_range(&self) -> Range {
        self.range(0, to_u32(self.text.len()))
    }
}

pub(crate) fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
