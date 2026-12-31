//! Relations about tracks: they hold or not for the copper that lies on the board, whoever laid it. The router looks for a
//! path that keeps those of [`TrackRule::is_searched`]; a finding says what to do where there is none, or nobody looked.
//!
//! Everything is measured on the centre lines, which are chains of straight segments. What a relation says of directions
//! holds for every segment.

use zap_base::diag::Diagnostic;
use zap_base::num::math::{atan2, cos, sin, tan};
use zap_base::num::{Nm, Point2, Vec2};
use zap_model::{BoardLayout, Design, Directed, NodePos, Path, TrackRelation, TrackRule, TrackSpec};

use super::{
    Judge, ROUNDING, Verdict, cross, cuts, in_ring, length, mm, nanometers, onto, part_way, rule_text, short,
    verdict,
};
use crate::board::copper::{CopperGeometry, CopperItem, LaidBy};
use crate::board::footprint::Footprints;
use crate::board::{Board, codes};

/// Two directions this far apart are one, in degrees.
const STRAIGHT: f64 = 0.1;
/// Segments up to this length come from rounding and have no direction to speak of.
const GRAIN: f64 = 10_000.0;
/// How far a chain of chords may lie beside the arc it stands for.
const CHORD: f64 = 10_000.0;
/// The chords of a radius that was laid may be this much shorter than it.
const ROUND: f64 = 0.99;
/// The sides of a round end.
const SIDES: i32 = 8;

/// A straight piece of a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub a: Point2,
    pub b: Point2,
    pub layer: usize,
    pub width: Nm,
}

impl Segment {
    fn long(&self) -> f64 {
        length(self.a, self.b)
    }

    fn middle(&self) -> Point2 {
        self.at(0.5)
    }

    fn at(&self, t: f64) -> Point2 {
        part_way(self.a, self.b, t)
    }

    /// In degrees.
    fn heading(&self) -> f64 {
        heading(self.a, self.b)
    }

    /// The copper, its round ends as polygons.
    pub(super) fn outline(&self) -> Vec<Point2> {
        let (half, start) = (self.width.0 as f64 / 2.0, self.heading().to_radians());
        let quarter = core::f64::consts::FRAC_PI_2;
        let ends = [(self.b, start - quarter), (self.a, start + quarter)];
        let mut out = Vec::new();
        for (middle, from) in ends {
            for i in 0..=SIDES {
                let angle = from + 2.0 * quarter * f64::from(i) / f64::from(SIDES);
                let by = Vec2::new(nanometers(half * cos(angle)), nanometers(half * sin(angle)));
                out.extend(middle.checked_add(by));
            }
        }
        out
    }
}

fn heading(a: Point2, b: Point2) -> f64 {
    atan2((b.y.0 - a.y.0) as f64, (b.x.0 - a.x.0) as f64).to_degrees()
}

/// How far two directions are apart, modulo half a turn.
fn off(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(180.0);
    d.min(180.0 - d)
}

/// The copper of a track on the spans of `between`, or all of it, with the points of its centre line.
fn pieces<'b>(
    board: &'b Board,
    track: &Path,
    between: Option<(usize, usize)>,
) -> impl Iterator<Item = (usize, &'b CopperItem, &'b [Point2], Nm)> {
    let of = move |by: &LaidBy| match by {
        LaidBy::Track { path, span, .. } if path == track => match (between, span) {
            (None, _) => true,
            (Some((from, to)), Some(span)) => (from..to).contains(span),
            (Some(_), None) => false,
        },
        _ => false,
    };
    let copper = board.copper.iter().enumerate();
    let mut laid: Vec<_> = copper
        .filter(|(_, c)| of(&c.by))
        .filter_map(|(i, c)| match &c.geometry {
            CopperGeometry::Track { points, width } => Some((i, c, points.as_slice(), *width)),
            CopperGeometry::Area(_) => None,
        })
        .collect();
    // The router lays what is stated first.
    laid.sort_by_key(|(_, c, ..)| match c.by {
        LaidBy::Track { span, .. } => span,
        _ => None,
    });
    laid.into_iter()
}

pub fn segments(board: &Board, track: &Path, between: Option<(usize, usize)>) -> Vec<Segment> {
    let mut out = Vec::new();
    for (_, item, points, width) in pieces(board, track, between) {
        out.extend(points.windows(2).map(|w| Segment {
            a: w[0],
            b: w[1],
            layer: item.layer,
            width,
        }));
    }
    out
}

/// Where an item of a track lies: where the copper of its span starts, and at the last one where all of it ends. The
/// middle of a bundle is one piece over several spans; there it is the point nearest to the stated place. `None`
/// without copper.
pub fn node_at(board: &Board, spec: &TrackSpec, node: usize) -> Option<Point2> {
    if let Some((_, _, points, _)) = pieces(board, &spec.path, Some((node, node + 1))).next() {
        return points.first().copied();
    }
    if node + 1 == spec.nodes.len() {
        return pieces(board, &spec.path, None).last()?.2.last().copied();
    }
    let at = match &spec.nodes.get(node)?.pos {
        NodePos::Fixed(at) if spec.instance.is_root() => *at,
        NodePos::Fixed(at) => board.placements.frame(&spec.instance)?.apply_point(*at)?,
        _ => return None,
    };
    let all = segments(board, &spec.path, None)
        .into_iter()
        .map(|s| onto(at, s.a, s.b));
    all.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, p)| p)
}
/// A run of centre line without a gap, as the pieces of copper it goes through.
pub fn runs(
    board: &Board,
    track: &Path,
    between: Option<(usize, usize)>,
    one_layer: bool,
) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut end: Option<(Point2, usize)> = None;
    for (i, item, points, _) in pieces(board, track, between) {
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            continue;
        };
        let goes_on = end.is_some_and(|(p, layer)| p == *first && (!one_layer || layer == item.layer));
        match out.last_mut().filter(|_| goes_on) {
            Some(run) => run.push(i),
            None => out.push(vec![i]),
        }
        end = Some((*last, item.layer));
    }
    out
}

/// The points of a run, each once.
fn line_of(board: &Board, run: &[usize]) -> Vec<Point2> {
    let mut out: Vec<Point2> = Vec::new();
    for item in run.iter().filter_map(|i| board.copper.get(*i)) {
        if let CopperGeometry::Track { points, .. } = &item.geometry {
            for p in points {
                if out.last() != Some(p) {
                    out.push(*p);
                }
            }
        }
    }
    out
}

/// A change of direction.
struct Corner {
    at: Point2,
    /// In degrees, up to 180.
    turn: f64,
    /// Half the length of both legs.
    half: f64,
}

fn corners(line: &[Point2]) -> Vec<Corner> {
    line.windows(3)
        .map(|w| {
            let d = (heading(w[1], w[2]) - heading(w[0], w[1])).rem_euclid(360.0);
            Corner {
                at: w[1],
                turn: d.min(360.0 - d),
                half: (length(w[0], w[1]) + length(w[1], w[2])) / 2.0,
            }
        })
        .collect()
}

impl Corner {
    /// The largest arc into a sharp corner that stays within [`CHORD`] of it, by half its turn in radians.
    fn sharp(half: f64) -> f64 {
        CHORD / (1.0 / cos(half) - 1.0)
    }

    fn is_sharp(&self) -> bool {
        self.turn > STRAIGHT
            && self.half > 0.0
            && self.radius() >= Self::sharp((self.turn / 2.0).to_radians())
    }
    /// The largest radius a corner may stand for: that of the arc its chords lie on, and no larger than an arc through a
    /// sharp corner can be without leaving it by more than [`CHORD`].
    fn radius(&self) -> f64 {
        let half = (self.turn / 2.0).to_radians();
        if self.turn <= STRAIGHT {
            return f64::INFINITY;
        }
        if self.turn >= 179.0 {
            return 0.0;
        }
        (self.half / (2.0 * sin(half))).min(Self::sharp(half))
    }
}

/// Whether the corner of a chain at its middle point turns no tighter than `radius`, as the chords of an arc do.
pub fn is_round(points: [Point2; 3], radius: Nm) -> bool {
    let corner = corners(&points);
    corner.iter().all(|c| c.radius() >= radius.0 as f64 * ROUND)
}
/// What is left of `0..1` without `parts`.
fn uncovered(mut parts: Vec<(f64, f64)>) -> f64 {
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut open, mut end) = (0.0, 0.0f64);
    for (from, to) in parts {
        open += (from - end).max(0.0);
        end = end.max(to);
    }
    open + (1.0 - end).max(0.0)
}

fn degrees(v: f64) -> String {
    let text = format!("{v:.2}");
    format!("{}deg", text.trim_end_matches('0').trim_end_matches('.'))
}

/// A relation in one line.
pub fn text(rule: &TrackRule) -> String {
    let of = |d: &Directed| match d {
        Directed::Track(path) => path.to_string(),
        Directed::Curve(_) => "a curve".to_owned(),
    };
    match rule {
        TrackRule::Placed(rule) => rule_text(rule),
        TrackRule::Turned { track, to, angle } => match angle.0 {
            0 => format!("parallel({track}, {})", of(to)),
            90_000_000 => format!("perpendicular({track}, {})", of(to)),
            v => format!("angle({track}, {}) = {}", of(to), degrees(v as f64 / 1e6)),
        },
        TrackRule::Heading { track, angle } => match angle.0 {
            0 => format!("horizontal({track})"),
            90_000_000 => format!("vertical({track})"),
            v => format!("dir({track}) = {}", degrees(v as f64 / 1e6)),
        },
        TrackRule::Collinear { track, to } => format!("collinear({track}, {})", of(to)),
        TrackRule::Tangent { track, to } => format!("tangent({track}, {})", of(to)),
        TrackRule::OnTrack { point, track, middle } => {
            let f = if *middle { "midpoint" } else { "on" };
            format!("{f}({}, {track})", super::anchor_text(point))
        }
        TrackRule::Ratio { a, b, .. } => format!("ratio({}, {})", of(a), of(b)),
        TrackRule::Follow { track, other, offset } => format!("follow({track}, {other}) {}", mm(*offset)),
        TrackRule::Straight(track) => format!("straight({track})"),
        TrackRule::BendRadius { track, min } => format!("bend_radius({track}) >= {}", mm(*min)),
        TrackRule::NoCross { a, b } => format!("no_cross({a}, {b})"),
    }
}

impl Judge<'_> {
    fn spans_of(&self, relation: &TrackRelation, track: &Path) -> Option<(usize, usize)> {
        let of = relation.between.as_ref().filter(|s| s.track == *track)?;
        let spec = self.laid?.1.tracks.iter().find(|t| t.path == *track)?;
        stretch(spec, &of.from, &of.to)
    }

    /// The parts of a segment inside an area.
    fn clipped(&self, s: Segment, rings: &[Vec<Point2>]) -> Vec<Segment> {
        let cuts = cuts(s.a, s.b, rings);
        let parts = cuts.windows(2).map(|w| Segment {
            a: s.at(w[0]),
            b: s.at(w[1]),
            ..s
        });
        parts.filter(|p| lies_in(p.middle(), rings)).collect()
    }

    /// The segments of a track that the relation is about.
    fn meant(&self, relation: &TrackRelation, board: &Board, track: &Path) -> Vec<Segment> {
        let all = segments(board, track, self.spans_of(relation, track));
        match &relation.within {
            None => all,
            Some(area) => {
                let rings = self.area(area, &relation.scope);
                all.into_iter().flat_map(|s| self.clipped(s, &rings)).collect()
            }
        }
    }

    /// What a track is compared with, as segments on the board. An area limits the track, not this.
    fn directed(&self, relation: &TrackRelation, board: &Board, of: &Directed) -> Option<Vec<Segment>> {
        match of {
            Directed::Track(track) => {
                let all = segments(board, track, self.spans_of(relation, track));
                Some(all).filter(|s| !s.is_empty())
            }
            Directed::Curve(points) => {
                let frame = self.frame(&relation.scope);
                let points: Option<Vec<Point2>> = points.iter().map(|p| frame.apply_point(*p)).collect();
                let segment = |w: &[Point2]| Segment {
                    a: w[0],
                    b: w[1],
                    layer: 0,
                    width: Nm::ZERO,
                };
                Some(points?.windows(2).map(segment).collect())
            }
        }
    }

    /// How a relation of tracks stands. `None` where a track it needs has no copper: the router reports that.
    pub fn judge_tracks(&self, relation: &TrackRelation) -> Option<Verdict> {
        let (board, _) = self.laid?;
        let of = |track: &Path| Some(self.meant(relation, board, track)).filter(|s| !s.is_empty());
        let has_copper = |track: &Path| pieces(board, track, None).next().is_some();
        let far = |far: f64, holds: bool, said: String| Verdict {
            holds,
            said,
            gap: Some(nanometers(far)),
        };
        let spans = |track: &Path| self.spans_of(relation, track);
        Some(match &relation.rule {
            TrackRule::Placed(rule) => self.judge(&zap_model::LayoutConstraint {
                rule: rule.clone(),
                span: relation.span,
                scope: relation.scope.clone(),
            })?,
            TrackRule::Turned { track, to, angle } => {
                let (own, others) = (of(track)?, self.directed(relation, board, to)?);
                let want = angle.0 as f64 / 1e6;
                // The first angle is against the second direction, and a mirrored copy turns the other way.
                let want = if self.is_mirrored(&relation.scope) {
                    -want
                } else {
                    want
                };
                let mut worst = 0.0f64;
                for s in own.iter().filter(|s| s.long() > GRAIN) {
                    let middle = s.middle();
                    let beside = others.iter().filter(|o| o.long() > GRAIN);
                    let beside: Vec<_> = beside.map(|o| (onto(middle, o.a, o.b).0, o)).collect();
                    let least = beside.iter().map(|(far, _)| *far).min_by(f64::total_cmp)?;
                    let near = beside.iter().filter(|(far, _)| *far <= least + CHORD);
                    let least = near.map(|(_, o)| off(o.heading() - s.heading(), want));
                    worst = worst.max(least.min_by(f64::total_cmp)?);
                }
                let said = format!("a segment is {} off that direction", degrees(worst));
                verdict(worst <= STRAIGHT, said)
            }
            TrackRule::Heading { track, angle } => {
                let axis = self.frame(&relation.scope);
                let turned = axis.apply_vec(Vec2::new(
                    nanometers(1e9 * cos((angle.0 as f64 / 1e6).to_radians())),
                    nanometers(1e9 * sin((angle.0 as f64 / 1e6).to_radians())),
                ))?;
                let want = atan2(turned.y.0 as f64, turned.x.0 as f64).to_degrees();
                let own = of(track)?;
                let long = own.iter().filter(|s| s.long() > GRAIN);
                let worst = long.map(|s| off(s.heading(), want)).fold(0.0, f64::max);
                let said = format!("a segment is {} off that direction", degrees(worst));
                verdict(worst <= STRAIGHT, said)
            }
            TrackRule::Collinear { track, to } => {
                let (own, others) = (of(track)?, self.directed(relation, board, to)?);
                let line = others.iter().max_by(|a, b| a.long().total_cmp(&b.long()))?;
                let mut points = others.iter().chain(&own).flat_map(|s| [s.a, s.b]);
                let worst = points.try_fold(0.0f64, |most, p| Some(most.max(beside_line(p, line)?)))?;
                let said = format!("it lies up to {} beside the line", short(nanometers(worst)));
                far(worst, worst <= CHORD, said)
            }
            TrackRule::Tangent { track, to } => {
                let (own, others) = (of(track)?, self.directed(relation, board, to)?);
                let pairs = || own.iter().flat_map(|s| others.iter().map(move |o| (s, o)));
                let gap = |(s, o): (&Segment, &Segment)| {
                    let ends = [
                        onto(s.a, o.a, o.b),
                        onto(s.b, o.a, o.b),
                        onto(o.a, s.a, s.b),
                        onto(o.b, s.a, s.b),
                    ];
                    ends.into_iter().map(|e| e.0).fold(f64::INFINITY, f64::min)
                };
                let least = pairs().map(gap).min_by(f64::total_cmp)?;
                // The chords of a curve are crossed by a line that touches the curve.
                let crosses = pairs().any(|(s, o)| {
                    let turn = (off(s.heading(), o.heading()) / 2.0).to_radians();
                    cross(s.a, s.b, o.a, o.b) && o.long().min(s.long()) * tan(turn) > 2.0 * CHORD
                });
                let said = if crosses {
                    "it crosses the curve".to_owned()
                } else {
                    format!("it lies {} beside the curve", short(nanometers(least)))
                };
                far(least, least <= CHORD && !crosses, said)
            }
            TrackRule::OnTrack { point, track, middle } => {
                let (p, own) = (self.point(point)?, of(track)?);
                let there = if *middle {
                    let half = own.iter().map(Segment::long).sum::<f64>() / 2.0;
                    let mut before = 0.0;
                    let at = own.iter().find_map(|s| {
                        let start = before;
                        before += s.long();
                        (before >= half && s.long() > 0.0).then(|| s.at((half - start) / s.long()))
                    });
                    length(p, at?)
                } else {
                    own.iter().map(|s| onto(p, s.a, s.b).0).min_by(f64::total_cmp)?
                };
                let holds = there <= (2 * ROUNDING) as f64;
                far(
                    there,
                    holds,
                    format!("it lies {} beside it", short(nanometers(there))),
                )
            }
            TrackRule::Ratio {
                a,
                b,
                of: (low, high),
            } => {
                let sum = |d: &Directed| -> Option<f64> {
                    let all = match d {
                        Directed::Track(track) => of(track)?,
                        Directed::Curve(_) => self.directed(relation, board, d)?,
                    };
                    Some(all.iter().map(Segment::long).sum())
                };
                let (a, b) = (sum(a)?, sum(b)?);
                let slack = (2 * ROUNDING) as f64;
                let holds = a >= b * *low as f64 / 1e6 - slack && a <= b * *high as f64 / 1e6 + slack;
                verdict(
                    holds,
                    format!(
                        "the lengths are {} and {}",
                        short(nanometers(a)),
                        short(nanometers(b))
                    ),
                )
            }
            TrackRule::Follow { track, other, offset } => {
                // A stretch of the other track is what this one follows.
                let of_other = spans(other).is_some();
                let (first, second) = if of_other { (other, track) } else { (track, other) };
                let (own, beside) = (of(first)?, segments(board, second, None));
                if beside.is_empty() {
                    return None;
                }
                let offset = offset.0 as f64;
                let mut open = 0.0;
                for s in own.iter().filter(|s| s.long() > GRAIN) {
                    let along = beside.iter().filter_map(|o| s.beside(o, offset)).collect();
                    let left = uncovered(along) * s.long();
                    open += if left > GRAIN { left } else { 0.0 };
                }
                let said = format!("{} of it runs elsewhere", short(nanometers(open)));
                verdict(open <= 0.0, said)
            }
            TrackRule::Straight(track) => {
                if !has_copper(track) {
                    return None;
                }
                let turns = self.corners_of(relation, board, track, false);
                let bends: Vec<&Corner> = turns
                    .iter()
                    .filter(|c| c.turn > STRAIGHT && c.half > GRAIN)
                    .collect();
                let said = match bends.len() {
                    1 => "it has a corner".to_owned(),
                    n => format!("it has {n} corners"),
                };
                verdict(bends.is_empty(), said)
            }
            TrackRule::BendRadius { track, min } => {
                if !has_copper(track) {
                    return None;
                }
                let turns = self.corners_of(relation, board, track, true);
                let least = turns.iter().map(Corner::radius).min_by(f64::total_cmp);
                let least = least.unwrap_or(f64::INFINITY);
                let said = if turns.iter().any(|c| c.is_sharp() && c.radius() <= least) {
                    "it has a sharp corner that has no room for the arc, or that others join".to_owned()
                } else {
                    format!("the smallest radius is {}", short(nanometers(least)))
                };
                verdict(least >= min.0 as f64 * ROUND, said)
            }
            TrackRule::NoCross { a, b } => {
                let line = |track: &Path| -> Vec<Vec<Point2>> {
                    let runs = runs(board, track, spans(track), false);
                    runs.iter().map(|r| line_of(board, r)).collect()
                };
                if !has_copper(a) || !has_copper(b) {
                    return None;
                }
                let (a, b) = (line(a), line(b));
                let crosses = a.iter().any(|p| b.iter().any(|q| crossing(p, q)));
                verdict(!crosses, "they cross".to_owned())
            }
        })
    }

    fn is_mirrored(&self, scope: &Path) -> bool {
        let frame = self.frame(scope);
        let x = frame.apply_vec(Vec2::new(Nm(1_000_000), Nm::ZERO));
        let y = frame.apply_vec(Vec2::new(Nm::ZERO, Nm(1_000_000)));
        x.zip(y).is_some_and(|(x, y)| {
            i128::from(x.x.0) * i128::from(y.y.0) < i128::from(x.y.0) * i128::from(y.x.0)
        })
    }

    fn corners_of(
        &self,
        relation: &TrackRelation,
        board: &Board,
        track: &Path,
        one_layer: bool,
    ) -> Vec<Corner> {
        let runs = runs(board, track, self.spans_of(relation, track), one_layer);
        let mut out: Vec<Corner> = runs.iter().flat_map(|r| corners(&line_of(board, r))).collect();
        if let Some(area) = &relation.within {
            let rings = self.area(area, &relation.scope);
            out.retain(|c| lies_in(c.at, &rings));
        }
        out
    }
}

impl Segment {
    /// From where to where `other` runs beside this one at a distance, as shares of its length. Around a corner the outer
    /// line is longer than the inner one, by less than the distance on both sides.
    fn beside(&self, other: &Segment, distance: f64) -> Option<(f64, f64)> {
        let long = self.long();
        if other.long() <= 0.0 || off(self.heading(), other.heading()) > STRAIGHT {
            return None;
        }
        let there = beside_line(other.middle(), self)?;
        if (there - distance).abs() > CHORD {
            return None;
        }
        let (dx, dy) = (
            (self.b.x.0 - self.a.x.0) as f64 / long,
            (self.b.y.0 - self.a.y.0) as f64 / long,
        );
        let on = |p: Point2| (p.x.0 - self.a.x.0) as f64 * dx + (p.y.0 - self.a.y.0) as f64 * dy;
        let (p, q) = (on(other.a), on(other.b));
        let (from, to) = (p.min(q) - distance, p.max(q) + distance);
        (from < long && to > 0.0).then_some(((from / long).max(0.0), (to / long).min(1.0)))
    }
}

/// How far a point is from the line through a segment.
fn beside_line(p: Point2, line: &Segment) -> Option<f64> {
    let long = line.long();
    let (dx, dy) = ((line.b.x.0 - line.a.x.0) as f64, (line.b.y.0 - line.a.y.0) as f64);
    let (px, py) = ((p.x.0 - line.a.x.0) as f64, (p.y.0 - line.a.y.0) as f64);
    (long > 0.0).then(|| (dx * py - dy * px).abs() / long)
}

fn lies_in(p: Point2, rings: &[Vec<Point2>]) -> bool {
    rings.iter().filter(|r| in_ring(p, r)).count() % 2 == 1
}

/// Whether two centre lines cross. One that ends on the other, as at a junction, does not.
fn crossing(a: &[Point2], b: &[Point2]) -> bool {
    let through = |line: &[Point2], other: &[Point2]| {
        let is_at = |p: Point2, q: Point2| length(p, q) <= ROUNDING as f64;
        line.windows(3).any(|w| {
            (1..other.len()).any(|i| {
                let (from, to) = (other[i - 1], other[i]);
                if onto(w[1], from, to).0 > ROUNDING as f64 {
                    return false;
                }
                // Both ways along the other line, `None` where it ends here.
                let back = if is_at(from, w[1]) {
                    i.checked_sub(2).map(|i| other[i])
                } else {
                    Some(from)
                };
                let on = if is_at(to, w[1]) {
                    other.get(i + 1).copied()
                } else {
                    Some(to)
                };
                back.zip(on)
                    .is_some_and(|(back, on)| is_between(w[1], [w[0], w[2]], back, on))
            })
        })
    };
    a.windows(2)
        .any(|s| b.windows(2).any(|t| cross(s[0], s[1], t[0], t[1])))
        || through(a, b)
        || through(b, a)
}

/// Whether the two `arms` of a corner at `at` keep `p` and `q` apart. One that lies along an arm is on neither side.
fn is_between(at: Point2, arms: [Point2; 2], p: Point2, q: Point2) -> bool {
    let turn = |to: Point2| (heading(at, to) - heading(at, arms[0])).rem_euclid(360.0);
    let end = turn(arms[1]);
    let side = |to: Point2| {
        let turn = turn(to);
        let is_along = |arm: f64| (turn - arm).abs() <= STRAIGHT;
        (![0.0, 360.0, end].into_iter().any(is_along)).then_some(turn < end)
    };
    side(p).zip(side(q)).is_some_and(|(p, q)| p != q)
}

/// `layout.relation` for every relation of tracks that the copper of `board` does not meet.
pub fn findings(
    design: &Design,
    layout: &BoardLayout,
    board: &Board,
    footprints: &Footprints,
) -> Vec<Diagnostic> {
    let judge = Judge::new(design, footprints, &board.placements).on_board(board, layout);
    let mut out = Vec::new();
    for relation in &layout.track_relations {
        let Some(found) = judge.judge_tracks(relation).filter(|v| !v.holds) else {
            continue;
        };
        let message = format!("`{}` does not hold: {}", text(&relation.rule), found.said);
        let hint = match relation.rule {
            TrackRule::BendRadius { .. } => {
                "the corners of the track are rounded after routing where both legs have room for the arc"
                    .to_owned()
            }
            ref rule if rule.is_searched() => {
                "automatic spans keep this where any path can: look at the ends of the track, at what is led by hand and at \
                 what stands in the way, or run `zap solve route` if the wires are older than the relation"
                    .to_owned()
            }
            _ => "the router does not look for a path that keeps this; state the places of nodes in the `path` of the \
                  track, or route it by hand"
                .to_owned(),
        };
        let mut d = Diagnostic::error(codes::RELATION, relation.span, message).with_hint(hint);
        if let Some(gap) = found.gap {
            d = d.with_arg("gap", zap_base::diag::Value::float(gap.0 as f64 * 1e-6));
        }
        if !relation.scope.is_root() {
            d = d.with_path(relation.scope.to_string());
        }
        out.push(d);
    }
    out
}

/// From which node to which later one of a track a stretch goes, by the names of its ends.
pub fn stretch(track: &zap_model::TrackSpec, a: &str, b: &str) -> Option<(usize, usize)> {
    let first = |name: &str| track.nodes.iter().position(|n| n.name == name);
    let (a, b) = (first(a)?, track.nodes.iter().rposition(|n| n.name == b)?);
    (a != b).then(|| (a.min(b), a.max(b)))
}
#[cfg(test)]
mod tests;
