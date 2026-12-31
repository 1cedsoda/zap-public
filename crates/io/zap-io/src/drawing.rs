//! Readers of drawings: DXF ([`dxf`]) and SVG ([`svg`]) as paths with layers and paint, behind the port
//! [`DrawingReader`] of zap-geom. Pure. A file that cannot be read, or that unfolds into more than
//! [`MAX_STEPS`](zap_geom::drawing::MAX_STEPS) steps, is an error; what a format holds and we do not draw is a note.

//!
//! A board from mechanical design ([`crate::idx`]) is a drawing too, its outline and its areas as layers. Pictures of
//! pixels are traced by [`crate::raster`].

#[cfg(feature = "dxf")]
pub mod dxf;
#[cfg(feature = "svg")]
pub mod svg;

use std::collections::BTreeMap;

use zap_geom::drawing::{Drawing, DrawingError, DrawingReader, MAX_BYTES, MAX_STEPS, Mark, Note, Trace};

#[cfg(test)]
mod tests;

/// Reads every format this build has.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reader;

impl DrawingReader for Reader {
    fn read(&self, bytes: &[u8]) -> Result<Drawing, DrawingError> {
        read(bytes)
    }

    fn trace(&self, bytes: &[u8], how: &Trace) -> Result<Drawing, DrawingError> {
        #[cfg(feature = "raster")]
        return crate::raster::trace(bytes, how);
        #[cfg(not(feature = "raster"))]
        {
            let _ = (bytes, how);
            Err(unreadable("this program reads no pictures"))
        }
    }
}

/// Reads a drawing; the format follows from the content.
pub fn read(bytes: &[u8]) -> Result<Drawing, DrawingError> {
    if bytes.len() > MAX_BYTES {
        let what = format!("the file is larger than {} MB", MAX_BYTES >> 20);
        return Err(DrawingError::too_large(what));
    }
    let known: [(&[u8], &str); 7] = [
        (b"AC10", "a DWG file; save it as DXF"),
        (b"\x1f\x8b", "compressed; unpack it first"),
        (b"PK", "a zip archive; unpack it first"),
        (b"%PDF", "a PDF file; save it as SVG"),
        (b"\x89PNG", "a picture of pixels; `import_raster` traces it"),
        (b"\xff\xd8", "a picture of pixels; `import_raster` traces it"),
        (b"ISO-10303-21", "a STEP file; `step` reads it"),
    ];
    if let Some((_, what)) = known.iter().find(|(start, _)| bytes.starts_with(start)) {
        return Err(unreadable(format!("this is {what}")));
    }
    #[cfg(feature = "dxf")]
    if dxf::is_dxf(bytes) {
        return dxf::read(bytes);
    }
    // Before SVG, which takes any XML for its own.
    #[cfg(feature = "idx")]
    if crate::idx::is_idx(bytes) {
        let message = crate::idx::read(bytes).map_err(|e| unreadable(e.message()))?;
        return Ok(crate::idx::drawing(&message));
    }
    #[cfg(feature = "svg")]
    if svg::is_svg(bytes) {
        return svg::read(bytes);
    }
    Err(unreadable("this is neither a DXF nor an SVG nor an IDX file"))
}

fn unreadable(what: impl Into<String>) -> DrawingError {
    DrawingError::unreadable(what.into())
}

/// Text of a file: UTF-8, else Windows-1252, which programs before 2007 wrote in most of the world.
fn text(bytes: &[u8]) -> String {
    /// 0x80 to 0x9f; the rest of the code page is Latin-1.
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
        '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match core::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes
            .iter()
            .map(|b| match b {
                0x80..=0x9f => HIGH[usize::from(b - 0x80)],
                b => char::from(*b),
            })
            .collect(),
    }
}

/// Counts what a file unfolds into.
struct Budget(usize);

impl Budget {
    fn new() -> Budget {
        Budget(MAX_STEPS)
    }

    fn take(&mut self, n: usize) -> Result<(), DrawingError> {
        self.0 = self
            .0
            .checked_sub(n)
            .ok_or_else(|| DrawingError::too_large(format!("the drawing has more than {MAX_STEPS} lines")))?;
        Ok(())
    }

    fn mark(&mut self, mark: &Mark) -> Result<(), DrawingError> {
        self.take(1 + mark.paths.iter().map(|p| 1 + p.steps.len()).sum::<usize>())
    }
}

/// What was left out, counted by what it is.
#[derive(Debug, Default)]
struct Notes(BTreeMap<(String, bool), usize>);

impl Notes {
    /// Something that is no line: a text, an image.
    fn left_out(&mut self, what: impl Into<String>) {
        self.count(what.into(), false);
    }

    /// Something that other programs draw differently.
    fn add(&mut self, what: impl Into<String>) {
        self.count(what.into(), true);
    }

    fn count(&mut self, what: String, differs: bool) {
        /// A broken file could name endless kinds.
        const MOST: usize = 40;
        let key = (what, differs);
        if self.0.len() < MOST || self.0.contains_key(&key) {
            *self.0.entry(key).or_default() += 1;
        }
    }

    fn list(self) -> Vec<Note> {
        let one = |((what, differs), n): ((String, bool), usize)| Note {
            text: if n == 1 { what } else { format!("{what} ({n}×)") },
            differs,
        };
        self.0.into_iter().map(one).collect()
    }
}
