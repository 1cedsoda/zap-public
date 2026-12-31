//! Sizes derived from the grid.

use zap_model::schematic::Options;

/// Sizes derived from the grid, so a different grid scales the whole drawing.
#[derive(Clone, Copy, Debug)]
pub struct Metrics {
    pub g: i64,
}

impl Metrics {
    /// The sizes of a sheet drawn with `options`.
    pub fn of(options: &Options) -> Metrics {
        Metrics {
            g: options.grid.0.max(2),
        }
    }
    /// The raster of stated positions and wire corners: half a square (1.27 mm, KiCad's usual snap step), so
    /// a symbol can sit between two rows of the automatic layout.
    pub fn raster(self) -> i64 {
        if self.g % 2 == 0 { self.g / 2 } else { self.g }
    }
    /// Stroke width of bodies, leads and traces.
    pub fn line(self) -> i64 {
        (self.g / 6).max(1)
    }
    /// Stroke width of box symbol outlines: one and a half traces. Drawn symbols use the trace width.
    pub fn outline(self) -> i64 {
        self.line() * 3 / 2
    }
    /// Stroke width of label outlines: half a trace.
    pub fn label_line(self) -> i64 {
        (self.line() / 2).max(1)
    }
    /// All text but pin numbers: a little smaller than the grid.
    pub fn text(self) -> i64 {
        (self.g * 8 / 10).max(1)
    }
    pub fn small_text(self) -> i64 {
        (self.g * 6 / 10).max(1)
    }
    pub fn pin_len(self) -> i64 {
        2 * self.g
    }
    /// The radius traces and outlines turn on.
    pub fn corner(self) -> i64 {
        self.g / 2
    }
    /// `k` tenths of a grid step.
    pub fn tenths(self, k: i64) -> i64 {
        self.g * k / 10
    }
}

/// The advance widths of the canvas face (IBM Plex Sans) for the characters 32 to 126 in thousandths of an em, of the
/// regular and the semibold weight the wider: documents set the latter.
const WIDTHS: [u16; 95] = [
    236, 309, 471, 713, 600, 960, 713, 260, 337, 337, 556, 600, 298, 402, 298, 437, 600, 600, 600, 600, 600,
    600, 600, 600, 600, 600, 318, 318, 600, 600, 600, 493, 899, 672, 663, 642, 689, 600, 577, 712, 719, 423,
    545, 678, 521, 816, 719, 712, 641, 712, 664, 611, 580, 690, 638, 949, 655, 632, 599, 329, 437, 329, 600,
    565, 600, 559, 600, 513, 600, 558, 350, 545, 588, 276, 276, 562, 294, 888, 588, 563, 600, 600, 393, 499,
    374, 588, 524, 819, 544, 524, 502, 363, 376, 363, 600,
];
/// Its cap height, which is what the height of a text means.
const CAP_HEIGHT: i64 = 698;

/// How wide `text` is drawn at cap height `height`: everything on a sheet reserves the room of its texts by it.
pub fn text_width(text: &str, height: i64) -> i64 {
    let em: i64 = text
        .chars()
        .map(|c| match c {
            ' '..='~' => i64::from(WIDTHS[c as usize - 32]),
            '±' | '×' | '−' | 'µ' => 600,
            'Ω' => 721,
            '°' => 470,
            // Of another face, as Chinese is: a full square.
            _ => 1000,
        })
        .sum();
    (em * height + CAP_HEIGHT - 1) / CAP_HEIGHT
}
