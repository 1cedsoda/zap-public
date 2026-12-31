//! Light and dark sheets. The palette of `zap_scene::schematic` is written for a light sheet; a theme shows
//! every color of it on its own background: each keeps its hue and its contrast to the background, with
//! lightness turned towards the other end for a dark background (and pale fills muted there). So a sheet on any
//! background (also one not quite white or black) keeps its look, and a backdrop, which is the
//! background color, always matches what lies behind the sheet.

use zap_base::color::Rgba;

/// Whether a sheet is light (dark lines on a light background) or dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Light,
    Dark,
}

/// How a sheet is colored: its mode and, optionally, its exact background.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Theme {
    pub mode: Mode,
    /// The background; `None`: the mode's own.
    pub background: Option<Rgba>,
}

/// The background of a light sheet, which the palette is written for.
pub const LIGHT_BACKGROUND: Rgba = Rgba::opaque(251, 251, 249);
/// The background of a dark sheet.
const DARK_BACKGROUND: Rgba = Rgba::opaque(24, 26, 30);

impl Theme {
    pub fn dark() -> Theme {
        Theme {
            mode: Mode::Dark,
            background: None,
        }
    }

    /// The sheet's background.
    pub fn background(self) -> Rgba {
        self.background.unwrap_or(match self.mode {
            Mode::Light => LIGHT_BACKGROUND,
            Mode::Dark => DARK_BACKGROUND,
        })
    }

    /// A color of the light palette as this theme shows it. Its alpha is kept.
    pub fn color(self, c: Rgba) -> Rgba {
        let bg = self.background();
        if (c.r, c.g, c.b) == (LIGHT_BACKGROUND.r, LIGHT_BACKGROUND.g, LIGHT_BACKGROUND.b) {
            return bg.with_alpha(c.a);
        }
        if self.background.is_none() && self.mode == Mode::Light {
            return c;
        }
        let (h, s, l) = hsl(c);
        let from = hsl(LIGHT_BACKGROUND).2;
        let to = hsl(bg).2;
        // The contrast to the background, kept: darker than a light background becomes lighter than a
        // dark one. On dark, colored lines need more of it to stand out as well, and pale fills almost no
        // saturation, or they glow.
        let contrast = from - l;
        let (l, s) = if to < 0.5 {
            let near = (contrast.abs() / 0.3).min(1.0);
            let mute = 0.02 + 0.98 * near * near;
            // Saturated colors stop short of pale, so their hue stays.
            ((to + contrast * 1.4).min(0.93 - 0.3 * s), s * mute)
        } else {
            (to - contrast, s)
        };
        let (r, g, b) = rgb(h, s, l.clamp(0.0, 1.0));
        Rgba::new(r, g, b, c.a)
    }
}

/// Hue (0..6, in sixths of a turn), saturation and lightness (0..1).
fn hsl(c: Rgba) -> (f64, f64, f64) {
    let (r, g, b) = (
        f64::from(c.r) / 255.0,
        f64::from(c.g) / 255.0,
        f64::from(c.b) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d <= 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if r >= g && r >= b {
        ((g - b) / d).rem_euclid(6.0)
    } else if g >= b {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h, s.clamp(0.0, 1.0), l)
}

fn rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match h {
        h if h < 1.0 => (c, x, 0.0),
        h if h < 2.0 => (x, c, 0.0),
        h if h < 3.0 => (0.0, c, x),
        h if h < 4.0 => (0.0, x, c),
        h if h < 5.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let byte = |v: f64| {
        let v = ((v + m) * 255.0).round().clamp(0.0, 255.0);
        // In 0..=255 after the clamp.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let v = v as u8;
        v
    };
    (byte(r), byte(g), byte(b))
}

#[cfg(test)]
mod tests;
