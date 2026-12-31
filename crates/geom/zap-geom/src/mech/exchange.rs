//! A board as it goes to a mechanical design tool and comes back (IDX, IDF): its outline, holes, limits and parts as
//! boxes, without copper. All in the frame of the flat board, the lower face at `z = 0`.
//!
//! Tools round what they write, so nothing here is compared exactly: [`Contour::is_close`] and [`Station::is_close`]
//! say whether something moved.

use std::collections::BTreeSet;

use core::f64::consts::PI;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Angle, Nm, Point2, math};

use crate::drawing::{Ellipse, Path, Step};
use crate::layers::Side;
use crate::poly::{self, Arc, Join, PolyError, Shape, arc_points, rounded};
use crate::value::TOLERANCE;

/// What differs by less was rounded, not moved.
pub const SLACK: Nm = Nm(5_000);
const TURN_SLACK: i64 = 20_000;

/// A closed line of straight sides and arcs, each at most a quarter turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ring(Vec<poly::Side>);

impl Ring {
    pub fn new(sides: Vec<poly::Side>) -> Ring {
        Ring(sides)
    }

    /// Of a ring of chords, with the arcs they were made from.
    pub fn of(points: &[Point2]) -> Ring {
        Ring(rounded(points))
    }

    pub fn circle(center: Point2, diameter: Nm) -> Ring {
        let r = Nm(diameter.0 / 2);
        let arc = Arc {
            center,
            radius: r,
            counterclockwise: true,
        };
        let at = |x: i64, y: i64| poly::Side {
            from: Point2::new(Nm(center.x.0 + x), Nm(center.y.0 + y)),
            arc: Some(arc),
        };
        Ring(vec![at(r.0, 0), at(0, r.0), at(-r.0, 0), at(0, -r.0)])
    }

    pub fn sides(&self) -> &[poly::Side] {
        &self.0
    }

    /// Each side with its end.
    pub fn spans(&self) -> impl Iterator<Item = (Point2, Point2, Option<Arc>)> + '_ {
        let ends = self.0.iter().cycle().skip(1);
        self.0.iter().zip(ends).map(|(a, b)| (a.from, b.from, a.arc))
    }

    /// Center and diameter if it is one.
    pub fn as_circle(&self) -> Option<(Point2, Nm)> {
        let first = self.0.first()?.arc?;
        let near = |a: Nm, b: Nm| (a.0 - b.0).abs() <= SLACK.0;
        let same = |arc: Arc| {
            near(arc.center.x, first.center.x)
                && near(arc.center.y, first.center.y)
                && near(arc.radius, first.radius)
        };
        let round = self.0.len() >= 3 && self.0.iter().all(|s| s.arc.is_some_and(same));
        round.then_some((first.center, Nm(first.radius.0 * 2)))
    }

    /// The ring as chords.
    pub fn points(&self) -> Result<Vec<Point2>, PolyError> {
        let mut out = Vec::new();
        for (from, to, arc) in self.spans() {
            out.push(from);
            let Some(arc) = arc else { continue };
            let (start, sweep) = turn(from, to, &arc);
            let (Some(start), Some(sweep)) = (angle(start), angle(sweep)) else {
                continue;
            };
            if sweep == Angle::ZERO {
                continue;
            }
            let points = arc_points(arc.center, arc.radius, start, sweep, TOLERANCE)?;
            // The ends are the corners themselves; those on the circle are off by its rounding.
            out.extend(points.iter().skip(1).take(points.len().saturating_sub(2)));
        }
        Ok(out)
    }

    /// The ring as a path of a drawing whose unit is a nanometre.
    pub fn path(&self) -> Path {
        let xy = |p: Point2| (p.x.0 as f64, p.y.0 as f64);
        let step = |(from, to, arc): (Point2, Point2, Option<Arc>)| match arc {
            None => Step::Line(xy(to)),
            Some(arc) => {
                let (start, sweep) = turn(from, to, &arc);
                let degrees = 180.0 / PI;
                let radius = arc.radius.0 as f64;
                let ellipse = Ellipse::circle(xy(arc.center), radius, start * degrees, sweep * degrees);
                Step::Arc(ellipse, xy(to))
            }
        };
        Path {
            start: self.0.first().map_or((0.0, 0.0), |s| xy(s.from)),
            steps: self.spans().map(step).collect(),
            closed: true,
        }
    }
}

/// Not normalized: a sweep has a direction.
fn angle(radians: f64) -> Option<Angle> {
    round_f64_to_i64(radians * (180_000_000.0 / PI)).map(Angle)
}

/// The angle an arc starts at and by how much it turns, in radians.
pub fn turn(from: Point2, to: Point2, arc: &Arc) -> (f64, f64) {
    let at = |p: Point2| {
        let (x, y) = (p.x.0 - arc.center.x.0, p.y.0 - arc.center.y.0);
        math::atan2(y as f64, x as f64)
    };
    let (a, b) = (at(from), at(to));
    let sweep = match (arc.counterclockwise, b - a) {
        (true, d) if d < 0.0 => d + 2.0 * PI,
        (false, d) if d > 0.0 => d - 2.0 * PI,
        (_, d) => d,
    };
    (a, sweep)
}

/// An area with holes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contour {
    pub outer: Ring,
    pub holes: Vec<Ring>,
}

impl Contour {
    /// One for each part of `shape`.
    pub fn of(shape: &Shape) -> Vec<Contour> {
        let ring = |c: &poly::Contour| Ring::of(c.points());
        let area = |p: &poly::Polygon| Contour {
            outer: ring(p.outer()),
            holes: p.holes().iter().map(ring).collect(),
        };
        shape.polygons().iter().map(area).collect()
    }

    pub fn shape(&self) -> Result<Shape, PolyError> {
        let mut shape = Shape::polygon(&self.outer.points()?)?;
        for hole in &self.holes {
            shape = shape.difference(&Shape::polygon(&hole.points()?)?);
        }
        Ok(shape)
    }

    /// Whether no edge of one is further from the other than rounding explains.
    pub fn is_close(&self, other: &Contour) -> bool {
        let (Ok(a), Ok(b)) = (self.shape(), other.shape()) else {
            return self == other;
        };
        let within = |a: &Shape, b: &Shape| {
            b.offset(SLACK, Join::Round, TOLERANCE)
                .is_ok_and(|b| a.difference(&b).is_empty())
        };
        within(&a, &b) && within(&b, &a)
    }
}

/// What an item is called and how often it was changed since the first message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tag {
    /// The first is ours: the path of a part (`psu.u1`), or what the other side calls it.
    pub names: Vec<String>,
    pub sequence: u32,
}

impl Tag {
    pub fn new(name: impl Into<String>) -> Tag {
        Tag {
            names: vec![name.into()],
            sequence: 1,
        }
    }

    pub fn name(&self) -> &str {
        self.names.first().map_or("", String::as_str)
    }

    pub fn is(&self, name: &str) -> bool {
        self.names.iter().any(|n| n == name)
    }

    /// Whether both are names of one thing.
    pub fn meets(&self, other: &Tag) -> bool {
        self.names.iter().any(|n| other.is(n))
    }
}

/// Where something stands on the board: as [`crate::board::WorldPlacement`], so on the bottom it is mirrored across its
/// own `y` axis first and then turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Station {
    pub at: Point2,
    pub rot: Angle,
    pub side: Side,
}

impl Station {
    pub fn is_close(&self, other: &Station) -> bool {
        let near = |a: Nm, b: Nm| (a.0 - b.0).abs() <= SLACK.0;
        let turned = Angle(self.rot.0 - other.rot.0).normalized().0;
        near(self.at.x, other.at.x)
            && near(self.at.y, other.at.y)
            && turned.min(Angle::FULL_TURN.0 - turned) <= TURN_SLACK
            && self.side == other.side
    }
}

/// A part as a box: its outline seen from above in its own frame, and its height over the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub tag: Tag,
    /// `U1`; the path where the design prints none.
    pub designator: String,
    pub package: String,
    /// The manufacturer's number.
    pub number: String,
    pub station: Station,
    pub outline: Option<Ring>,
    pub height: Nm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hole {
    pub tag: Tag,
    /// On the board.
    pub ring: Ring,
    pub plated: bool,
    /// The part it belongs to, and whether that part is this hole alone: a mounting hole, which the other side may move.
    pub part: Option<String>,
    pub is_mounting: bool,
}

/// What a limit is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Subject {
    Copper,
    Vias,
    Parts,
    TestPoints,
    Other,
}

/// An area some things stay out of, or inside of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limit {
    pub tag: Tag,
    pub inside: bool,
    pub of: Subject,
    /// `None`: both sides.
    pub side: Option<Side>,
    pub area: Contour,
    /// Only what is higher than this: the most height parts may have in the area.
    pub height: Option<Nm>,
}

impl Limit {
    /// Whether it asks for the same.
    pub fn is_close(&self, other: &Limit) -> bool {
        let height = match (self.height, other.height) {
            (Some(a), Some(b)) => (a.0 - b.0).abs() <= SLACK.0,
            (a, b) => a == b,
        };
        height
            && (self.inside, self.of, self.side) == (other.inside, other.of, other.side)
            && self.area.is_close(&other.area)
    }
}

/// The board of one message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exchange {
    pub thickness: Nm,
    /// Of a board in one piece. A message about other changes has none.
    pub outline: Option<Contour>,
    pub outline_sequence: u32,
    pub holes: Vec<Hole>,
    pub limits: Vec<Limit>,
    pub parts: Vec<Part>,
}

/// What a message says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub board: Exchange,
    /// Only what differs from an earlier board is in it; else all of the board.
    pub is_change: bool,
    /// The names of what is gone, in a message of changes.
    pub deleted: BTreeSet<String>,
    /// What the file holds and the reader left out, for people.
    pub notes: Vec<String>,
}

impl Message {
    /// The whole board: the message itself, or `base` with its changes.
    pub fn on(&self, base: &Exchange) -> Exchange {
        if !self.is_change {
            return self.board.clone();
        }
        let gone = |tag: &Tag| tag.names.iter().any(|n| self.deleted.contains(n));
        let new = &self.board;
        Exchange {
            thickness: if new.outline.is_some() && new.thickness > Nm::ZERO {
                new.thickness
            } else {
                base.thickness
            },
            outline: new.outline.clone().or_else(|| base.outline.clone()),
            outline_sequence: base.outline_sequence.max(new.outline_sequence),
            holes: merged(&base.holes, &new.holes, |h| &h.tag, gone),
            limits: merged(&base.limits, &new.limits, |l| &l.tag, gone),
            parts: merged(&base.parts, &new.parts, |p| &p.tag, gone),
        }
    }
}

fn merged<T: Clone>(base: &[T], new: &[T], tag: impl Fn(&T) -> &Tag, gone: impl Fn(&Tag) -> bool) -> Vec<T> {
    let newer = |old: &T| new.iter().find(|n| tag(n).meets(tag(old)));
    let kept = base.iter().filter(|old| !gone(tag(old)));
    let mut out: Vec<T> = kept.map(|old| newer(old).unwrap_or(old).clone()).collect();
    let is_new = |n: &&T| !base.iter().any(|old| tag(old).meets(tag(n)));
    out.extend(new.iter().filter(is_new).cloned());
    out
}
