//! A replacement of a byte range in a text: the edit type of the whole edit layer (the language server,
//! incremental reparsing, the operations and the editor protocol all speak it).

#[cfg(test)]
mod tests;

/// Replace the bytes `start..end` with `insert`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TextEdit {
    pub start: u32,
    pub end: u32,
    pub insert: String,
}

impl TextEdit {
    /// The edited text; `None` if the range is out of bounds, reversed or not on character boundaries.
    pub fn apply(&self, text: &str) -> Option<String> {
        let (start, end) = (self.start as usize, self.end as usize);
        if start > end {
            return None;
        }
        let mut out = String::with_capacity(text.len() + self.insert.len());
        out.push_str(text.get(..start)?);
        out.push_str(&self.insert);
        out.push_str(text.get(end..)?);
        Some(out)
    }
}
