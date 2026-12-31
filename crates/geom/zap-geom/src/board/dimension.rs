//! Dimensions as lines and texts ([`draw`]): the one drawing of them that the board view, the fabrication drawing and the
//! exports share. A length is in millimeters without a unit, as on technical drawings.

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Angle, Nm, Point2, math};
use zap_model::{
    BoardLayout, Design, DimensionKind, DimensionSpec, PlaceAnchor, PlaceAxis, Round, RoundMeasure,
};

use super::relation::Judge;
use super::{Board, Footprints, resolve};

#[cfg(test)]
mod tests;

/// A drawn dimension, in board coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawn {
    /// Its index among the stated ones; `None` for those of [`overall`].
    pub index: Option<usize>,
    pub lines: Vec<Vec<Point2>>,
    /// Filled triangles, the tip first.
    pub arrows: Vec<[Point2; 3]>,
    pub text: String,
    /// The middle of the text.
    pub at: Point2,
    /// Upright or turned to the left, so that it is read from below or from the right.
    pub rotation: Angle,
    /// The height of the text.
    pub height: Nm,
}

impl Drawn {
    /// Every point it reaches, for the box around a drawing; the text counts as a square of its length.
    pub fn points(&self) -> impl Iterator<Item = Point2> + '_ {
        let reach = super::text_size(&self.text, self.height).0.0 / 2 + self.height.0 / 2;
        let corner = |x: i64, y: i64| Point2::new(Nm(self.at.x.0 + x), Nm(self.at.y.0 + y));
        self.lines
            .iter()
            .flatten()
            .copied()
            .chain([corner(-reach, -reach), corner(reach, reach)])
    }
}

/// The text height for a board: about a sixtieth of its longer side, so it is read on a page that shows the whole board.
pub fn text_height(board: &Board) -> Nm {
    let span = |of: fn(&Point2) -> i64| {
        let values = board.outline.outer.iter().map(of);
        values.clone().max().unwrap_or(0) - values.min().unwrap_or(0)
    };
    Nm((span(|p| p.x.0).max(span(|p| p.y.0)) / 60).clamp(600_000, 4_000_000))
}

/// The stated dimensions on `board`. One that has nothing to measure is left out: a part that is not on the board, two
/// points in one place.
pub fn draw(
    specs: &[DimensionSpec],
    design: &Design,
    layout: &BoardLayout,
    board: &Board,
    footprints: &Footprints,
) -> Vec<Drawn> {
    if specs.is_empty() {
        return Vec::new();
    }
    let judge = Judge::new(design, footprints, &board.placements).on_board(board, layout);
    let on = Sheet {
        height: text_height(board).0 as f64,
    };
    let point = |anchor: &PlaceAnchor| judge.point(anchor).map(xy);
    let made = specs.iter().enumerate().map(|(index, spec)| {
        let pen = match &spec.kind {
            DimensionKind::Distance { a, b, along, offset } => {
                on.distance(point(a)?, point(b)?, *along, offset.0 as f64)
            }
            DimensionKind::Angle { at, a, b, radius } => {
                on.angle(point(at)?, point(a)?, point(b)?, radius.0 as f64)
            }
            DimensionKind::Round { of, measure, toward } => {
                let (center, radius) = match of {
                    Round::Circle { center, radius } => (point(center)?, *radius),
                    Round::Hole(anchor) => {
                        let (center, radius) = hole(design, board, footprints, anchor)?;
                        (xy(center), radius)
                    }
                };
                on.round(center, radius.0 as f64, *measure, toward.0 as f64 / 1e6)
            }
            DimensionKind::Ordinate {
                point: of,
                from,
                along,
                offset,
            } => on.ordinate(point(of)?, point(from)?, *along, offset.0 as f64),
        }?;
        pen.done(Some(index))
    });
    made.flatten().collect()
}

/// Width and height of the outline, below and left of everything in `stated`. One that `stated` has already is left out:
/// a technical drawing says nothing twice.
pub fn overall(board: &Board, stated: &[Drawn]) -> Vec<Drawn> {
    let on = Sheet {
        height: text_height(board).0 as f64,
    };
    let mut outline = board.outline.outer.iter().copied().map(xy);
    let Some(first) = outline.next() else {
        return Vec::new();
    };
    let around = |(lo, hi): (Xy, Xy), p: Xy| ((lo.0.min(p.0), lo.1.min(p.1)), (hi.0.max(p.0), hi.1.max(p.1)));
    let (lo, hi) = outline.fold((first, first), around);
    let reached = stated.iter().flat_map(Drawn::points).map(xy);
    let (left, below) = reached.fold((lo, hi), around).0;
    let beyond = 3.0 * on.height;
    let sides = [
        ((hi.0, lo.1), PlaceAxis::X, below - lo.1),
        ((lo.0, hi.1), PlaceAxis::Y, left - lo.0),
    ];
    let made = sides.into_iter().filter_map(|(to, along, way)| {
        let of = on.distance(lo, to, Some(along), way - beyond)?.done(None)?;
        let is_same = |d: &Drawn| (&d.text, d.rotation) == (&of.text, of.rotation);
        (!stated.iter().any(is_same)).then_some(of)
    });
    made.collect()
}
/// The hole of a pin, or the first one of a part: its middle and radius.
fn hole(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    anchor: &PlaceAnchor,
) -> Option<(Point2, Nm)> {
    let part = anchor.instance();
    let frame = board.placements.world(part)?.frame;
    let made = resolve(design, part, footprints);
    let mut pads = made.footprint.pads.iter().zip(&made.pins);
    pads.find_map(|(pad, pin)| {
        let is_it = match anchor {
            PlaceAnchor::Pin { pin: of, .. } => pin.as_ref() == Some(of),
            _ => true,
        };
        let (from, to, diameter) = pad.bore().filter(|_| is_it)?;
        (from == to).then_some(())?;
        Some((frame.apply_point(from)?, Nm(diameter.0 / 2)))
    })
}

type Xy = (f64, f64);

fn xy(p: Point2) -> Xy {
    (p.x.0 as f64, p.y.0 as f64)
}

fn along_by((x, y): Xy, (dx, dy): Xy, by: f64) -> Xy {
    (x + dx * by, y + dy * by)
}

fn dot(a: Xy, b: Xy) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

/// Millimeters with at most three decimals.
fn millimeters(nm: f64) -> Option<String> {
    let um = round_f64_to_i64(nm / 1e3)?;
    let sign = if um < 0 { "-" } else { "" };
    let (whole, rest) = (um.unsigned_abs() / 1000, um.unsigned_abs() % 1000);
    let text = format!("{sign}{whole}.{rest:03}");
    Some(text.trim_end_matches('0').trim_end_matches('.').to_owned())
}

/// The angle of a text along `direction` that nobody reads upside down.
fn readable(direction: Xy) -> f64 {
    let mut degrees = math::atan2(direction.1, direction.0).to_degrees();
    while degrees > 90.0 + 1e-6 {
        degrees -= 180.0;
    }
    while degrees <= -90.0 + 1e-6 {
        degrees += 180.0;
    }
    degrees
}

/// What a dimension is drawn on: everything has a size by the text.
struct Sheet {
    height: f64,
}

/// One dimension as it is drawn.
struct Pen {
    height: f64,
    lines: Vec<Vec<Xy>>,
    arrows: Vec<[Xy; 3]>,
    text: String,
    at: Xy,
    degrees: f64,
}

impl Pen {
    /// An arrow whose tip is at `tip`, pointing along `direction`.
    fn arrow(&mut self, tip: Xy, direction: Xy) {
        let foot = along_by(tip, direction, -self.height);
        let side = (-direction.1, direction.0);
        let half = self.height / 5.0;
        self.arrows
            .push([tip, along_by(foot, side, half), along_by(foot, side, -half)]);
    }

    fn done(self, index: Option<usize>) -> Option<Drawn> {
        let point = |(x, y): Xy| Some(Point2::new(Nm(round_f64_to_i64(x)?), Nm(round_f64_to_i64(y)?)));
        let lines = self.lines.iter().map(|l| l.iter().copied().map(point).collect());
        let arrows = self
            .arrows
            .iter()
            .map(|[a, b, c]| Some([point(*a)?, point(*b)?, point(*c)?]));
        Some(Drawn {
            index,
            lines: lines.collect::<Option<_>>()?,
            arrows: arrows.collect::<Option<_>>()?,
            text: self.text,
            at: point(self.at)?,
            rotation: Angle(round_f64_to_i64(self.degrees * 1e6)?),
            height: Nm(round_f64_to_i64(self.height)?),
        })
    }
}

impl Sheet {
    fn pen(&self, text: String) -> Pen {
        Pen {
            height: self.height,
            lines: Vec::new(),
            arrows: Vec::new(),
            text,
            at: (0.0, 0.0),
            degrees: 0.0,
        }
    }

    fn distance(&self, a: Xy, b: Xy, along: Option<PlaceAxis>, offset: f64) -> Option<Pen> {
        let h = self.height;
        let between = (b.0 - a.0, b.1 - a.1);
        let (direction, normal) = match along {
            // Whichever comes first: the line goes to the right or up.
            Some(PlaceAxis::X) => ((1.0, 0.0), (0.0, 1.0)),
            Some(PlaceAxis::Y) => ((0.0, 1.0), (1.0, 0.0)),
            None => {
                let length = math::hypot(between.0, between.1);
                if length < 1.0 {
                    return None;
                }
                let (x, y) = (between.0 / length, between.1 / length);
                ((x, y), (-y, x))
            }
        };
        let (a, b) = if dot(between, direction) < 0.0 {
            (b, a)
        } else {
            (a, b)
        };
        let length = dot((b.0 - a.0, b.1 - a.1), direction);
        if length < 1.0 {
            return None;
        }
        // Beyond both points on the side it is on.
        let levels = (dot(a, normal), dot(b, normal));
        let level = if offset < 0.0 {
            levels.0.min(levels.1)
        } else {
            levels.0.max(levels.1)
        } + offset;
        let mut pen = self.pen(millimeters(length)?);
        let mut ends = [(0.0, 0.0); 2];
        for ((from, own), end) in [(a, levels.0), (b, levels.1)].into_iter().zip(&mut ends) {
            *end = along_by(from, normal, level - own);
            let way = level - own;
            if way.abs() > h / 2.0 {
                let sign = way.signum();
                pen.lines.push(vec![
                    along_by(from, normal, sign * h / 3.0),
                    along_by(*end, normal, sign * h / 2.0),
                ]);
            }
        }
        let [from, to] = ends;
        let back = (-direction.0, -direction.1);
        let text = super::text_size(&pen.text, Nm(round_f64_to_i64(h)?)).0.0 as f64;
        let mut middle = along_by(from, direction, length / 2.0);
        if length > 3.0 * h {
            pen.lines.push(vec![from, to]);
            pen.arrow(from, back);
            pen.arrow(to, direction);
        } else {
            // No room inside: the arrows point at the lines from outside.
            pen.lines.push(vec![along_by(from, back, 2.0 * h), from]);
            pen.lines.push(vec![to, along_by(to, direction, 2.0 * h)]);
            pen.arrow(from, direction);
            pen.arrow(to, back);
        }
        if text > length {
            let beyond = 2.0 * h + text / 2.0;
            middle = along_by(to, direction, beyond);
            pen.lines
                .push(vec![to, along_by(to, direction, beyond + text / 2.0)]);
        }
        pen.degrees = readable(direction);
        let (sin, cos) = math::sin_cos(pen.degrees.to_radians());
        pen.at = along_by(middle, (-sin, cos), h * 0.9);
        Some(pen)
    }

    fn angle(&self, at: Xy, a: Xy, b: Xy, radius: f64) -> Option<Pen> {
        let h = self.height;
        let ray = |p: Xy| {
            let v = (p.0 - at.0, p.1 - at.1);
            let length = math::hypot(v.0, v.1);
            (length >= 1.0).then(|| (math::atan2(v.1, v.0).to_degrees(), length))
        };
        let ((from, near_a), (to, near_b)) = (ray(a)?, ray(b)?);
        let mut sweep = to - from;
        if sweep < 0.0 {
            sweep += 360.0;
        }
        let micro = round_f64_to_i64(sweep * 1e3)?;
        let text = format!("{}.{:03}", micro / 1000, micro % 1000);
        let mut pen = self.pen(format!("{}°", text.trim_end_matches('0').trim_end_matches('.')));
        let on = |degrees: f64, radius: f64| {
            let (sin, cos) = math::sin_cos(degrees.to_radians());
            along_by(at, (cos, sin), radius)
        };
        let steps = round_f64_to_i64((sweep / 5.0).max(1.0))?.clamp(1, 72);
        let arc = (0..=steps).map(|i| on(from + sweep * i as f64 / steps as f64, radius));
        pen.lines.push(arc.collect());
        for (degrees, reach) in [(from, near_a), (to, near_b)] {
            if radius + h / 2.0 > reach {
                pen.lines
                    .push(vec![on(degrees, reach), on(degrees, radius + h / 2.0)]);
            }
        }
        let tangent = |degrees: f64| {
            let (sin, cos) = math::sin_cos(degrees.to_radians());
            (-sin, cos)
        };
        let (start, end) = (tangent(from), tangent(to));
        pen.arrow(on(from, radius), (-start.0, -start.1));
        pen.arrow(on(to, radius), end);
        let width = super::text_size(&pen.text, Nm(round_f64_to_i64(h)?)).0.0 as f64;
        pen.at = on(from + sweep / 2.0, radius + h * 0.6 + width / 2.0);
        Some(pen)
    }

    fn round(&self, center: Xy, radius: f64, measure: RoundMeasure, toward: f64) -> Option<Pen> {
        let h = self.height;
        let (sin, cos) = math::sin_cos(toward.to_radians());
        let direction = (cos, sin);
        let (sign, value) = match measure {
            RoundMeasure::Radius => ("R", radius),
            RoundMeasure::Diameter => ("Ø", 2.0 * radius),
        };
        let mut pen = self.pen(format!("{sign}{}", millimeters(value)?));
        let edge = along_by(center, direction, radius);
        let knee = along_by(edge, direction, 2.0 * h);
        let to_right = cos >= 0.0;
        let width = super::text_size(&pen.text, Nm(round_f64_to_i64(h)?)).0.0 as f64;
        let way = if to_right { 1.0 } else { -1.0 };
        let shelf = along_by(knee, (way, 0.0), width + h / 2.0);
        pen.lines.push(vec![edge, knee, shelf]);
        pen.arrow(edge, (-cos, -sin));
        pen.at = (knee.0 + way * (width + h / 2.0) / 2.0, knee.1 + h * 0.9);
        // The middle of the circle, as drawings mark it.
        let arm = (radius / 2.0).min(h / 2.0);
        for (dx, dy) in [(arm, 0.0), (0.0, arm)] {
            let ends = [(center.0 - dx, center.1 - dy), (center.0 + dx, center.1 + dy)];
            pen.lines.push(ends.to_vec());
        }
        Some(pen)
    }

    fn ordinate(&self, point: Xy, from: Xy, along: PlaceAxis, offset: f64) -> Option<Pen> {
        let h = self.height;
        let (value, away) = match along {
            PlaceAxis::X => (point.0 - from.0, (0.0, 1.0)),
            PlaceAxis::Y => (point.1 - from.1, (1.0, 0.0)),
        };
        let sign = if offset < 0.0 { -1.0 } else { 1.0 };
        let mut pen = self.pen(millimeters(value)?);
        let end = along_by(point, away, offset);
        pen.lines.push(vec![along_by(point, away, sign * h / 3.0), end]);
        let width = super::text_size(&pen.text, Nm(round_f64_to_i64(h)?)).0.0 as f64;
        pen.at = along_by(end, away, sign * (h / 2.0 + width / 2.0));
        pen.degrees = readable(away);
        Some(pen)
    }
}
