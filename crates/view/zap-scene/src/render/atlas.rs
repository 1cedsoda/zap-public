//! The coverage of glyphs at one size with halved copies, which small text is drawn from: the shader averages
//! texels over a pixel, which four samples of an outline cannot match. Rasterized here, so a glyph looks the
//! same on every backend.
//!
//! Positions are texels and never change once given: tessellated text is cached with them.

use std::collections::BTreeMap;

use ttf_parser::{Face, GlyphId, OutlineBuilder};

/// Cap height of the largest copy, in texels. Text is drawn from the atlas below 28 pixels
/// (`OUTLINE_FROM` in `flat.wgsl`), so it is never magnified.
const CAP: f64 = 48.0;
/// Copies, each half the size of the one before: a cap height of 3 texels at the last.
pub(crate) const LEVELS: u32 = 5;
/// Empty texels around a glyph and the grid cells start on: one texel of the last copy, so neighbours never
/// bleed into each other.
const MARGIN: u32 = 1 << (LEVELS - 1);
const WIDTH: u32 = 1024;
/// What every adapter takes (WebGL2). Holds about 200 glyphs; text with a glyph that does not fit is drawn
/// as outlines at every size.
const MAX_HEIGHT: u32 = 2048;

/// Where a glyph is: its quad in font units and the texels at the quad's corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cell {
    /// Left, bottom, right, top in font units, margin included.
    pub font: [f32; 4],
    /// Left, bottom, right, top in texels; rows run down, so bottom is the larger.
    pub texel: [f32; 4],
}

/// One copy of the atlas: rows top to bottom, one byte per texel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Level {
    pub width: u32,
    pub height: u32,
    pub coverage: Vec<u8>,
}

#[derive(Debug, Default)]
pub(crate) struct Atlas {
    /// `None`: a glyph without outline (a space) or one that did not fit.
    cells: BTreeMap<u16, Option<Cell>>,
    full: bool,
    /// Rows of the used height, [`WIDTH`] texels each.
    coverage: Vec<u8>,
    /// Top and height of the row being filled, and where its next cell goes.
    shelf: (u32, u32),
    next_x: u32,
    changed: bool,
}

/// What the atlas has for a glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Lookup {
    Cell(Cell),
    /// Nothing to draw.
    Blank,
    /// There was no room.
    Full,
}

impl Atlas {
    /// The cell of `glyph`, rasterized the first time.
    pub fn glyph(&mut self, face: &Face, cap: f64, glyph: GlyphId) -> Lookup {
        if let Some(known) = self.cells.get(&glyph.0) {
            return known.map_or(Lookup::Blank, Lookup::Cell);
        }
        if self.full {
            return Lookup::Full;
        }
        let scale = CAP / cap;
        let mut lines = Lines {
            scale: scale as f32,
            ..Lines::default()
        };
        let Some(bounds) = face.outline_glyph(glyph, &mut lines) else {
            self.cells.insert(glyph.0, None);
            return Lookup::Blank;
        };
        let margin = f64::from(MARGIN);
        // The glyph's box in texels, rows down from the top edge.
        let left = (f64::from(bounds.x_min) * scale).floor() - margin;
        let top = (f64::from(bounds.y_max) * scale).ceil() + margin;
        let right = (f64::from(bounds.x_max) * scale).ceil() + margin;
        let bottom = (f64::from(bounds.y_min) * scale).floor() - margin;
        let on_cell = |texels: f64| (texels.max(1.0) as u32).next_multiple_of(MARGIN);
        let (width, height) = (on_cell(right - left), on_cell(top - bottom));
        let Some((x, y)) = self.room(width, height) else {
            self.full = true;
            return Lookup::Full;
        };
        let raster = rasterize(&lines.lines, (left as f32, top as f32), width, height);
        for (row, texels) in raster.chunks_exact(width as usize).enumerate() {
            let at = (y as usize + row) * WIDTH as usize + x as usize;
            if let Some(target) = self.coverage.get_mut(at..at + texels.len()) {
                target.copy_from_slice(texels);
            }
        }
        let (w, h) = (f64::from(width), f64::from(height));
        let (x, y) = (f64::from(x), f64::from(y));
        let cell = Cell {
            font: [left / scale, (top - h) / scale, (left + w) / scale, top / scale].map(|v| v as f32),
            texel: [x, y + h, x + w, y].map(|v| v as f32),
        };
        self.cells.insert(glyph.0, Some(cell));
        self.changed = true;
        Lookup::Cell(cell)
    }

    /// The corner of a free cell of `width` x `height`.
    fn room(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        if width > WIDTH {
            return None;
        }
        if self.next_x + width > WIDTH {
            self.shelf = (self.shelf.0 + self.shelf.1, 0);
            self.next_x = 0;
        }
        let bottom = self.shelf.0 + self.shelf.1.max(height);
        if bottom > MAX_HEIGHT {
            return None;
        }
        self.shelf.1 = self.shelf.1.max(height);
        self.coverage.resize((bottom * WIDTH) as usize, 0);
        let at = (self.next_x, self.shelf.0);
        self.next_x += width;
        Some(at)
    }

    /// Whether glyphs were added since the last call.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// The atlas and its halved copies, the largest first; blank before the first glyph.
    pub fn levels(&self) -> Vec<Level> {
        let rows = u32::try_from(self.coverage.len()).unwrap_or(0) / WIDTH;
        // A power of two, so every copy is exactly half the one before.
        let height = rows.max(MARGIN).next_power_of_two();
        let mut coverage = self.coverage.clone();
        coverage.resize((height * WIDTH) as usize, 0);
        let mut levels = vec![Level {
            width: WIDTH,
            height,
            coverage,
        }];
        while (levels.len() as u32) < LEVELS {
            let Some(next) = levels.last().map(halved) else {
                break;
            };
            levels.push(next);
        }
        levels
    }
}

fn halved(level: &Level) -> Level {
    let (width, height) = (level.width / 2, level.height / 2);
    let texel = |x: u32, y: u32| {
        level
            .coverage
            .get((y * level.width + x) as usize)
            .map_or(0, |c| u32::from(*c))
    };
    let coverage = (0..height)
        .flat_map(|y| (0..width).map(move |x| (2 * x, 2 * y)))
        .map(|(x, y)| {
            let sum = texel(x, y) + texel(x + 1, y) + texel(x, y + 1) + texel(x + 1, y + 1);
            ((sum + 2) / 4) as u8
        })
        .collect();
    Level {
        width,
        height,
        coverage,
    }
}

/// A glyph's outline as straight lines in texels, y up.
#[derive(Default)]
struct Lines {
    scale: f32,
    lines: Vec<[(f32, f32); 2]>,
    first: (f32, f32),
    last: (f32, f32),
}

/// Straight pieces per curve: at 48 texels cap height each is off by far less than a texel.
const PIECES: u16 = 12;

impl Lines {
    fn to(&mut self, p: (f32, f32)) {
        self.lines.push([self.last, p]);
        self.last = p;
    }

    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (x * self.scale, y * self.scale)
    }
}

impl OutlineBuilder for Lines {
    fn move_to(&mut self, x: f32, y: f32) {
        self.first = self.at(x, y);
        self.last = self.first;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.to(self.at(x, y));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b, c) = (self.last, self.at(x1, y1), self.at(x, y));
        for i in 1..=PIECES {
            let t = f32::from(i) / f32::from(PIECES);
            let s = 1.0 - t;
            let on = |a: f32, b: f32, c: f32| s * s * a + 2.0 * s * t * b + t * t * c;
            self.to((on(a.0, b.0, c.0), on(a.1, b.1, c.1)));
        }
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, c, d) = (self.last, self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        for i in 1..=PIECES {
            let t = f32::from(i) / f32::from(PIECES);
            let s = 1.0 - t;
            let on = |a: f32, b: f32, c: f32, d: f32| {
                s * s * s * a + 3.0 * s * s * t * b + 3.0 * s * t * t * c + t * t * t * d
            };
            self.to((on(a.0, b.0, c.0, d.0), on(a.1, b.1, c.1, d.1)));
        }
    }

    fn close(&mut self) {
        self.to(self.first);
    }
}

/// The exact share of each texel inside the outline (non-zero for contours that do not cross), rows top to
/// bottom from `(left, top)`.
///
/// Every line adds, to the texels of each row it passes, the signed area to its right within that texel and
/// its whole height to all texels further right; the latter is one entry that a running sum spreads.
fn rasterize(lines: &[[(f32, f32); 2]], (left, top): (f32, f32), width: u32, height: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    // One more column: the entry right of the last texel.
    let stride = w + 1;
    let mut delta = vec![0.0f32; stride * h];
    let mut add = |row: usize, column: usize, value: f32| {
        if let Some(d) = delta.get_mut(row * stride + column.min(w)) {
            *d += value;
        }
    };
    for [a, b] in lines {
        let (a, b) = ((a.0 - left, top - a.1), (b.0 - left, top - b.1));
        let (sign, from, to) = if a.1 < b.1 { (1.0, a, b) } else { (-1.0, b, a) };
        let rise = to.1 - from.1;
        if rise <= 0.0 {
            continue;
        }
        let slope = (to.0 - from.0) / rise;
        let mut row = from.1.max(0.0) as usize;
        while row < h && (row as f32) < to.1 {
            let (y0, y1) = (from.1.max(row as f32), to.1.min(row as f32 + 1.0));
            let (x0, x1) = (from.0 + (y0 - from.1) * slope, from.0 + (y1 - from.1) * slope);
            let (lo, hi) = (x0.min(x1).max(0.0), x0.max(x1).max(0.0));
            let cover = sign * (y1 - y0);
            let (first, last) = (lo as usize, hi as usize);
            if first == last {
                let inside = first as f32 + 1.0 - (lo + hi) / 2.0;
                add(row, first, cover * inside);
                add(row, first + 1, cover * (1.0 - inside));
            } else {
                // Crossing several texels of the row: the part in each, by its share of the width.
                let mut before = 0.0;
                for column in first..=last {
                    let (l, r) = (lo.max(column as f32), hi.min(column as f32 + 1.0));
                    let part = cover * (r - l).max(0.0) / (hi - lo);
                    let inside = column as f32 + 1.0 - (l + r) / 2.0;
                    add(row, column, before + part * inside);
                    before = part * (1.0 - inside);
                }
                add(row, last + 1, before);
            }
            row += 1;
        }
    }
    let mut out = Vec::with_capacity(w * h);
    for row in delta.chunks_exact(stride) {
        let mut sum = 0.0f32;
        for d in row.iter().take(w) {
            sum += d;
            out.push((sum.abs().min(1.0) * 255.0).round() as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests;
