//! Relations between placeables on a placed board (`spec/spec.md`, section 12.3): the one place that says what each
//! measures and when it holds. The placement solver verifies its result with a [`Judge`] and the check `layout.relation`
//! ([`findings`]) reads the same one, so what the solver accepts is what the check accepts.
//!
//! Distances and areas do not depend on the frame. What has an axis or coordinates is measured in the frame of the
//! instance that states it ([`zap_model::LayoutConstraint::scope`]), so it means the same in a turned or mirrored copy.

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use zap_base::diag::{Diagnostic, Value};
use zap_base::num::math::{cos, hypot, sin, sqrt};
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2, Vec2};
use zap_model::{
    Arrangement, BoardLayout, Design, LayoutConstraint, LayoutRule, LengthBound, Path, PlaceAnchor,
    PlaceAxis, Purpose, RuleEnd, ZoneShape,
};

use super::apart::in_ring;
use super::footprint::{Footprints, resolve};
use super::zones::contours_of;
use super::{Board, Placements, codes};
use crate::layers::Side;
use crate::poly::Shape;
use crate::sketch::Frame;

#[cfg(test)]
mod tests;

pub mod tracks;

/// What rounding solved positions to the nanometer can move a distance by.
pub const ROUNDING: i64 = 2;
/// How far a point may lie beside a chain that stands for a curve.
const CURVE: f64 = 10_000.0;
/// What rounding may do to places that follow from a step nobody states: it grows with the number of parts.
const FREE_STEP: f64 = 1_000.0;

/// A pad on the board.
#[derive(Clone, Debug)]
pub struct Pad {
    pub part: Path,
    pub pin: Option<Path>,
    /// Its name in the land pattern; empty for what stands in for a pad.
    pub name: String,
    pub center: Point2,
    pub outline: Vec<Point2>,
    /// The box of `outline`.
    low: Point2,
    high: Point2,
}

impl Pad {
    pub fn new(part: Path, pin: Option<Path>, center: Point2, outline: Vec<Point2>) -> Pad {
        let (low, high) = bounds(&outline).unwrap_or((center, center));
        Pad {
            part,
            pin,
            name: String::new(),
            center,
            outline: if outline.is_empty() { vec![center] } else { outline },
            low,
            high,
        }
    }
}

/// A part on the board.
#[derive(Clone, Debug)]
pub struct Lying {
    pub origin: Point2,
    /// The middle of the box of the courtyard, or the origin.
    pub center: Point2,
    pub side: Side,
    pub courtyard: Vec<Point2>,
    pub pads: Vec<Pad>,
}

/// How a relation stands on a board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub holds: bool,
    /// What there is and what is asked for, in words.
    pub said: String,
    /// The distance there is, of a relation about one.
    pub gap: Option<Nm>,
}

fn verdict(holds: bool, said: String) -> Verdict {
    Verdict {
        holds,
        said,
        gap: None,
    }
}

fn bounds(points: &[Point2]) -> Option<(Point2, Point2)> {
    let (x, y) = (points.iter().map(|p| p.x), points.iter().map(|p| p.y));
    Some((
        Point2::new(x.clone().min()?, y.clone().min()?),
        Point2::new(x.max()?, y.max()?),
    ))
}

fn middle(points: &[Point2]) -> Option<Point2> {
    let (lo, hi) = bounds(points)?;
    let half = |a: Nm, b: Nm| Nm(a.0 + (b.0 - a.0) / 2);
    Some(Point2::new(half(lo.x, hi.x), half(lo.y, hi.y)))
}

fn nanometers(value: f64) -> Nm {
    Nm(round_f64_to_i64(value).unwrap_or(i64::MAX))
}

fn length(a: Point2, b: Point2) -> f64 {
    hypot((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64)
}

/// The point of the segment `a b` nearest to `p`, and how far it is.
fn onto(p: Point2, a: Point2, b: Point2) -> (f64, Point2) {
    let (dx, dy) = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
    let long = dx * dx + dy * dy;
    let t = if long > 0.0 {
        (((p.x.0 - a.x.0) as f64 * dx + (p.y.0 - a.y.0) as f64 * dy) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (x, y) = (a.x.0 as f64 + t * dx, a.y.0 as f64 + t * dy);
    let far = hypot(p.x.0 as f64 - x, p.y.0 as f64 - y);
    (far, Point2::new(nanometers(x), nanometers(y)))
}

fn cross(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let side = |p, q, r| Point2::orientation(p, q, r);
    let (s, t) = (side(a, b, c), side(a, b, d));
    let (u, v) = (side(c, d, a), side(c, d, b));
    s.is_ne() && t.is_ne() && s != t && u.is_ne() && v.is_ne() && u != v
}

/// The point a share of the way from `a` to `b`.
pub(super) fn part_way(a: Point2, b: Point2, t: f64) -> Point2 {
    let on = |a: Nm, b: Nm| nanometers(a.0 as f64 + (b.0 - a.0) as f64 * t);
    Point2::new(on(a.x, b.x), on(a.y, b.y))
}

/// Where the way from `a` to `b` enters or leaves the rings, as shares of it, from 0 to 1 with both.
pub(super) fn cuts(a: Point2, b: Point2, rings: &[Vec<Point2>]) -> Vec<f64> {
    let mut out = vec![0.0, 1.0];
    let (dx, dy) = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
    for ring in rings {
        for (p, q) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let (ex, ey) = ((q.x.0 - p.x.0) as f64, (q.y.0 - p.y.0) as f64);
            let across = dx * ey - dy * ex;
            if across.abs() > 0.0 {
                let (px, py) = ((p.x.0 - a.x.0) as f64, (p.y.0 - a.y.0) as f64);
                let (t, u) = ((px * ey - py * ex) / across, (px * dy - py * dx) / across);
                if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                    out.push(t);
                }
            }
        }
    }
    out.sort_by(f64::total_cmp);
    out
}

/// The least distance of two closed chains of points, 0 where they cross, with the points it is between.
pub fn between(a: &[Point2], b: &[Point2]) -> Option<(f64, Point2, Point2)> {
    let edges = |ring: &[Point2]| -> Vec<(Point2, Point2)> {
        let next = ring.iter().cycle().skip(1);
        ring.iter().copied().zip(next.copied()).collect()
    };
    let (ea, eb) = (edges(a), edges(b));
    let mut best: Option<(f64, Point2, Point2)> = None;
    let mut keep = |far: f64, p: Point2, q: Point2| {
        if best.is_none_or(|(least, ..)| far < least) {
            best = Some((far, p, q));
        }
    };
    for (p, q) in &ea {
        for (r, s) in &eb {
            if cross(*p, *q, *r, *s) {
                return Some((0.0, *p, *p));
            }
            let (far, at) = onto(*p, *r, *s);
            keep(far, *p, at);
            let (far, at) = onto(*r, *p, *q);
            keep(far, at, *r);
        }
    }
    best
}

/// [`between`] of two areas: also 0 where one lies in the other.
pub fn apart(a: &[Point2], b: &[Point2]) -> Option<(f64, Point2, Point2)> {
    let within = |p: &[Point2], ring: &[Point2]| p.first().copied().filter(|p| in_ring(*p, ring));
    match within(a, b).or_else(|| within(b, a)) {
        Some(p) => Some((0.0, p, p)),
        None => between(a, b),
    }
}

/// The two pads nearest to each other, on two parts if there are such: the gap, the points it is between, the pads.
///
/// Sorted along x, only pads that could be nearer than the best so far are measured, so two nets with pins all over the
/// board do not cost the product of their pins.
pub fn nearest<'p>(a: &'p [Pad], b: &'p [Pad]) -> Option<(f64, Point2, Point2, &'p Pad, &'p Pad)> {
    let mut sorted: Vec<&Pad> = b.iter().collect();
    sorted.sort_by_key(|p| (p.low.x, p.low.y));
    let widest = b.iter().map(|p| p.high.x.0 - p.low.x.0).max()?;
    let mut best: Option<(f64, Point2, Point2, &Pad, &Pad)> = None;
    for one_part in [false, true] {
        for p in a {
            let reach =
                |best: &Option<(f64, Point2, Point2, &Pad, &Pad)>| best.map_or(f64::INFINITY, |b| b.0);
            let start = sorted.partition_point(|q| q.low.x < p.low.x);
            let (before, after) = sorted.split_at(start);
            let left = before.iter().rev().map(|q| (q, p.low.x.0 - q.low.x.0 - widest));
            let right = after.iter().map(|q| (q, q.low.x.0 - p.high.x.0));
            for side in [
                Box::new(left) as Box<dyn Iterator<Item = (&&Pad, i64)>>,
                Box::new(right),
            ] {
                for (q, least) in side {
                    if least as f64 >= reach(&best) {
                        break;
                    }
                    let up = (q.low.y.0 - p.high.y.0).max(p.low.y.0 - q.high.y.0);
                    if (p.part == q.part) != one_part || up as f64 >= reach(&best) {
                        continue;
                    }
                    if let Some((far, x, y)) = apart(&p.outline, &q.outline)
                        && far < reach(&best)
                    {
                        best = Some((far, x, y, p, q));
                    }
                }
            }
        }
        if best.is_some() {
            break;
        }
    }
    best
}

/// The convex hull, counterclockwise.
pub fn hull(points: &[Point2]) -> Vec<Point2> {
    let mut sorted = points.to_vec();
    sorted.sort();
    sorted.dedup();
    if sorted.len() < 3 {
        return sorted;
    }
    let chain = |points: &mut dyn Iterator<Item = Point2>| {
        let mut out: Vec<Point2> = Vec::new();
        for p in points {
            while let [.., a, b] = out.as_slice()
                && !Point2::orientation(*a, *b, p).is_gt()
            {
                out.pop();
            }
            out.push(p);
        }
        out.pop();
        out
    };
    let mut out = chain(&mut sorted.iter().copied());
    out.extend(chain(&mut sorted.iter().rev().copied()));
    out
}

/// The area of the polygon through `corners`, in square nanometers.
pub fn area(corners: &[Point2]) -> i128 {
    let next = corners.iter().cycle().skip(1);
    let twice: i128 = corners
        .iter()
        .zip(next)
        .map(|(p, q)| i128::from(p.x.0) * i128::from(q.y.0) - i128::from(q.x.0) * i128::from(p.y.0))
        .sum();
    twice.abs() / 2
}

/// Where the parts of an arrangement lie from the first one.
pub fn places(shape: Arrangement, count: usize, step: f64) -> Vec<(f64, f64)> {
    match shape {
        Arrangement::Circle => {
            let turn = 2.0 * core::f64::consts::PI / count.max(1) as f64;
            let half = sin(turn / 2.0);
            let radius = if count > 1 && half > 0.0 {
                step / (2.0 * half)
            } else {
                0.0
            };
            let at = |i: usize| {
                (
                    radius * (cos(turn * i as f64) - 1.0),
                    radius * sin(turn * i as f64),
                )
            };
            (0..count).map(at).collect()
        }
        Arrangement::Grid => {
            let at = |i: usize| {
                let (column, row) = zap_model::grid_cell(i, count);
                (step * column as f64, -step * row as f64)
            };
            (0..count).map(at).collect()
        }
    }
}

// ---- words ------------------------------------------------------------------------------------------------------------

/// `12.5mm`.
pub fn mm(v: Nm) -> String {
    let a = v.0.unsigned_abs();
    let sign = if v.0 < 0 { "-" } else { "" };
    let (int, frac) = (a / 1_000_000, a % 1_000_000);
    if frac == 0 {
        format!("{sign}{int}mm")
    } else {
        format!("{sign}{int}.{}mm", format!("{frac:06}").trim_end_matches('0'))
    }
}

/// Square nanometers as `12.5mm2`.
fn mm2(v: i128) -> String {
    let text = format!("{:.3}", v as f64 * 1e-12);
    format!("{}mm2", text.trim_end_matches('0').trim_end_matches('.'))
}

/// A measured length: the micrometer is as fine as anybody reads.
fn short(v: Nm) -> String {
    let text = format!("{:.3}", v.0 as f64 * 1e-6);
    format!("{}mm", text.trim_end_matches('0').trim_end_matches('.'))
}

pub fn anchor_text(anchor: &PlaceAnchor) -> String {
    match anchor {
        PlaceAnchor::Origin(p) => format!("{p}.origin"),
        PlaceAnchor::Center(p) => p.to_string(),
        PlaceAnchor::Pin { pin, .. } => pin.to_string(),
        PlaceAnchor::Pad { pin, pad, .. } => format!("{pin}#{pad}"),
        PlaceAnchor::Item { track, name, .. } => format!("{track}.{name}"),
        PlaceAnchor::Offset { anchor, by } => {
            let at = format!("({}, {})", mm(by.x), mm(by.y));
            match &**anchor {
                PlaceAnchor::Origin(of) if of.is_root() => at,
                anchor => format!("{} + {at}", anchor_text(anchor)),
            }
        }
    }
}

fn end_text(end: &RuleEnd) -> String {
    match end {
        RuleEnd::Parts { of, .. } => of.to_string(),
        RuleEnd::Pins { of, .. } => of.clone(),
        RuleEnd::Point(anchor) => anchor_text(anchor),
        RuleEnd::Area(_) => "an area".to_owned(),
        RuleEnd::Track(track) => track.to_string(),
    }
}

fn bound_text(bound: LengthBound) -> String {
    match bound {
        LengthBound::Equal(v) => format!("= {}", mm(v)),
        LengthBound::AtMost(v) => format!("<= {}", mm(v)),
        LengthBound::AtLeast(v) => format!(">= {}", mm(v)),
    }
}

fn axis_text(axis: PlaceAxis) -> &'static str {
    match axis {
        PlaceAxis::X => "x",
        PlaceAxis::Y => "y",
    }
}

/// A rule in one line, as the solver names it and as a part of what it hashes.
pub fn rule_text(rule: &LayoutRule) -> String {
    let paths = |parts: &[Path]| -> String {
        let names: Vec<String> = parts.iter().map(Path::to_string).collect();
        names.join(", ")
    };
    let anchors = |of: &[PlaceAnchor]| -> String {
        let names: Vec<String> = of.iter().map(anchor_text).collect();
        names.join(", ")
    };
    match rule {
        LayoutRule::Dist { a, b, axis, bound } => {
            let f = match axis {
                None => "dist",
                Some(PlaceAxis::X) => "dist_x",
                Some(PlaceAxis::Y) => "dist_y",
            };
            format!(
                "{f}({}, {}) {}",
                anchor_text(a),
                anchor_text(b),
                bound_text(*bound)
            )
        }
        LayoutRule::Align { axis, anchors: of } => format!("align_{}({})", axis_text(*axis), anchors(of)),
        LayoutRule::Pattern { parts, step } => {
            if step.1 == Nm::ZERO {
                format!("place [{}] row {}", paths(parts), mm(step.0))
            } else {
                format!("place [{}] column {}", paths(parts), mm(Nm(-step.1.0)))
            }
        }
        LayoutRule::Gap { a, b, bound } => {
            let f = if matches!(bound, LengthBound::AtLeast(_)) {
                "apart"
            } else {
                "near"
            };
            format!("{f}({}, {}) {}", end_text(a), end_text(b), bound_text(*bound))
        }
        LayoutRule::Clearance { a, b, min } => {
            format!("clearance({}, {}) >= {}", end_text(a), end_text(b), mm(*min))
        }
        LayoutRule::Region {
            what,
            area,
            margin,
            outside,
        } => {
            let f = if *outside { "outside" } else { "inside" };
            let corners = contours_of(area).unwrap_or_default().concat();
            let around: Vec<String> = area.follows().iter().map(ToString::to_string).collect();
            let place = bounds(&corners).map_or_else(
                || format!("the area of {}", around.join(", ")),
                |(lo, hi)| format!("({}, {}) to ({}, {})", mm(lo.x), mm(lo.y), mm(hi.x), mm(hi.y)),
            );
            format!("{f}({}, {place}) margin {}", end_text(what), mm(*margin))
        }
        LayoutRule::SameSide { a, b } => format!("same_side({}, {})", end_text(a), end_text(b)),
        LayoutRule::On { point, curve } => {
            let start = curve.first().copied().unwrap_or(Point2::ORIGIN);
            let end = curve.last().copied().unwrap_or(start);
            let at = |p: Point2| format!("({}, {})", mm(p.x), mm(p.y));
            if curve.len() == 1 {
                format!("coincident({}, {})", anchor_text(point), at(start))
            } else {
                format!("on({}, {} to {})", anchor_text(point), at(start), at(end))
            }
        }
        LayoutRule::Symmetric { a, b, about } => format!(
            "symmetric({}, {}) about ({}, {}) to ({}, {})",
            anchor_text(a),
            anchor_text(b),
            mm(about.0.x),
            mm(about.0.y),
            mm(about.1.x),
            mm(about.1.y)
        ),
        LayoutRule::Order {
            axis,
            anchors: of,
            descending,
        } => {
            let way = if *descending { "-" } else { "" };
            format!("order([{}], {way}{})", anchors(of), axis_text(*axis))
        }
        LayoutRule::Distribute { axis, parts } => {
            format!("distribute([{}], {})", paths(parts), axis_text(*axis))
        }
        LayoutRule::Arrange { parts, shape, step } => {
            let shape = match shape {
                Arrangement::Circle => "circle",
                Arrangement::Grid => "grid",
            };
            let step = step.map_or_else(String::new, |s| format!(" {}", mm(s)));
            format!("align([{}], {shape}){step}", paths(parts))
        }
        LayoutRule::Hull { what, max } => format!("compact({}) <= {}", end_text(what), mm2(*max)),
        LayoutRule::Loop { pins, max } => {
            let names: Vec<String> = pins.iter().map(|(_, pin)| pin.to_string()).collect();
            format!("loop({}) <= {}", names.join(", "), mm2(*max))
        }
    }
}

// ---- judging ----------------------------------------------------------------------------------------------------------

/// The parts of a design as placements put them, each looked up once.
#[derive(Debug)]
pub struct Judge<'a> {
    design: &'a Design,
    footprints: &'a Footprints,
    placements: &'a Placements,
    parts: RefCell<BTreeMap<Path, Option<Rc<Lying>>>>,
    /// The net of every connected pin, by its position in the netlist.
    nets: OnceCell<BTreeMap<Path, usize>>,
    /// The board whose tracks relations may name.
    laid: Option<(&'a Board, &'a BoardLayout)>,
}

impl<'a> Judge<'a> {
    pub fn new(design: &'a Design, footprints: &'a Footprints, placements: &'a Placements) -> Judge<'a> {
        Judge {
            design,
            footprints,
            placements,
            parts: RefCell::default(),
            nets: OnceCell::new(),
            laid: None,
        }
    }

    pub fn placements(&self) -> &'a Placements {
        self.placements
    }
    /// Judges what relations say about tracks, too.
    #[must_use]
    pub fn on_board(self, board: &'a Board, layout: &'a BoardLayout) -> Judge<'a> {
        Judge {
            laid: Some((board, layout)),
            ..self
        }
    }

    /// A part on the board; `None` where nothing places it.
    pub fn part(&self, path: &Path) -> Option<Rc<Lying>> {
        if let Some(known) = self.parts.borrow().get(path) {
            return known.clone();
        }
        let found = self.lay(path).map(Rc::new);
        self.parts.borrow_mut().insert(path.clone(), found.clone());
        found
    }

    fn lay(&self, path: &Path) -> Option<Lying> {
        if !self.design.is_on_board(path) {
            return None;
        }
        let world = self.placements.world(path)?;
        let on = |points: &[Point2]| -> Option<Vec<Point2>> {
            points.iter().map(|p| world.frame.apply_point(*p)).collect()
        };
        let made = resolve(self.design, path, self.footprints);
        let origin = world.frame.apply_point(Point2::ORIGIN)?;
        let courtyard = on(&made.footprint.courtyard)?;
        let mut pads = Vec::new();
        for (pad, pin) in made.footprint.pads.iter().zip(&made.pins) {
            let center = world.frame.apply_point(pad.center)?;
            pads.push(Pad {
                name: pad.number.clone(),
                ..Pad::new(path.clone(), pin.clone(), center, on(&pad.copper())?)
            });
        }
        Some(Lying {
            origin,
            center: middle(&courtyard).unwrap_or(origin),
            side: world.side,
            courtyard,
            pads,
        })
    }

    /// The parts at or below an instance that lie on the board.
    pub(super) fn below(&self, path: &Path) -> Vec<Rc<Lying>> {
        let inside = self.design.instances().range(path.clone()..);
        inside
            .take_while(|(p, _)| p.starts_with(path))
            .filter_map(|(p, _)| self.part(p))
            .collect()
    }

    /// Where an anchor lies; the center of a module is that of its parts.
    pub fn point(&self, anchor: &PlaceAnchor) -> Option<Point2> {
        match anchor {
            PlaceAnchor::Pin { part, pin } => {
                let part = self.part(part)?;
                part.pads
                    .iter()
                    .find(|p| p.pin.as_ref() == Some(pin))
                    .map(|p| p.center)
            }
            PlaceAnchor::Pad { .. } => self.pad(anchor).map(|p| p.center),
            PlaceAnchor::Item { track, name, .. } => {
                let (board, layout) = self.laid?;
                let spec = layout.tracks.iter().find(|t| t.path == *track)?;
                let node = spec.nodes.iter().position(|n| n.name == *name)?;
                tracks::node_at(board, spec, node)
            }
            PlaceAnchor::Origin(path) => self.placements.world(path)?.frame.apply_point(Point2::ORIGIN),
            PlaceAnchor::Offset { anchor, by } => {
                let of = anchor.instance();
                let frame = if self.design.is_on_board(of) {
                    self.placements.world(of)?.frame
                } else {
                    self.frame(of)
                };
                let from = match &**anchor {
                    PlaceAnchor::Origin(_) => frame.apply_point(Point2::ORIGIN)?,
                    anchor => self.point(anchor)?,
                };
                from.checked_add(frame.apply_vec(Vec2::new(by.x, by.y))?)
            }
            PlaceAnchor::Center(path) => match self.part(path) {
                Some(part) => Some(part.center),
                None => {
                    let corners: Vec<Point2> = self
                        .below(path)
                        .iter()
                        .flat_map(|p| p.courtyard.clone())
                        .collect();
                    middle(&corners).or_else(|| self.point(&PlaceAnchor::Origin(path.clone())))
                }
            },
        }
    }

    /// The pad an anchor names.
    fn pad(&self, anchor: &PlaceAnchor) -> Option<Pad> {
        let PlaceAnchor::Pad { part, pin, pad } = anchor else {
            return None;
        };
        let part = self.part(part)?;
        let is_it = |p: &&Pad| p.name == *pad && p.pin.as_ref() == Some(pin);
        part.pads.iter().find(is_it).cloned()
    }
    fn parts_of(&self, end: &RuleEnd) -> Vec<Rc<Lying>> {
        end.parts().into_iter().filter_map(|p| self.part(p)).collect()
    }

    /// The pads an end is measured from; those of parts that are not on the board are left out.
    pub fn pads(&self, end: &RuleEnd) -> Vec<Pad> {
        match end {
            RuleEnd::Parts { parts, .. } => {
                let parts = parts.iter().filter_map(|p| self.part(p));
                parts.flat_map(|p| p.pads.clone()).collect()
            }
            RuleEnd::Pins { pins, .. } => {
                let mut out = Vec::new();
                for (part, pin) in pins {
                    let Some(part) = self.part(part) else { continue };
                    out.extend(part.pads.iter().filter(|p| p.pin.as_ref() == Some(pin)).cloned());
                }
                out
            }
            RuleEnd::Point(anchor @ PlaceAnchor::Pad { .. }) => self.pad(anchor).into_iter().collect(),
            RuleEnd::Point(anchor) => {
                let at = self.point(anchor);
                at.map(|at| Pad::new(anchor.instance().clone(), None, at, Vec::new()))
                    .into_iter()
                    .collect()
            }
            RuleEnd::Area(_) => Vec::new(),
            RuleEnd::Track(track) => {
                let board = self.laid.map(|(board, _)| board).into_iter();
                let copper = board.flat_map(|b| tracks::segments(b, track, None));
                copper
                    .map(|s| Pad::new(track.clone(), None, s.a, s.outline()))
                    .collect()
            }
        }
    }

    /// What an end occupies: the courtyards and pads of parts, the pads of pins, an area.
    pub fn bodies(&self, end: &RuleEnd, scope: &Path) -> Vec<Vec<Point2>> {
        if let RuleEnd::Area(area) = end {
            return self.area(area, scope);
        }
        let mut out: Vec<Vec<Point2>> = self.pads(end).into_iter().map(|p| p.outline).collect();
        if let RuleEnd::Parts { .. } = end {
            for part in self.parts_of(end) {
                out.push(if part.courtyard.is_empty() {
                    vec![part.origin]
                } else {
                    part.courtyard.clone()
                });
            }
        }
        out
    }

    /// The frame of the instance a relation is stated in; a module without a pose lies in the frame around it.
    pub fn frame(&self, scope: &Path) -> Frame {
        let segments = scope.segments();
        let around = (1..=segments.len()).rev();
        around
            .map(|end| Path::from_segments(segments[..end].to_vec()))
            .find_map(|path| self.placements.frame(&path))
            .unwrap_or(Frame::IDENTITY)
    }

    /// An area of the instance `scope` on the board, also one that follows from where parts lie.
    pub fn region(&self, area: &ZoneShape, scope: &Path) -> Shape {
        Shape::from_contours(&self.area(area, scope)).unwrap_or_else(|_| Shape::empty())
    }

    fn around(&self, parts: &[Path], margin: Option<Nm>, frame: &Frame) -> Option<Vec<Vec<Point2>>> {
        let lying: Vec<Rc<Lying>> = parts.iter().flat_map(|p| self.below(p)).collect();
        let courtyards = lying.iter().filter(|p| !p.courtyard.is_empty());
        let Some(margin) = margin else {
            let shapes: Vec<Shape> = courtyards
                .filter_map(|p| Shape::from_contours(std::slice::from_ref(&p.courtyard)).ok())
                .collect();
            let all = Shape::union_all(&shapes);
            let rings = all.polygons().iter();
            let rings = rings.flat_map(|p| std::iter::once(p.outer()).chain(p.holes()));
            return Some(rings.map(|r| r.points().to_vec()).collect());
        };
        let inverse = frame.inverse()?;
        let corners = courtyards.flat_map(|p| &p.courtyard);
        let corners: Option<Vec<Point2>> = corners.map(|p| inverse.apply_point(*p)).collect();
        let (lo, hi) = bounds(&corners?)?;
        let lo = Point2::new(lo.x.checked_sub(margin)?, lo.y.checked_sub(margin)?);
        let hi = Point2::new(hi.x.checked_add(margin)?, hi.y.checked_add(margin)?);
        let ring = [lo, Point2::new(hi.x, lo.y), hi, Point2::new(lo.x, hi.y)];
        let ring: Option<Vec<Point2>> = ring.iter().map(|p| frame.apply_point(*p)).collect();
        Some(vec![ring?])
    }

    /// The rings of [`Self::region`].
    pub fn area(&self, area: &ZoneShape, scope: &Path) -> Vec<Vec<Point2>> {
        let frame = self.frame(scope);
        if let ZoneShape::Around { parts, margin } = area {
            return self.around(parts, *margin, &frame).unwrap_or_default();
        }
        let rings = contours_of(area).unwrap_or_default();
        let on = |ring: Vec<Point2>| {
            ring.iter()
                .map(|p| frame.apply_point(*p))
                .collect::<Option<Vec<_>>>()
        };
        rings.into_iter().filter_map(on).collect()
    }

    /// The gap between two ends, and what it is between.
    fn gap(&self, a: &RuleEnd, b: &RuleEnd, scope: &Path) -> Option<(f64, String)> {
        let name = |pad: &Pad| pad.pin.as_ref().unwrap_or(&pad.part).to_string();
        match (a, b) {
            (RuleEnd::Area(area), end) | (end, RuleEnd::Area(area)) => {
                let rings = self.area(area, scope);
                let pads = self.pads(end);
                let own = pads.iter().map(|p| (name(p), p.outline.clone()));
                let other = match end {
                    RuleEnd::Area(area) => self.area(area, scope),
                    _ => Vec::new(),
                };
                let own = own.chain(other.into_iter().map(|r| ("the other".to_owned(), r)));
                let gaps = own.flat_map(|(name, outline)| {
                    let least = rings.iter().filter_map(|r| between(&outline, r)).map(|g| g.0);
                    least
                        .min_by(f64::total_cmp)
                        .map(|far| (far, format!("the edge of the area and {name}")))
                });
                gaps.min_by(|x, y| x.0.total_cmp(&y.0))
            }
            _ => {
                let (a, b) = (self.pads(a), self.pads(b));
                nearest(&a, &b).map(|(far, _, _, p, q)| (far, format!("{} and {}", name(p), name(q))))
            }
        }
    }

    /// The pad of `part` on the net of `to`: the one that comes close when a part goes to a pin.
    pub fn near_pad(&self, part: &Path, to: &PlaceAnchor) -> Option<Point2> {
        let (PlaceAnchor::Pin { pin, .. } | PlaceAnchor::Pad { pin, .. }) = to else {
            return None;
        };
        let net = self.net(pin)?;
        let part = self.part(part)?;
        let on_net = |p: &&Pad| p.pin.as_ref().and_then(|p| self.net(p)) == Some(net);
        part.pads.iter().find(on_net).map(|p| p.center)
    }
    /// The net a pin is on, by its position in the netlist.
    pub fn net(&self, pin: &Path) -> Option<usize> {
        let nets = self.nets.get_or_init(|| {
            let netlist = self.design.netlist();
            let all = netlist.nets().iter().enumerate();
            all.flat_map(|(i, net)| net.pins.iter().map(move |p| (p.clone(), i)))
                .collect()
        });
        nets.get(pin).copied()
    }

    /// How a relation stands. `None` where something it needs is not on the board, which is no finding about it.
    pub fn judge(&self, constraint: &LayoutConstraint) -> Option<Verdict> {
        let scope = &constraint.scope;
        let inward = || self.frame(scope).inverse();
        let along = |p: Point2, axis: PlaceAxis| match axis {
            PlaceAxis::X => p.x.0,
            PlaceAxis::Y => p.y.0,
        };
        let compared = |far: f64, bound: LengthBound, what: &str| -> Verdict {
            let there = nanometers(far);
            let (holds, limit) = match bound {
                LengthBound::Equal(v) => ((there.0 - v.0).abs() <= ROUNDING, format!("{} is", mm(v))),
                LengthBound::AtMost(v) => (there.0 <= v.0 + ROUNDING, format!("at most {} is", mm(v))),
                LengthBound::AtLeast(v) => (there.0 >= v.0 - ROUNDING, format!("at least {} is", mm(v))),
            };
            Verdict {
                holds,
                said: format!("{what} is {}, {limit} asked for", short(there)),
                gap: Some(there),
            }
        };
        Some(match &constraint.rule {
            LayoutRule::Dist { a, b, axis, bound } => {
                let (p, q) = (self.point(a)?, self.point(b)?);
                match axis {
                    None => compared(length(p, q), *bound, "the distance"),
                    Some(axis) => {
                        let inward = inward()?;
                        let (p, q) = (inward.apply_point(p)?, inward.apply_point(q)?);
                        let what = format!("the offset along {}", axis_text(*axis));
                        compared((along(q, *axis) - along(p, *axis)) as f64, *bound, &what)
                    }
                }
            }
            LayoutRule::Gap { a, b, bound } => {
                let (far, ends) = self.gap(a, b, scope)?;
                compared(far, *bound, &format!("the gap between {ends}"))
            }
            LayoutRule::Clearance { a, b, min } => {
                let (a, b) = (self.bodies(a, scope), self.bodies(b, scope));
                let boxed = |rings: &[Vec<Point2>]| -> Vec<(Point2, Point2)> {
                    rings.iter().filter_map(|r| bounds(r)).collect()
                };
                let (in_a, in_b) = (boxed(&a), boxed(&b));
                let mut least: Option<f64> = None;
                for (p, (lo, hi)) in a.iter().zip(&in_a) {
                    for (q, (low, high)) in b.iter().zip(&in_b) {
                        let x = (low.x.0 - hi.x.0).max(lo.x.0 - high.x.0);
                        let y = (low.y.0 - hi.y.0).max(lo.y.0 - high.y.0);
                        if least.is_some_and(|l| x.max(y) as f64 >= l) {
                            continue;
                        }
                        let far = apart(p, q)?.0;
                        least = Some(least.map_or(far, |l| l.min(far)));
                    }
                }
                compared(least?, LengthBound::AtLeast(*min), "the clearance")
            }
            LayoutRule::Region {
                what,
                area,
                margin,
                outside,
            } => {
                let rings = self.area(area, scope);
                let mut least: Option<f64> = None;
                for body in self.bodies(what, scope) {
                    let first = *body.first()?;
                    // Even-odd over all contours, so a hole is outside.
                    let within = rings.iter().filter(|r| in_ring(first, r)).count() % 2 == 1;
                    // Signed: how far the body is on the wrong side counts as less than nothing.
                    let edge = |far: f64, p: &Point2| {
                        let inside = rings.iter().filter(|r| in_ring(*p, r)).count() % 2 == 1;
                        if inside == *outside { -far } else { far }
                    };
                    let touches = rings.iter().filter_map(|r| between(&body, r)).map(|g| g.0);
                    let near = touches.min_by(f64::total_cmp)?;
                    // An area that a body goes around is under it.
                    let covers = rings
                        .iter()
                        .any(|r| r.first().is_some_and(|p| in_ring(*p, &body)));
                    let far = if near > 0.0 {
                        if within == *outside || covers { -near } else { near }
                    } else {
                        // Between its corners a body may go through the area and out again.
                        let sides = body.iter().zip(body.iter().cycle().skip(1));
                        let middles = sides.flat_map(|(p, q)| {
                            let at = cuts(*p, *q, &rings);
                            let middle = |w: &[f64]| part_way(*p, *q, (w[0] + w[1]) / 2.0);
                            at.windows(2).map(middle).collect::<Vec<_>>()
                        });
                        let points = body.iter().copied().chain(middles);
                        let reach = points.filter_map(|p| {
                            let far = rings.iter().filter_map(|r| between(&[p], r)).map(|g| g.0);
                            Some(edge(far.min_by(f64::total_cmp)?, &p))
                        });
                        reach.min_by(f64::total_cmp)?.min(0.0)
                    };
                    least = Some(least.map_or(far, |l| l.min(far)));
                }
                let least = least?;
                let there = nanometers(least);
                let side = if *outside { "outside" } else { "inside" };
                Verdict {
                    holds: there.0 >= margin.0 - ROUNDING,
                    said: if there.0 < -ROUNDING {
                        format!("it reaches {} beyond the edge of the area", short(Nm(-there.0)))
                    } else {
                        format!(
                            "it is {} {side} the edge, {} is asked for",
                            short(there),
                            mm(*margin)
                        )
                    },
                    gap: Some(there),
                }
            }
            LayoutRule::SameSide { a, b } => {
                let sides =
                    |end| -> Vec<bool> { self.parts_of(end).iter().map(|p| p.side.is_bottom()).collect() };
                let (a, b) = (sides(a), sides(b));
                let first = *a.first()?;
                b.first()?;
                let holds = a.iter().chain(&b).all(|s| *s == first);
                verdict(holds, "there are parts on both sides of the board".to_owned())
            }
            LayoutRule::Align { axis, anchors } => {
                let inward = inward()?;
                let mut at = Vec::new();
                for anchor in anchors {
                    at.push(along(inward.apply_point(self.point(anchor)?)?, *axis));
                }
                let off = at.iter().max()? - at.iter().min()?;
                Verdict {
                    holds: off <= ROUNDING,
                    said: format!("they lie up to {} beside one line", short(Nm(off))),
                    gap: Some(Nm(off)),
                }
            }
            LayoutRule::Order {
                axis,
                anchors,
                descending,
            } => {
                let inward = inward()?;
                let mut at = Vec::new();
                for anchor in anchors {
                    let v = along(inward.apply_point(self.point(anchor)?)?, *axis);
                    at.push(if *descending { -v } else { v });
                }
                let wrong = at.windows(2).position(|w| w[1] < w[0] - ROUNDING);
                let names = wrong.and_then(|i| Some((anchors.get(i)?, anchors.get(i + 1)?)));
                let said = names.map_or_else(String::new, |(a, b)| {
                    format!("{} lies before {}", anchor_text(b), anchor_text(a))
                });
                verdict(wrong.is_none(), said)
            }
            LayoutRule::Distribute { axis, parts } => {
                let inward = inward()?;
                let mut spans = Vec::new();
                for part in parts {
                    spans.push(self.extent(part, &inward, *axis)?);
                }
                spans.sort_by_key(|(lo, hi)| lo + hi);
                let gaps: Vec<i64> = spans.windows(2).map(|w| w[1].0 - w[0].1).collect();
                let (least, most) = (gaps.iter().min()?, gaps.iter().max()?);
                verdict(
                    most - least <= 2 * ROUNDING,
                    format!(
                        "the gaps are between {} and {}",
                        short(Nm(*least)),
                        short(Nm(*most))
                    ),
                )
            }
            LayoutRule::Pattern { parts, step } => {
                let step = (step.0.0 as f64, step.1.0 as f64);
                let at = |i: usize| (step.0 * i as f64, step.1 * i as f64);
                let places: Vec<(f64, f64)> = (0..parts.len()).map(at).collect();
                self.at_places(parts, &places, scope, 0.0)?
            }
            LayoutRule::Arrange { parts, shape, step } => {
                let (step, slack) = match step {
                    Some(step) => (step.0 as f64, 0.0),
                    None => {
                        let origin = |i: usize| self.point(&PlaceAnchor::Origin(parts.get(i)?.clone()));
                        (length(origin(0)?, origin(1)?), FREE_STEP)
                    }
                };
                self.at_places(parts, &places(*shape, parts.len(), step), scope, slack)?
            }
            LayoutRule::On { point, curve } => {
                let frame = self.frame(scope);
                let p = self.point(point)?;
                let curve: Option<Vec<Point2>> = curve.iter().map(|q| frame.apply_point(*q)).collect();
                let curve = curve?;
                let far = match curve.as_slice() {
                    [] => return None,
                    [one] => length(p, *one),
                    many => {
                        let far = many.windows(2).map(|w| onto(p, w[0], w[1]).0);
                        far.min_by(f64::total_cmp)?
                    }
                };
                let slack = if curve.len() > 2 { CURVE } else { ROUNDING as f64 };
                let there = nanometers(far);
                Verdict {
                    holds: far <= slack,
                    said: format!("it lies {} beside it", short(there)),
                    gap: Some(there),
                }
            }
            LayoutRule::Symmetric { a, b, about } => {
                let inward = inward()?;
                let (a, b) = (
                    inward.apply_point(self.point(a)?)?,
                    inward.apply_point(self.point(b)?)?,
                );
                let image = mirrored(a, *about)?;
                let off = length(image, b);
                Verdict {
                    holds: off <= (2 * ROUNDING) as f64,
                    said: format!("the mirror image lies {} beside it", short(nanometers(off))),
                    gap: Some(nanometers(off)),
                }
            }
            LayoutRule::Hull { what, max } => {
                let corners = self
                    .parts_of(what)
                    .iter()
                    .flat_map(|p| p.courtyard.clone())
                    .collect::<Vec<_>>();
                if corners.is_empty() {
                    return None;
                }
                of_area(area(&hull(&corners)), *max)
            }
            LayoutRule::Loop { pins, max } => {
                let corner = |(part, pin): &(Path, Path)| {
                    self.point(&PlaceAnchor::Pin {
                        part: part.clone(),
                        pin: pin.clone(),
                    })
                };
                let corners: Option<Vec<Point2>> = pins.iter().map(corner).collect();
                of_area(area(&corners?), *max)
            }
        })
    }

    /// From where to where the courtyard of a part reaches along an axis of a frame.
    pub fn extent(&self, path: &Path, inward: &Frame, axis: PlaceAxis) -> Option<(i64, i64)> {
        let parts = match self.part(path) {
            Some(part) => vec![part],
            None => self.below(path),
        };
        let corners = parts.iter().flat_map(|part| {
            if part.courtyard.is_empty() {
                vec![part.origin]
            } else {
                part.courtyard.clone()
            }
        });
        let corners: Option<Vec<Point2>> = corners.map(|p| inward.apply_point(p)).collect();
        let (lo, hi) = bounds(&corners?)?;
        Some(match axis {
            PlaceAxis::X => (lo.x.0, hi.x.0),
            PlaceAxis::Y => (lo.y.0, hi.y.0),
        })
    }

    /// Whether the origins of `parts` lie at `places`, seen from the first.
    fn at_places(&self, parts: &[Path], places: &[(f64, f64)], scope: &Path, slack: f64) -> Option<Verdict> {
        let inward = self.frame(scope).inverse()?;
        let mut origins = Vec::new();
        for part in parts {
            origins.push(inward.apply_point(self.point(&PlaceAnchor::Origin(part.clone()))?)?);
        }
        let first = *origins.first()?;
        let mut worst: Option<(f64, &Path)> = None;
        for ((at, part), (x, y)) in origins.iter().zip(parts).zip(places) {
            let off = hypot((at.x.0 - first.x.0) as f64 - x, (at.y.0 - first.y.0) as f64 - y);
            if worst.is_none_or(|(most, _)| off > most) {
                worst = Some((off, part));
            }
        }
        let (off, part) = worst?;
        // Each place is the end of a chain of rounded steps.
        let slack = slack.max((ROUNDING * parts.len() as i64) as f64);
        Some(Verdict {
            holds: off <= slack,
            said: format!("{part} lies {} beside its place", short(nanometers(off))),
            gap: Some(nanometers(off)),
        })
    }
}

fn of_area(there: i128, most: i128) -> Verdict {
    // Rounding the corners moves the area by their distance times the size of the polygon.
    let slack = sqrt(most as f64) * 4.0 * ROUNDING as f64;
    verdict(
        there as f64 <= most as f64 + slack,
        format!("the area is {}, at most {} is asked for", mm2(there), mm2(most)),
    )
}

/// The mirror image of a point about the line through two others.
pub fn mirrored(p: Point2, (a, b): (Point2, Point2)) -> Option<Point2> {
    let (dx, dy) = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
    let long = dx * dx + dy * dy;
    if long <= 0.0 {
        return None;
    }
    let (px, py) = ((p.x.0 - a.x.0) as f64, (p.y.0 - a.y.0) as f64);
    let t = (px * dx + py * dy) / long;
    let by = |v: f64| round_f64_to_i64(v).map(Nm);
    let to_line = Vec2::new(by(2.0 * (t * dx - px))?, by(2.0 * (t * dy - py))?);
    p.checked_add(to_line)
}

// ---- the check --------------------------------------------------------------------------------------------------------

/// Which relations are asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    /// Those between parts whose places are all stated: they need no solver.
    Stated,
    /// The others.
    Solved,
}

/// Whether the design states where `path` lies. A module lies where its parts do; a place in its layout needs none of
/// them.
pub(super) fn is_known(design: &Design, path: &Path, stated: &Placements) -> bool {
    if design.is_on_board(path) {
        return stated.world(path).is_some();
    }
    path.is_root() || {
        let inside = design.instances().range(path.clone()..);
        let inside = inside.take_while(|(p, _)| p.starts_with(path)).map(|(p, _)| p);
        inside
            .filter(|p| design.is_on_board(p))
            .all(|p| stated.world(p).is_some())
    }
}

fn is_about(design: &Design, rule: &LayoutRule, about: About, stated: &Placements) -> bool {
    let known = rule.involved().into_iter().all(|p| is_known(design, p, stated));
    known == (about == About::Stated)
}

fn is_all_stated(design: &Design, stated: &Placements) -> bool {
    let mut parts = design.instances().keys().filter(|p| design.is_on_board(p));
    parts.all(|p| stated.world(p).is_some())
}

/// Whether there is a relation or a room about parts of which a solver places one.
pub fn needs_solver(design: &Design, layout: &BoardLayout, stated: &Placements) -> bool {
    let implied = layout.implied.iter().map(|(c, _)| c);
    let mut all = layout.constraints.iter().chain(implied);
    all.any(|c| is_about(design, &c.rule, About::Solved, stated))
        || !layout.rooms.is_empty() && !is_all_stated(design, stated)
}

/// `layout.relation` for every hard part that `placements` violate: at the relation, or at the purpose that implies it.
/// `stated` are the places the design states itself.
pub fn findings(
    design: &Design,
    layout: &BoardLayout,
    purposes: &[Purpose],
    (placements, footprints): (&Placements, &Footprints),
    stated: &Placements,
    about: About,
) -> Vec<Diagnostic> {
    let judge = Judge::new(design, footprints, placements);
    let own = layout.constraints.iter().map(|c| (c, None));
    let implied = layout.implied.iter().map(|(c, p)| (c, purposes.get(*p)));
    let mut out = Vec::new();
    for (constraint, purpose) in own.chain(implied) {
        if !is_about(design, &constraint.rule, about, stated) {
            continue;
        }
        let Some(found) = judge.judge(constraint).filter(|v| !v.holds) else {
            continue;
        };
        let text = rule_text(&constraint.rule);
        let what = match purpose {
            Some(p) => format!("`{text}` of `{}`", p.text()),
            None => format!("`{text}`"),
        };
        let mut d = Diagnostic::error(
            codes::RELATION,
            purpose.map_or(constraint.span, |p| p.span),
            format!("{what} does not hold: {}", found.said),
        );
        if purpose.is_some_and(|p| p.span != constraint.span) {
            d = d.with_label(constraint.span, "the bound comes from the meaning of the purpose");
        }
        if let Some(gap) = found.gap {
            d = d.with_arg("gap", Value::float(gap.0 as f64 * 1e-6));
        }
        if !constraint.scope.is_root() {
            d = d.with_path(constraint.scope.to_string());
        }
        out.push(d);
    }
    out
}
