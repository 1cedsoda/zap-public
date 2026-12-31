//! Integer helpers: micrometer literals, boxes and rounded outlines.
use crate::poly::step_angle;
use zap_base::num::math;
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2};

#[cfg(test)]
mod tests;

/// `v` micrometers.
pub const fn um(v: i64) -> Nm {
    Nm(v * 1000)
}

pub(crate) const fn pt(x: Nm, y: Nm) -> Point2 {
    Point2::new(x, y)
}

/// An axis-aligned box in footprint coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bounds {
    pub min: Point2,
    pub max: Point2,
}

impl Bounds {
    /// The box `2 * hx` by `2 * hy` around `center`.
    pub fn around(center: Point2, hx: Nm, hy: Nm) -> Bounds {
        Bounds {
            min: pt(Nm(center.x.0 - hx.0), Nm(center.y.0 - hy.0)),
            max: pt(Nm(center.x.0 + hx.0), Nm(center.y.0 + hy.0)),
        }
    }

    /// The box `w` by `h` centered on the origin.
    pub fn centered(w: Nm, h: Nm) -> Bounds {
        Bounds::around(Point2::ORIGIN, Nm(w.0 / 2), Nm(h.0 / 2))
    }

    /// The smallest box around `points`; `None` for no points.
    pub fn of(points: &[Point2]) -> Option<Bounds> {
        let first = *points.first()?;
        Some(points.iter().fold(
            Bounds {
                min: first,
                max: first,
            },
            |b, p| b.union(Bounds { min: *p, max: *p }),
        ))
    }

    pub fn union(self, other: Bounds) -> Bounds {
        Bounds {
            min: pt(self.min.x.min(other.min.x), self.min.y.min(other.min.y)),
            max: pt(self.max.x.max(other.max.x), self.max.y.max(other.max.y)),
        }
    }

    /// Grown by `d` on every side (shrunk for a negative `d`).
    pub fn grow(self, d: Nm) -> Bounds {
        Bounds {
            min: pt(Nm(self.min.x.0 - d.0), Nm(self.min.y.0 - d.0)),
            max: pt(Nm(self.max.x.0 + d.0), Nm(self.max.y.0 + d.0)),
        }
    }

    pub fn width(&self) -> Nm {
        Nm(self.max.x.0 - self.min.x.0)
    }

    pub fn height(&self) -> Nm {
        Nm(self.max.y.0 - self.min.y.0)
    }

    pub fn center(&self) -> Point2 {
        self.min.midpoint(self.max)
    }

    /// Corners counterclockwise from the lower left.
    pub fn corners(&self) -> Vec<Point2> {
        vec![
            self.min,
            pt(self.max.x, self.min.y),
            self.max,
            pt(self.min.x, self.max.y),
        ]
    }

    /// Whether the open interiors of the boxes overlap.
    pub fn overlaps(&self, other: &Bounds) -> bool {
        self.min.x < other.max.x
            && other.min.x < self.max.x
            && self.min.y < other.max.y
            && other.min.y < self.max.y
    }

    /// The anchor of the box by its role: `center`, the compass points `n`, `s`, `e`, `w`, `ne`, `nw`, `se`,
    /// `sw` (north is +y).
    pub fn anchor(&self, name: &str) -> Option<Point2> {
        let c = self.center();
        let (x0, y0, x1, y1) = (self.min.x, self.min.y, self.max.x, self.max.y);
        Some(match name {
            "center" => c,
            "n" => pt(c.x, y1),
            "s" => pt(c.x, y0),
            "e" => pt(x1, c.y),
            "w" => pt(x0, c.y),
            "ne" => pt(x1, y1),
            "nw" => pt(x0, y1),
            "se" => pt(x1, y0),
            "sw" => pt(x0, y0),
            _ => return None,
        })
    }
}

/// `cos` and `sin` of 0°, 22.5°, 45°, 67.5°, 90° in units of 1e-9: a quarter circle in four segments, the
/// same on every platform without a floating point function.
const QUARTER: [(i128, i128); 5] = [
    (1_000_000_000, 0),
    (923_879_533, 382_683_432),
    (707_106_781, 707_106_781),
    (382_683_432, 923_879_533),
    (0, 1_000_000_000),
];

fn scaled(r: i64, f: i128) -> i64 {
    i64::try_from((i128::from(r) * f + 500_000_000) / 1_000_000_000).unwrap_or(0)
}

/// A rectangle `2 * hx` by `2 * hy` around `c` with corner radius `r` (clamped to the shorter half side),
/// counterclockwise from the right end of the lower edge. Arcs are four segments per quarter; consecutive
/// equal points are dropped, so a radius of the full half side gives a stadium or a circle without spikes.
pub fn rounded_rect(c: Point2, hx: Nm, hy: Nm, r: Nm) -> Vec<Point2> {
    rounded(c, hx, hy, r, &QUARTER)
}

/// [`rounded_rect`] with as many segments per quarter, four or more, as the chords need to stay within `tolerance` of the
/// arcs: those of four are 5 µm off from a radius of 0.26 mm on, and 31 µm on a mounting hole of 3.2 mm.
pub fn rounded_rect_within(c: Point2, hx: Nm, hy: Nm, r: Nm, tolerance: Nm) -> Vec<Point2> {
    let quarter = std::f64::consts::FRAC_PI_2;
    let step = step_angle(Nm(r.0.max(1)), tolerance).unwrap_or(quarter);
    let count = round_f64_to_i64(quarter / step + 0.5).unwrap_or(4);
    if count <= 4 {
        return rounded_rect(c, hx, hy, r);
    }
    let part = |i: i64| {
        let angle = quarter * i as f64 / count as f64;
        let of = |x: f64| round_f64_to_i64(x * 1e9).map_or(0, i128::from);
        (of(math::cos(angle)), of(math::sin(angle)))
    };
    let arc: Vec<(i128, i128)> = (0..=count).map(part).collect();
    rounded(c, hx, hy, r, &arc)
}

/// `arc` is the quarter from the right to the top, as billionths of the radius.
fn rounded(c: Point2, hx: Nm, hy: Nm, r: Nm, arc: &[(i128, i128)]) -> Vec<Point2> {
    let r = r.0.clamp(0, hx.0.min(hy.0));
    if r == 0 {
        return Bounds::around(c, hx, hy).corners();
    }
    let (ix, iy) = (hx.0 - r, hy.0 - r);
    // Arc centers and the quarter each one sweeps, counterclockwise: lower right, upper right, upper left,
    // lower left.
    let corners = [(ix, -iy, 3usize), (ix, iy, 0), (-ix, iy, 1), (-ix, -iy, 2)];
    let mut points: Vec<Point2> = Vec::with_capacity(4 * arc.len());
    for (ax, ay, quarter) in corners {
        for &(cos, sin) in arc {
            let (dx, dy) = match quarter {
                0 => (scaled(r, cos), scaled(r, sin)),
                1 => (-scaled(r, sin), scaled(r, cos)),
                2 => (-scaled(r, cos), -scaled(r, sin)),
                _ => (scaled(r, sin), -scaled(r, cos)),
            };
            let p = pt(Nm(c.x.0 + ax + dx), Nm(c.y.0 + ay + dy));
            if points.last() != Some(&p) {
                points.push(p);
            }
        }
    }
    while points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    points
}
