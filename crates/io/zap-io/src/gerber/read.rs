//! Reads Gerber (RS-274X with X2 attributes) and Excellon drill files into an [`Image`]: the areas, lines
//! and holes the file draws, in nanometers, with the net, component and pad its attributes name. For looking
//! at any fabrication output, ours or another program's, and for comparing what was written with what was meant.
//!
//! An image is what is left on the film: clear polarity is already cut out of the objects below it. Lines drawn
//! with a round aperture stay lines, holes stay disks; everything else is an area of `zap_geom::poly`. Curves
//! are chords within [`TOLERANCE`].

mod excellon;
mod macros;
mod rs274x;

#[cfg(test)]
mod tests;

pub use excellon::read_drill;
pub use rs274x::read_gerber;

use zap_base::num::round::{div_round_half_away_i64, round_f64_to_i64};
use zap_base::num::{Decimal, Nm, Point2, Vec2};
use zap_geom::poly::Shape;

/// The largest distance between a curve and the chords drawn for it.
pub const TOLERANCE: Nm = Nm(1_000);

/// More objects than this and the file is refused: step and repeat makes any number out of a few bytes.
pub const MAX_OBJECTS: usize = 2_000_000;

/// Why a file is no image.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum ReadError {
    #[code("gerber.not_gerber")]
    #[description("The file states no coordinate format (`%FS`), so it is not RS-274X.")]
    NotGerber,
    #[code("gerber.not_drill")]
    #[description("The file does not start with the Excellon header `M48`.")]
    NotDrill,
    #[code("gerber.syntax")]
    #[description("A command cannot be read.")]
    Syntax { line: usize, command: String },
    #[code("gerber.incremental")]
    #[description("The file uses incremental coordinates, which are not supported.")]
    Incremental { line: usize },
    #[code("gerber.out_of_range")]
    #[description("A coordinate or size is outside what a board can have.")]
    OutOfRange { line: usize },
    #[code("gerber.too_large")]
    #[description("The file draws more objects than are read.")]
    TooLarge { limit: usize },
}

/// What a file draws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    /// The value of `.FileFunction` (`Copper,L1,Top`), when stated.
    pub function: Option<String>,
    /// In drawing order.
    pub objects: Vec<ImageObject>,
    /// Commands that were passed over, by line.
    pub skipped: Vec<(usize, String)>,
}

/// One object with what its attributes say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageObject {
    pub geometry: Geometry,
    pub attrs: ReadAttrs,
}

/// The attributes of an object, as text of the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadAttrs {
    /// `.N`; `None` without one, empty for `N/C`.
    pub net: Option<String>,
    /// `.C`, or the component of `.P`.
    pub component: Option<String>,
    /// The pad number of `.P`.
    pub pad: Option<String>,
    /// `.AperFunction` (`SMDPad,CuDef`).
    pub function: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Geometry {
    Area(Shape),
    /// A line with round ends through at least two points.
    Line {
        points: Vec<Point2>,
        width: Nm,
    },
    Disk {
        center: Point2,
        diameter: Nm,
    },
}

impl Geometry {
    /// The area it covers.
    pub fn shape(&self) -> Option<Shape> {
        match self {
            Geometry::Area(shape) => Some(shape.clone()),
            Geometry::Line { points, width } => zap_geom::poly::stroke_track(points, *width, TOLERANCE).ok(),
            Geometry::Disk { center, diameter } => Shape::circle(*center, Nm(diameter.0 / 2), TOLERANCE).ok(),
        }
    }

    /// `(min, max)` of what it covers.
    pub fn bounds(&self) -> Option<(Point2, Point2)> {
        let around = |points: &[Point2], half: i64| {
            let xs = points.iter().map(|p| p.x.0);
            let ys = points.iter().map(|p| p.y.0);
            Some((
                Point2::new(Nm(xs.clone().min()? - half), Nm(ys.clone().min()? - half)),
                Point2::new(Nm(xs.max()? + half), Nm(ys.max()? + half)),
            ))
        };
        match self {
            Geometry::Area(shape) => shape.bbox().map(|r| (r.min, r.max)),
            Geometry::Line { points, width } => around(points, width.0 / 2 + 1),
            Geometry::Disk { center, diameter } => around(&[*center], diameter.0 / 2 + 1),
        }
    }
}

impl Image {
    /// `(min, max)` of everything drawn.
    pub fn bounds(&self) -> Option<(Point2, Point2)> {
        self.objects
            .iter()
            .filter_map(|o| o.geometry.bounds())
            .reduce(|a, b| {
                (
                    Point2::new(a.0.x.min(b.0.x), a.0.y.min(b.0.y)),
                    Point2::new(a.1.x.max(b.1.x), a.1.y.max(b.1.y)),
                )
            })
    }
}

/// The unit coordinates and sizes are written in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Unit {
    #[default]
    Mm,
    Inch,
}

impl Unit {
    fn nm(self) -> i64 {
        match self {
            Unit::Mm => 1_000_000,
            Unit::Inch => 25_400_000,
        }
    }

    /// An integer with `decimals` implied decimals.
    fn fixed(self, value: i64, decimals: u32) -> Option<Nm> {
        let n = i128::from(value) * i128::from(self.nm());
        div_round_half_away_i64(n, 10_i128.checked_pow(decimals)?).map(Nm)
    }

    /// A decimal as written (`0.65`, `-.5`).
    fn decimal(self, text: &str) -> Option<Nm> {
        let d = decimal(text)?;
        let n = d.mantissa().checked_mul(i128::from(self.nm()))?;
        div_round_half_away_i64(n, 10_i128.checked_pow(d.scale())?).map(Nm)
    }

    fn float(self, value: f64) -> Option<Nm> {
        round_f64_to_i64(value * self.nm() as f64).map(Nm)
    }
}

/// CAD programs leave digits out on either side of the point, which a Zap literal may not.
fn decimal(text: &str) -> Option<Decimal> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
    if int.is_empty() && frac.is_empty() || !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mantissa: i128 = format!("0{int}{frac}").parse().ok()?;
    Decimal::try_new(
        if negative { -mantissa } else { mantissa },
        u32::try_from(frac.len()).ok()?,
    )
}

fn vec(p: Point2) -> Vec2 {
    Vec2::new(p.x, p.y)
}

/// The convex hull, counterclockwise; what a convex aperture sweeps between two places.
fn hull(mut points: Vec<Point2>) -> Vec<Point2> {
    points.sort_unstable();
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let half = |points: &mut dyn Iterator<Item = &Point2>| {
        let mut out: Vec<Point2> = Vec::new();
        for p in points {
            while let [.., a, b] = out.as_slice()
                && Point2::orientation(*a, *b, *p) != core::cmp::Ordering::Greater
            {
                out.pop();
            }
            out.push(*p);
        }
        out.pop();
        out
    };
    let mut lower = half(&mut points.iter());
    lower.extend(half(&mut points.iter().rev()));
    lower
}
