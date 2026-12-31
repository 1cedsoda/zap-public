//! The rulers of a 2D canvas as numbers: which ticks fall on a stretch of the screen, how they are labelled,
//! and where a world coordinate lies along it.

use zap_base::grid::LengthUnit;
use zap_base::num::Nm;
use zap_client::Viewport;
use zap_scene::PlanCamera;

/// The least distance between two labelled ticks, in logical pixels.
const LABEL_SPACING: f64 = 64.0;

/// One mark on a ruler.
#[derive(Clone, Debug, PartialEq)]
pub struct Tick {
    /// From the ruler's start, in logical pixels.
    pub at: f32,
    /// The value, on labelled ticks.
    pub label: Option<String>,
    /// Halfway between two labelled ticks.
    pub half: bool,
}

/// How a world axis runs along a ruler.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    /// The world coordinate at the ruler's start, in nanometers.
    pub start: f64,
    /// Nanometers per logical pixel; negative where the coordinate falls along the ruler.
    pub per_pixel: f64,
    /// The ruler's length in logical pixels.
    pub length: f64,
}

impl Scale {
    /// The scales of the top and the left ruler of a canvas of `viewport` device pixels, `ratio` of them to a
    /// logical one.
    pub fn of(camera: &PlanCamera, viewport: Viewport, ratio: f32) -> (Scale, Scale) {
        let ratio = f64::from(ratio.max(0.01));
        let nm = camera.nm_per_pixel.0.max(1) as f64;
        let (width, height) = (f64::from(viewport.width), f64::from(viewport.height));
        let x = if camera.mirror { -nm } else { nm };
        (
            Scale {
                start: camera.center.x.0 as f64 - x * width / 2.0,
                per_pixel: x * ratio,
                length: width / ratio,
            },
            // y points up in the world and down on the screen.
            Scale {
                start: camera.center.y.0 as f64 + nm * height / 2.0,
                per_pixel: -nm * ratio,
                length: height / ratio,
            },
        )
    }

    /// Where `value` lies along the ruler, in logical pixels.
    pub fn at(&self, value: Nm) -> f32 {
        ((value.0 as f64 - self.start) / self.per_pixel) as f32
    }

    /// The ticks on the ruler, in the order of their value: labelled ones every 1, 2 or 5 times a power of ten
    /// of the unit, and as many between them as have room.
    pub fn ticks(&self, unit: LengthUnit) -> Vec<Tick> {
        let per_pixel = self.per_pixel.abs() / unit.nm() as f64;
        if !(per_pixel > 0.0 && per_pixel.is_finite() && self.length > 0.0) {
            return Vec::new();
        }
        let (mantissa, exponent) = labelled_step(LABEL_SPACING * per_pixel);
        // Five parts for 1 and 5, four for 2: every tick is a round value. Ten where they stay apart.
        let major = mantissa as f64 * pow10(exponent);
        let parts: i64 = match mantissa {
            2 => 4,
            _ if major / per_pixel >= 100.0 => 10,
            _ => 5,
        };
        let minor = major / parts as f64;
        let ends = (
            self.start / unit.nm() as f64,
            (self.start + self.per_pixel * self.length) / unit.nm() as f64,
        );
        let first = (ends.0.min(ends.1) / minor).ceil() as i64;
        let last = (ends.0.max(ends.1) / minor).floor() as i64;
        (first..=last)
            .map(|k| {
                let value = k as f64 * minor * unit.nm() as f64;
                Tick {
                    at: ((value - self.start) / self.per_pixel) as f32,
                    label: (k % parts == 0).then(|| label(k / parts * mantissa, exponent)),
                    half: parts % 2 == 0 && k.rem_euclid(parts) == parts / 2,
                }
            })
            .collect()
    }
}

fn pow10(exponent: i32) -> f64 {
    let power = (0..exponent.unsigned_abs()).fold(1.0, |p, _| p * 10.0);
    if exponent < 0 { 1.0 / power } else { power }
}

/// The least 1, 2 or 5 times a power of ten that is at least `least`, as mantissa and exponent.
fn labelled_step(least: f64) -> (i64, i32) {
    let mut exponent = 0;
    while pow10(exponent) > least && exponent > -12 {
        exponent -= 1;
    }
    while pow10(exponent + 1) <= least && exponent < 12 {
        exponent += 1;
    }
    [1, 2, 5]
        .into_iter()
        .find(|m| *m as f64 * pow10(exponent) >= least)
        .map_or((1, exponent + 1), |m| (m, exponent))
}

/// `value` times ten to the `exponent`, exactly.
fn label(value: i64, exponent: i32) -> String {
    let places = exponent.unsigned_abs() as usize;
    if value == 0 {
        return "0".to_owned();
    }
    if exponent >= 0 {
        return format!("{value}{}", "0".repeat(places));
    }
    let sign = if value < 0 { "-" } else { "" };
    let digits = format!("{:0>width$}", value.unsigned_abs(), width = places + 1);
    let (whole, part) = digits.split_at(digits.len() - places);
    let part = part.trim_end_matches('0');
    if part.is_empty() {
        format!("{sign}{whole}")
    } else {
        format!("{sign}{whole}.{part}")
    }
}

/// Steps offered for a grid or snap in `unit`; a sheet's snap steps are multiples of its raster.
pub fn steps(schematic: bool, unit: LengthUnit) -> &'static [Nm] {
    const SHEET: &[Nm] = &[Nm(1_270_000), Nm(2_540_000), Nm(5_080_000), Nm(12_700_000)];
    const METRIC: &[Nm] = &[
        Nm(10_000),
        Nm(50_000),
        Nm(100_000),
        Nm(250_000),
        Nm(500_000),
        Nm(1_000_000),
        Nm(2_540_000),
    ];
    const IMPERIAL: &[Nm] = &[
        Nm(25_400),
        Nm(127_000),
        Nm(254_000),
        Nm(635_000),
        Nm(1_270_000),
        Nm(2_540_000),
    ];
    match (schematic, unit) {
        (true, _) => SHEET,
        (false, LengthUnit::Mm) => METRIC,
        (false, _) => IMPERIAL,
    }
}

#[cfg(test)]
mod tests;
