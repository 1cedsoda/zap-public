//! Length tuning (`docs/21-pro.typ`, "Length tuning"): meanders that make single traces, pairs and groups
//! as long, or as slow, as they have to be.
//!
//! [`World::tune`] is a function of the board, the lines without their meanders, and the [`Request`]: the
//! source keeps the untuned course and what was asked for, and the meander follows from them. What it laid
//! is also given as [`Meander`]s, lobes with their places and sizes, from which [`Meander::lay`] makes the
//! same copper without the board.
//!
//! A meander is set to the nominal target; the tolerance only says whether anything has to be done. Lobes
//! keep the distances of [`Rules`] to foreign copper and [`Style::spacing`] to all copper of their own net,
//! the own line included. Applying a result is [`World::with`]; [`World::commit`] would smooth it away.

mod lay;
mod lobe;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2};

use super::exact::{COST_SHIFT, Cost, length};
use super::{Line, LineId, Outcome, Rules, Status, Vertex, World};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shape {
    /// The line runs back and forth beside itself; needs an amplitude of two pitches (spacing and width)
    /// or more, below that its lobes are those of an accordion.
    Trombone,
    /// Lobes at right angles to the line.
    #[default]
    Accordion,
    /// Low teeth with flanks of 45°.
    Sawtooth,
}

/// The corners of a trombone or an accordion; a sawtooth has only bends of 45°. A corner is at most half as
/// large as the runs that meet in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Corner {
    Square,
    /// Cut at 45°, this far from the corner.
    Chamfer(Nm),
    /// A quarter circle of this radius; for a pair, that of the inner line.
    Round(Nm),
}

/// The side of the line lobes stand on, seen along it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Side {
    /// In turn, or where there is room.
    #[default]
    Both,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Style {
    pub shape: Shape,
    /// How far a lobe reaches from the line, between centre lines, at most.
    pub amplitude: Nm,
    /// The gap between neighbouring legs of the meander, copper to copper.
    pub spacing: Nm,
    pub corner: Corner,
    pub side: Side,
}

/// A time in attoseconds: a nanometre of trace takes about seven.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Delay(pub i64);

impl Delay {
    pub fn from_seconds(s: f64) -> Option<Delay> {
        round_f64_to_i64(s * 1e18).map(Delay)
    }
}

/// How long a signal takes per length, in femtoseconds per metre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slowness(pub i64);

impl Slowness {
    /// From the nominal `delay_per_metre` of [`crate::pcb::si::Mode`].
    pub fn from_seconds_per_metre(s: f64) -> Option<Slowness> {
        round_f64_to_i64(s * 1e15).map(Slowness)
    }

    fn times(self, length: Cost) -> Delay {
        let v = i128::from(length) * i128::from(self.0) / (1_000_000 << COST_SHIFT);
        Delay(i64::try_from(v).unwrap_or(i64::MAX / 4))
    }
}

/// What the copper layers mean for length and delay. The default counts no via barrels and no delay.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Medium {
    /// How deep each copper layer lies.
    pub depth: Vec<Nm>,
    /// Per copper layer.
    pub slowness: Vec<Slowness>,
    /// Along the barrel of a via.
    pub barrel: Slowness,
}

/// A length and the delay over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub length: Nm,
    pub delay: Delay,
}

/// The copper of one signal between its ends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signal {
    /// In order. A via between two of them counts with its barrel between their layers.
    pub lines: Vec<LineId>,
    /// What is not on this board's layers: packages, series parts, cables.
    pub added: Reading,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quantity {
    Length(Nm),
    Delay(Delay),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Member {
    Single(Signal),
    /// Tuned with coupled lobes, then its shorter member alone, away from the other.
    Pair {
        signals: [Signal; 2],
        /// The most the two may differ; without it the tolerance of the target alone counts.
        skew: Option<Quantity>,
    },
}

/// What all members have to reach; without `to`, the longest (slowest) of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Length { to: Option<Nm>, tolerance: Nm },
    Delay { to: Option<Delay>, tolerance: Delay },
}

/// The part of a line lobes may stand on, between the places nearest to two points: where the pointer went
/// along it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub line: LineId,
    pub from: Point2,
    pub to: Point2,
}

/// One trace, a pair or a group with its target. The skew of a pair alone is a request for the pair without
/// `to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub members: Vec<Member>,
    pub target: Target,
    pub style: Style,
    /// Members with a stretch are tuned only there, the others anywhere.
    pub stretches: Vec<Stretch>,
    pub medium: Medium,
}

/// One bump of a meander. Lengths along and across the line are in steps: nanometres, on a diagonal
/// `sqrt(2)` nm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Lobe {
    /// The straight run of the line it stands on, by the corner that begins it.
    pub segment: usize,
    /// Where it begins, from that corner.
    pub at: i64,
    pub left: bool,
    /// The height; of a folded trombone, the height and the length of its folds.
    pub size: i64,
    /// How often a trombone runs back.
    pub folds: u32,
}

/// The lobes on one line, or on the two of a pair (counted along the first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meander {
    pub lines: Vec<LineId>,
    pub style: Style,
    pub lobes: Vec<Lobe>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Within the tolerance.
    Met,
    /// Too short still: there is no room for more.
    Short,
    /// Too long without any meander.
    Long,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tuned {
    pub before: Reading,
    pub after: Reading,
    pub verdict: Verdict,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tuning {
    /// Per signal, a pair's two after each other.
    pub signals: Vec<Tuned>,
    /// What was aimed at.
    pub target: Quantity,
    /// Whether every signal and the skew of every pair is within its tolerance.
    pub met: bool,
    /// The lines that changed.
    pub lines: Vec<(LineId, Vec<Vertex>)>,
    /// How they came about, to be laid in this order: a later one may stand on an earlier one.
    pub meanders: Vec<Meander>,
}

impl Tuning {
    /// The lines as an outcome for [`World::with`].
    pub fn outcome(&self) -> Outcome {
        let mut out = Outcome::new(if self.met { Status::Reached } else { Status::Short });
        out.lines.clone_from(&self.lines);
        out
    }
}

/// The length of a line along its arcs.
pub fn line_length(path: &[Vertex]) -> Nm {
    Nm((course_length(path) + (1 << (COST_SHIFT - 1))) >> COST_SHIFT)
}

fn course_length(path: &[Vertex]) -> Cost {
    use zap_base::num::math::{atan2, hypot};
    path.windows(2)
        .map(|w| {
            let Some(arc) = w[0].arc else {
                return length(w[0].at, w[1].at);
            };
            let from = |p: Point2| {
                let (x, y) = (p.x.0 - arc.center.x.0, p.y.0 - arc.center.y.0);
                (x as f64, y as f64)
            };
            let (a, b) = (from(w[0].at), from(w[1].at));
            let (a, b) = if arc.clockwise { (b, a) } else { (a, b) };
            let mut sweep = atan2(a.0 * b.1 - a.1 * b.0, a.0 * b.0 + a.1 * b.1);
            if sweep <= 0.0 {
                sweep += core::f64::consts::TAU;
            }
            let radius = f64::midpoint(hypot(a.0, a.1), hypot(b.0, b.1));
            round_f64_to_i64(radius * sweep * f64::from(1 << COST_SHIFT)).unwrap_or(0)
        })
        .sum()
}

impl Meander {
    /// The meander on `lines` as they are without it, one path per line; `None` when it does not fit them.
    /// Only the shape is made, distances are not looked at.
    pub fn lay(&self, lines: &[Line]) -> Option<Vec<Vec<Vertex>>> {
        lay::Strand::new(lines, &self.style)?.build(&self.lobes)
    }
}

impl World {
    /// Lengthens the members of `request` to its target as far as there is room.
    pub fn tune(&self, rules: &dyn Rules, request: &Request) -> Tuning {
        lay::tune(self, rules, request)
    }

    /// Length and delay of a signal as it lies on this board.
    pub fn reading(&self, medium: &Medium, signal: &Signal) -> Reading {
        lay::reading(self, medium, signal, &|line| {
            course_length(&self.runs[line as usize].path.vertices())
        })
    }
}
