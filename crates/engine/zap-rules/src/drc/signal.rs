//! The geometry of the signal rules (spec section 12.8): how far signals run, which lines their copper makes, and where
//! those lose their reference plane. Which nets are fast, which limits hold and what a place means is said in Zap
//! (`std/layout/signal.zap`).
//!
//! Every question looks at the copper near a track only: segments through a [`Grid`], planes through the bands of a
//! [`cover::Cover`]. So the time grows with the board, not with its square.

mod cover;
mod net;

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2, math};
use zap_geom::board::copper::CopperSource;
use zap_geom::board::joins::Terminal;
use zap_geom::board::measure::{Owner, Spot};
use zap_geom::board::signal::{
    Course, CrossSection, LineValues, Lines, Nearness, Nets, Run, SignalMeasure, Signals, Spread, Stretch,
};
use zap_geom::layers::LayerKind;
use zap_geom::poly::{Rect, Shape};
use zap_geom::stack::BoardStack;
use zap_model::{NodePos, Path, PlaceAnchor, ZoneLayer};

use self::cover::Planes;
use self::net::{NetGraph, Walk, Way};
use super::elements::Copper;
use super::index::{Grid, grow, touch};
use super::measure::{CELL, Laid, item, narrow_copper, spot, union_box};

/// In metres per second.
const SPEED_OF_LIGHT: f64 = 299_792_458.0;
/// Where the permittivity of the laminates is taken.
const FREQUENCY: f64 = 1e9;
/// Of a laminate nobody knows: FR4.
const USUAL_ER: f64 = 4.3;
/// The halves of a pair are one line up to this many widths apart; beyond, they are two within a percent.
const COUPLED: f64 = 4.0;
/// Gaps of a pair are told apart in these steps, half a percent of the impedance: each asks for a field solution.
const GAP_STEP: i64 = 5_000;
/// Segments run side by side up to the sine of ten degrees.
const PARALLEL: f64 = 0.174;
/// What an antipad beside a track takes out of the margin is no gap in the plane.
const GRAZE: Nm = Nm(2_000_000);
/// How far the hole in a plane may reach beyond the via of the signal itself.
const ANTIPAD: Nm = Nm(500_000);
/// The capacitance of the pads can make a barrel this much slower than its laminate says.
const SLOW_BARREL: f64 = 1.5;
/// Shorter pieces are rounding.
const GRAIN: f64 = 1_000.0;

/// A straight piece of a track.
#[derive(Debug)]
struct Segment {
    /// By position in [`Elements::copper`].
    copper: usize,
    a: Point2,
    b: Point2,
    layer: usize,
    width: Nm,
}

impl Segment {
    fn length(&self) -> f64 {
        distance(self.a, self.b)
    }
}

#[derive(Debug)]
struct Segments {
    all: Vec<Segment>,
    /// With the width of the track.
    boxes: Vec<Rect>,
    grid: Grid,
    by_net: BTreeMap<String, Vec<usize>>,
    /// The first segment of each track.
    first: BTreeMap<usize, usize>,
}

/// What the answers share, each made when the first question needs it.
#[derive(Default)]
pub(super) struct Known {
    segments: OnceCell<Segments>,
    by_net: OnceCell<BTreeMap<String, Vec<usize>>>,
    stack: OnceCell<BoardStack>,
    planes: RefCell<Option<(Nets, Rc<Planes>)>>,
    graphs: RefCell<BTreeMap<String, Rc<NetGraph>>>,
}

/// A piece of a segment with one cross-section, as fractions of it.
struct Part {
    from: f64,
    to: f64,
    gap: Option<Nm>,
    planes: Vec<usize>,
    values: Option<LineValues>,
}

fn distance(a: Point2, b: Point2) -> f64 {
    math::hypot((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64)
}

fn rounded(x: f64) -> i64 {
    round_f64_to_i64(x).unwrap_or(i64::MAX)
}

/// The point at the fraction `t` of the segment `a b`.
fn along(a: Point2, b: Point2, t: f64) -> Point2 {
    let at = |v: Nm, w: Nm| Nm(v.0.saturating_add(rounded((w.0 - v.0) as f64 * t)));
    Point2::new(at(a.x, b.x), at(a.y, b.y))
}

/// The segment moved to its left.
fn aside(a: Point2, b: Point2, by: f64) -> (Point2, Point2) {
    let length = distance(a, b);
    if length < 1.0 {
        return (a, b);
    }
    let (x, y) = ((b.x.0 - a.x.0) as f64 / length, (b.y.0 - a.y.0) as f64 / length);
    let to = |p: Point2| Point2::new(Nm(p.x.0 + rounded(-y * by)), Nm(p.y.0 + rounded(x * by)));
    (to(a), to(b))
}

fn middle(r: &Rect) -> Point2 {
    r.min.midpoint(r.max)
}

fn box_of(a: Point2, b: Point2) -> Rect {
    Rect {
        min: Point2::new(a.x.min(b.x), a.y.min(b.y)),
        max: Point2::new(a.x.max(b.x), a.y.max(b.y)),
    }
}

/// Where `t` runs beside `s`: the piece of `s` as fractions, and the distance of the centre lines.
fn beside(s: (Point2, Point2), t: (Point2, Point2)) -> Option<(f64, f64, f64)> {
    let vector = |p: Point2, q: Point2| ((q.x.0 - p.x.0) as f64, (q.y.0 - p.y.0) as f64);
    let (d, e) = (vector(s.0, s.1), vector(t.0, t.1));
    let (long, other) = (math::hypot(d.0, d.1), math::hypot(e.0, e.1));
    if long < 1.0 || other < 1.0 {
        return None;
    }
    let u = (d.0 / long, d.1 / long);
    if (u.0 * e.1 - u.1 * e.0).abs() > PARALLEL * other {
        return None;
    }
    let place = |p: Point2| {
        let v = vector(s.0, p);
        (v.0 * u.0 + v.1 * u.1, u.0 * v.1 - u.1 * v.0)
    };
    let (p, q) = (place(t.0), place(t.1));
    let (from, to) = (p.0.min(q.0).max(0.0), p.0.max(q.0).min(long));
    if to - from < GRAIN {
        return None;
    }
    let share = ((from + to) / 2.0 - p.0) / (q.0 - p.0);
    let apart = (p.1 + share * (q.1 - p.1)).abs();
    Some((from / long, to / long, apart))
}

/// What two sorted lists of intervals have in common.
fn common(a: &[(f64, f64)], b: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        let (from, to) = (x.0.max(y.0), x.1.min(y.1));
        if to > from {
            out.push((from, to));
        }
        if x.1 < y.1 {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// A stretch of a net without a plane.
struct Gap {
    /// The pieces of plane at its ends, by plane.
    sides: BTreeSet<(usize, usize)>,
    spot: Spot,
    /// The gap that this one is a part of.
    into: Option<usize>,
}

impl Gap {
    fn finish(self) -> Option<Spot> {
        let mut pieces: BTreeMap<usize, usize> = BTreeMap::new();
        self.sides
            .iter()
            .for_each(|(k, _)| *pieces.entry(*k).or_default() += 1);
        self.into.is_none().then(|| Spot {
            count: pieces.into_values().max().unwrap_or(0),
            ..self.spot
        })
    }
}

/// Makes one gap of two and says which it is.
fn join(all: &mut [Gap], a: usize, b: usize) -> usize {
    let whole = |mut at: usize| {
        while let Some(next) = all[at].into {
            at = next;
        }
        at
    };
    let (a, b) = (whole(a), whole(b));
    let (first, second) = (a.min(b), a.max(b));
    if first == second {
        return first;
    }
    all[second].into = Some(first);
    let sides = std::mem::take(&mut all[second].sides);
    let (at, size) = (all[second].spot.at, all[second].spot.size);
    let gap = &mut all[first];
    gap.sides.extend(sides);
    gap.spot.size.0 += size.0;
    gap.spot.at = match (gap.spot.at, at) {
        (Some(a), Some(b)) => Some(union_box(&a, &b)),
        (a, b) => a.or(b),
    };
    first
}

/// Intervals as a sorted list without overlaps.
fn merged(mut all: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (from, to) in all {
        match out.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

fn without(all: Vec<(f64, f64)>, hole: (f64, f64)) -> Vec<(f64, f64)> {
    let pieces = all
        .into_iter()
        .flat_map(|(from, to)| [(from, to.min(hole.0)), (from.max(hole.1), to)]);
    pieces.filter(|(from, to)| to > from).collect()
}

/// The part of the segment `a b` within `radius` of `c`.
fn within(a: Point2, b: Point2, c: Point2, radius: f64) -> Option<(f64, f64)> {
    let d = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
    let f = ((a.x.0 - c.x.0) as f64, (a.y.0 - c.y.0) as f64);
    let square = d.0 * d.0 + d.1 * d.1;
    if square < 1.0 {
        return None;
    }
    let half = (f.0 * d.0 + f.1 * d.1) / square;
    let root = half * half - (f.0 * f.0 + f.1 * f.1 - radius * radius) / square;
    (root > 0.0).then(|| (-half - math::sqrt(root), -half + math::sqrt(root)))
}

fn delay(per_metre: Spread, length: f64) -> Spread {
    per_metre.scaled(length * 1e-9)
}

impl Laid<'_> {
    fn segments(&self) -> &Segments {
        self.signal.segments.get_or_init(|| {
            let (mut all, mut boxes) = (Vec::new(), Vec::new());
            let mut by_net: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            let mut first = BTreeMap::new();
            for (copper, c) in self.elements().copper.iter().enumerate() {
                let (Some((width, points)), Some(&layer)) = (&c.track, c.layers.first()) else {
                    continue;
                };
                first.insert(copper, all.len());
                for w in points.windows(2) {
                    if let Some(net) = &c.net {
                        by_net.entry(net.clone()).or_default().push(all.len());
                    }
                    boxes.push(grow(&box_of(w[0], w[1]), Nm(width.0 / 2)));
                    all.push(Segment {
                        copper,
                        a: w[0],
                        b: w[1],
                        layer,
                        width: *width,
                    });
                }
            }
            let grid = Grid::new(&boxes, Nm::ZERO, CELL);
            Segments {
                all,
                boxes,
                grid,
                by_net,
                first,
            }
        })
    }

    /// The segments of the tracks of a net.
    fn of_net(&self, net: &str) -> impl Iterator<Item = (usize, &Segment)> {
        let segments = self.segments();
        let of = segments.by_net.get(net).into_iter().flatten();
        of.map(|i| (*i, &segments.all[*i]))
    }

    fn net_of(&self, s: &Segment) -> Option<&String> {
        self.elements().copper[s.copper].net.as_ref()
    }

    /// The copper of each net.
    pub(super) fn copper_of(&self, net: &str) -> &[usize] {
        let all = self.signal.by_net.get_or_init(|| {
            let mut out: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for (i, c) in self.elements().copper.iter().enumerate() {
                if let Some(net) = &c.net {
                    out.entry(net.clone()).or_default().push(i);
                }
            }
            out
        });
        all.get(net).map_or(&[], Vec::as_slice)
    }

    fn stack(&self) -> &BoardStack {
        self.signal.stack.get_or_init(|| self.board.stack())
    }

    fn planes(&self, references: &Nets) -> Rc<Planes> {
        if let Some((of, planes)) = &*self.signal.planes.borrow()
            && of == references
        {
            return Rc::clone(planes);
        }
        let areas = references.iter().flat_map(|net| {
            let of = self.copper_of(net).iter().map(|i| &self.elements().copper[*i]);
            let areas = of.filter(|c| matches!(c.owner, Owner::Copper { track: false, .. }));
            areas.filter_map(move |c| Some((*c.layers.first()?, net.as_str(), &c.shape)))
        });
        let planes = Rc::new(Planes::new(self.board.stackup.copper(), areas));
        *self.signal.planes.borrow_mut() = Some((references.clone(), Rc::clone(&planes)));
        planes
    }

    fn graph(&self, net: &str) -> Rc<NetGraph> {
        if let Some(known) = self.signal.graphs.borrow().get(net) {
            return Rc::clone(known);
        }
        let barrel = |a, b| self.barrel(a, b).0;
        let graph = Rc::new(NetGraph::new(self.elements(), self.copper_of(net), barrel));
        let mut graphs = self.signal.graphs.borrow_mut();
        graphs.insert(net.to_owned(), Rc::clone(&graph));
        graph
    }

    /// The permittivity of a layer of the board's first stackup.
    fn er(&self, layer: usize) -> f64 {
        let root = self.stack().regions.first();
        let sheet = root.and_then(|r| r.stack.sheet(layer));
        sheet
            .and_then(|s| s.material.er_at(FREQUENCY))
            .unwrap_or(USUAL_ER)
    }

    /// The barrel of a hole from the middle of one copper layer to that of another: its length and delay.
    pub(super) fn barrel(&self, a: usize, b: usize) -> (Nm, Spread) {
        let (a, b) = (a.min(b), a.max(b));
        let (mut length, mut seconds) = (0.0, 0.0);
        let mut er = USUAL_ER;
        for (i, layer) in self.board.stackup.layers().iter().enumerate().take(b + 1).skip(a) {
            let share = if i == a || i == b { 0.5 } else { 1.0 };
            if layer.kind == LayerKind::Dielectric {
                er = self.er(i);
            }
            let thickness = layer.thickness.0 as f64 * share;
            length += thickness;
            seconds += thickness * 1e-9 * math::sqrt(er) / SPEED_OF_LIGHT;
        }
        let delay = Spread {
            nominal: seconds,
            low: seconds,
            high: seconds * SLOW_BARREL,
        };
        (Nm(rounded(length)), delay)
    }

    /// The delay per metre of a trace whose field nobody can solve, as it has no plane: between that of a line half in
    /// air and one all in laminate.
    fn guessed(&self, layer: usize) -> Spread {
        let layers = self.board.stackup.layers().iter().enumerate();
        let laminate = layers.filter(|(_, l)| l.kind == LayerKind::Dielectric);
        let near = laminate.min_by_key(|(i, _)| i.abs_diff(layer));
        let er = near.map_or(USUAL_ER, |(i, _)| self.er(i));
        let low = math::sqrt((1.0 + er) / 2.0) / SPEED_OF_LIGHT;
        let high = math::sqrt(er) / SPEED_OF_LIGHT;
        Spread {
            nominal: (low + high) / 2.0,
            low,
            high,
        }
    }

    /// What a cross-section in the layers of the board is worth in the stackup at a point.
    fn values(&self, at: Point2, section: &CrossSection) -> Option<LineValues> {
        let model = self.lines?;
        let stack = self.stack();
        let region = match stack.regions.len() {
            0 => return None,
            1 => 0,
            _ => stack.region_at(at)?,
        };
        let here = &stack.regions[region].stack;
        let copper = here.stackup().copper();
        let layer = |l: usize| {
            let position = self.board.stackup.copper_position(l)?;
            copper.get(stack.region_layer(region, position)?).copied()
        };
        let section = CrossSection {
            signal: layer(section.signal)?,
            planes: section.planes.iter().filter_map(|p| layer(*p)).collect(),
            ..section.clone()
        };
        model.values(here, &section)
    }

    /// The cross-sections along a segment.
    fn parts(&self, i: usize, lines: &Lines) -> Vec<Part> {
        let segments = self.segments();
        let s = &segments.all[i];
        let long = s.length();
        if long < 1.0 {
            return Vec::new();
        }
        let partner = self.net_of(s).and_then(|n| lines.partners.get(n));
        let mut near = Vec::new();
        if partner.is_some() {
            let reach = Nm(rounded(s.width.0 as f64 * COUPLED));
            for j in segments.grid.near(&grow(&segments.boxes[i], reach)) {
                let t = &segments.all[j];
                if t.layer != s.layer || self.net_of(t) != partner {
                    continue;
                }
                let Some((from, to, apart)) = beside((s.a, s.b), (t.a, t.b)) else {
                    continue;
                };
                let gap = apart - (s.width.0 + t.width.0) as f64 / 2.0;
                if gap > 0.0 && gap <= reach.0 as f64 {
                    let steps = rounded(gap / GAP_STEP as f64).max(1);
                    near.push((from, to, Nm(steps * GAP_STEP)));
                }
            }
        }
        let mut cuts = vec![0.0, 1.0];
        cuts.extend(near.iter().flat_map(|(from, to, _)| [*from, *to]));
        let planes = self.planes(&lines.references);
        // A line changes where a plane begins or ends, not only where its neighbour does.
        for cover in planes.layers.values() {
            cuts.extend(cover.open(s.a, s.b).into_iter().flat_map(|(from, to)| [from, to]));
        }
        cuts.sort_by(f64::total_cmp);
        let mut out: Vec<Part> = Vec::new();
        for pair in cuts.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            if (to - from) * long < GRAIN && long > GRAIN {
                continue;
            }
            let mid = (from + to) / 2.0;
            let over = near.iter().filter(|(a, b, _)| *a <= mid && mid <= *b);
            let gap = over.map(|(.., gap)| *gap).min();
            let at = along(s.a, s.b, mid);
            let planes = planes.at(s.layer, at);
            if let Some(last) = out.last_mut().filter(|l| l.gap == gap && l.planes == planes) {
                last.to = to;
                continue;
            }
            let section = CrossSection {
                signal: s.layer,
                width: s.width,
                gap,
                planes: planes.clone(),
            };
            let mut values = self.values(at, &section).filter(|_| !planes.is_empty());
            if let (Some(v), Some(_), None) = (&mut values, partner, gap) {
                // Two lines that do not see each other.
                v.impedance = v.impedance.scaled(2.0);
            }
            out.push(Part {
                from,
                to,
                gap,
                planes,
                values,
            });
        }
        out
    }

    /// The delay of a piece of a segment.
    fn delay(&self, i: usize, (from, to): (f64, f64), lines: &Lines) -> Spread {
        let s = &self.segments().all[i];
        let (low, high) = (from.min(to), from.max(to));
        let mut out = Spread::ZERO;
        for part in self.parts(i, lines) {
            let share = part.to.min(high) - part.from.max(low);
            if share > 0.0 {
                let per_metre = part.values.map_or_else(|| self.guessed(s.layer), |v| v.delay);
                out = out.plus(delay(per_metre, share * s.length()));
            }
        }
        out
    }

    fn add_walk(&self, walk: &Walk, lines: &Lines, out: &mut Run) {
        let segments = self.segments();
        out.length.0 = out.length.0.saturating_add(walk.length);
        out.vias += walk.vias(self.elements());
        for way in &walk.ways {
            let (more, at) = match *way {
                Way::Joint => continue,
                Way::Barrel { copper, from, to } => {
                    (self.barrel(from, to).1, self.elements().copper[copper].bbox)
                }
                Way::Track {
                    copper,
                    segment,
                    from,
                    to,
                } => {
                    let Some(first) = segments.first.get(&copper) else {
                        continue;
                    };
                    let i = first + segment;
                    (self.delay(i, (from, to), lines), segments.boxes[i])
                }
            };
            out.delay = out.delay.plus(more);
            out.at = Some(out.at.map_or(at, |b| union_box(&b, &at)));
        }
    }

    /// The layers on which tracks of its net meet a via.
    fn layers_at(&self, via: &Copper) -> BTreeSet<usize> {
        let segments = self.segments();
        let (at, radius) = (
            middle(&via.bbox),
            (via.bbox.max.x.0 - via.bbox.min.x.0) as f64 / 2.0,
        );
        let near = segments.grid.near(&via.bbox).into_iter();
        let near = near.map(|j| &segments.all[j]).filter(|s| {
            let reach = radius + s.width.0 as f64 / 2.0;
            self.net_of(s) == via.net.as_ref()
                && via.layers.contains(&s.layer)
                && (within(s.a, s.b, at, reach).is_some_and(|(from, to)| from <= 1.0 && to >= 0.0))
        });
        near.map(|s| s.layer).collect()
    }

    /// The copper that one `track` laid.
    fn of_track(&self, track: usize, lines: &Lines) -> Run {
        let segments = self.segments();
        let mut out = Run::default();
        let laid = |c: &Copper| {
            item(self.board, &c.owner, c.net.as_ref()).source == Some(CopperSource::Track(track))
        };
        for (i, c) in self.elements().copper.iter().enumerate().filter(|(_, c)| laid(c)) {
            let mut length = 0.0;
            if let Some((_, points)) = &c.track {
                let first = segments.first.get(&i).copied().unwrap_or(0);
                let own = segments.all.iter().enumerate().skip(first);
                for (k, segment) in own.take(points.len().saturating_sub(1)) {
                    length += segment.length();
                    out.delay = out.delay.plus(self.delay(k, (0.0, 1.0), lines));
                }
            } else if matches!(c.owner, Owner::Via { .. }) {
                out.vias += 1;
                let used = self.layers_at(c);
                if let (Some(a), Some(b)) = (used.first(), used.last()) {
                    let (barrel, slow) = self.barrel(*a, *b);
                    length = if a == b { 0.0 } else { barrel.0 as f64 };
                    out.delay = if a == b { out.delay } else { out.delay.plus(slow) };
                }
            }
            out.length.0 = out.length.0.saturating_add(rounded(length));
            out.whole = true;
            out.at = Some(out.at.map_or(c.bbox, |b| union_box(&b, &c.bbox)));
        }
        out
    }

    /// Where an anchor of a track's node lies; `None` for one without copper or origin to hold on to.
    fn anchor(&self, anchor: &PlaceAnchor) -> Option<Point2> {
        let frame = self.board.placements.world(anchor.instance())?.frame;
        match anchor {
            PlaceAnchor::Pin { pin, .. } => {
                let pad = self
                    .elements()
                    .copper
                    .iter()
                    .find(|c| c.pin.as_ref() == Some(pin))?;
                Some(middle(&pad.bbox))
            }
            PlaceAnchor::Origin(_) => frame.apply_point(Point2::ORIGIN),
            // No end of a track is one pad of several yet.
            PlaceAnchor::Center(_) | PlaceAnchor::Pad { .. } | PlaceAnchor::Item { .. } => None,
            PlaceAnchor::Offset { anchor, by } => {
                let by = frame.apply_vec(zap_base::num::Vec2::new(by.x, by.y))?;
                self.anchor(anchor)?.checked_add(by)
            }
        }
    }

    /// The copper of a track between two of its nodes.
    fn of_nodes(&self, track: usize, (from, to): (usize, usize), lines: &Lines) -> Run {
        let e = self.elements();
        let mut out = Run::default();
        let Some(spec) = self.layout.tracks.get(track) else {
            return out;
        };
        let laid = |c: &Copper| {
            c.pin.is_none()
                && item(self.board, &c.owner, c.net.as_ref()).source == Some(CopperSource::Track(track))
        };
        let of: Vec<usize> = (0..e.copper.len()).filter(|i| laid(&e.copper[*i])).collect();
        // The nodes that the router places, and those a corner is cut at, lie where the copper runs.
        let laid = |node: usize| zap_geom::board::relation::tracks::node_at(self.board, spec, node);
        let stated = |node: usize| match &spec.nodes.get(node)?.pos {
            NodePos::Pad { pin, .. } => {
                // Of a pin with several pads the one where the copper ends.
                let end = laid(node);
                let pads = e.copper.iter().filter(|c| c.pin.as_ref() == Some(pin));
                let middles = pads.map(|c| middle(&c.bbox));
                middles.min_by(|a, b| {
                    let far = |p: &Point2| end.map_or(0.0, |end| distance(end, *p));
                    far(a).total_cmp(&far(b))
                })
            }
            NodePos::Fixed(at) if spec.instance.is_root() => Some(*at),
            NodePos::Fixed(at) => self.board.placements.frame(&spec.instance)?.apply_point(*at),
            NodePos::Relative { anchor, offset } => {
                let frame = self.board.placements.world(anchor.instance())?.frame;
                let at = self.anchor(anchor)?;
                let by = frame.apply_vec(*offset)?;
                Some(Point2::new(at.x.checked_add(by.x)?, at.y.checked_add(by.y)?))
            }
            NodePos::Junction { .. } | NodePos::Free => None,
        };
        let is_pad = |node: usize| matches!(spec.nodes.get(node).map(|n| &n.pos), Some(NodePos::Pad { .. }));
        let place = |node: usize| laid(node).filter(|_| !is_pad(node)).or_else(|| stated(node));
        let (Some(a), Some(b)) = (place(from), place(to)) else {
            return out;
        };
        let ends = [("from", a), ("to", b)].map(|(name, at)| (Path::root().child(name), at));
        let graph = NetGraph::between(e, &of, &ends, |a, b| self.barrel(a, b).0);
        let walk = graph.walk(Some(&ends[0].0), Some(&ends[1].0));
        out.whole = walk.whole;
        self.add_walk(&walk, lines, &mut out);
        out
    }

    // ---- the reference ------------------------------------------------------------------------------------------------------

    /// The holes of the signals themselves, around which their planes are open.
    fn own_holes(&self, nets: &Nets) -> (Vec<(Point2, f64)>, Grid) {
        let e = self.elements();
        let mut holes = Vec::new();
        let mut boxes = Vec::new();
        for c in nets.iter().flat_map(|n| self.copper_of(n)).map(|i| &e.copper[*i]) {
            if c.layers.len() > 1 {
                let size = (c.bbox.max.x.0 - c.bbox.min.x.0).max(c.bbox.max.y.0 - c.bbox.min.y.0);
                holes.push((middle(&c.bbox), size as f64 / 2.0 + ANTIPAD.0 as f64));
                boxes.push(grow(&c.bbox, ANTIPAD));
            }
        }
        let grid = Grid::new(&boxes, Nm::ZERO, CELL);
        (holes, grid)
    }

    fn return_gaps(&self, nets: &Nets, margin: Nm, lines: &Lines) -> Vec<Spot> {
        let (segments, planes) = (self.segments(), self.planes(&lines.references));
        let (holes, near) = self.own_holes(nets);
        let mut out: Vec<Gap> = Vec::new();
        // The gaps that reach an end of their segment, so that one which runs on around a corner stays one.
        let mut open_ends: BTreeMap<(&str, usize, Point2), usize> = BTreeMap::new();
        for (net, (i, s)) in nets.iter().flat_map(|n| self.of_net(n).map(move |s| (n, s))) {
            let long = s.length();
            if long < 1.0 {
                continue;
            }
            let layers = planes.around(s.layer, &segments.boxes[i]);
            let covers: Vec<_> = layers.iter().filter_map(|l| planes.layers.get(l)).collect();
            // Where none of the planes is, on a line beside the centre line.
            let open = |by: f64| {
                let (a, b) = aside(s.a, s.b, by);
                let each = covers.iter().map(|c| c.open(a, b));
                each.reduce(|a, b| common(&a, &b))
                    .unwrap_or_else(|| vec![(0.0, 1.0)])
            };
            let half = s.width.0 as f64 / 2.0;
            let mut gaps = common(&common(&open(-half), &open(0.0)), &open(half));
            if margin > Nm::ZERO {
                let reach = half + margin.0 as f64;
                let beside = [open(-reach), open(reach)].concat().into_iter();
                gaps.extend(beside.filter(|(from, to)| (to - from) * long > GRAZE.0 as f64));
            }
            let mut gaps = merged(gaps);
            for k in near.near(&segments.boxes[i]) {
                if let Some(hole) = within(s.a, s.b, holes[k].0, holes[k].1) {
                    gaps = without(gaps, hole);
                }
            }
            for (from, to) in gaps {
                if (to - from) * long < GRAIN {
                    continue;
                }
                let (a, b) = (along(s.a, s.b, from), along(s.a, s.b, to));
                let at = grow(&box_of(a, b), Nm(s.width.0 / 2));
                let size = Nm(rounded((to - from) * long));
                // A split has a plane on both sides, a void the same one.
                let step = 10_000.0 / long;
                let beyond = [from - step, to + step].map(|t| along(s.a, s.b, t));
                let sides = layers.iter().zip(&covers);
                let sides = sides.flat_map(|(k, c)| {
                    beyond
                        .iter()
                        .flat_map(move |p| c.pieces(*p))
                        .map(move |p| (*k, p))
                });
                let c = &self.elements().copper[s.copper];
                let gap = Gap {
                    sides: sides.collect(),
                    spot: spot(
                        vec![item(self.board, &c.owner, c.net.as_ref())],
                        Some(at),
                        Some(s.layer),
                        size,
                        Nm::ZERO,
                    ),
                    into: None,
                };
                let mut own = out.len();
                out.push(gap);
                let grain = GRAIN / long;
                let ends = [(from < grain, s.a), (to > 1.0 - grain, s.b)];
                for (_, end) in ends.into_iter().filter(|(reached, _)| *reached) {
                    let known = *open_ends.entry((net.as_str(), s.layer, end)).or_insert(own);
                    own = join(&mut out, known, own);
                }
            }
        }
        out.into_iter().filter_map(Gap::finish).collect()
    }

    fn return_vias(&self, nets: &Nets, reach: Nm, bridges: &[Path], lines: &Lines) -> Vec<Spot> {
        let (e, planes) = (self.elements(), self.planes(&lines.references));
        // The nets that each part between two of them ties together for a fast signal.
        let mut ties: BTreeMap<&Path, BTreeSet<&String>> =
            bridges.iter().map(|p| (p, BTreeSet::new())).collect();
        for c in &e.copper {
            if let (Owner::Pad { part, .. }, Some(net)) = (&c.owner, &c.net)
                && let Some(tied) = ties.get_mut(part)
            {
                tied.insert(net);
            }
        }
        let tied = |c: &Copper| match &c.owner {
            Owner::Pad { part, .. } => ties.get(part),
            _ => None,
        };
        let is_way = |c: &&Copper| {
            let of_plane = c.net.as_ref().is_some_and(|n| lines.references.contains(n));
            of_plane && (c.layers.len() > 1 || tied(c).is_some())
        };
        let ways: Vec<&Copper> = e.copper.iter().filter(is_way).collect();
        let boxes: Vec<Rect> = ways.iter().map(|c| c.bbox).collect();
        let grid = Grid::new(&boxes, reach, CELL);
        let mut out = Vec::new();
        for via in nets.iter().flat_map(|n| self.copper_of(n)).map(|i| &e.copper[*i]) {
            if !matches!(via.owner, Owner::Via { .. }) {
                continue;
            }
            let used = self.layers_at(via);
            let (Some(top), Some(bottom)) = (used.first(), used.last()) else {
                continue;
            };
            let refs = |layer: usize| planes.around(layer, &via.bbox);
            let (above, below) = (refs(*top), refs(*bottom));
            // What has no plane at all is a gap; what keeps one needs no way for the return current.
            if above.is_empty() || below.is_empty() || above.iter().any(|l| below.contains(l)) {
                continue;
            }
            let nets_on = |layers: &[usize], through: &Copper| -> BTreeSet<&String> {
                let met = layers.iter().filter(|l| through.layers.contains(l));
                let of = met.filter_map(|l| planes.layers.get(l));
                of.flat_map(|p| p.nets(&via.bbox)).collect()
            };
            let at = middle(&via.bbox);
            let served = grid.near(&grow(&via.bbox, reach)).into_iter().any(|k| {
                let c = ways[k];
                if distance(middle(&c.bbox), at) > reach.0 as f64 {
                    return false;
                }
                if let Some(tied) = tied(c) {
                    return !tied.is_disjoint(&nets_on(&above, via))
                        && !tied.is_disjoint(&nets_on(&below, via));
                }
                let joins = |layers: &[usize]| c.net.as_ref().is_some_and(|n| nets_on(layers, c).contains(n));
                joins(&above) && joins(&below)
            });
            if !served {
                let items = vec![item(self.board, &via.owner, via.net.as_ref())];
                out.push(Spot {
                    measured: false,
                    ..spot(items, Some(via.bbox), Some(*top), Nm::ZERO, reach)
                });
            }
        }
        out
    }

    // ---- neighbours ---------------------------------------------------------------------------------------------------------

    fn parallel_runs(
        &self,
        (aggressors, victims): (&Nets, &Nets),
        near: Nearness,
        longer: Nm,
        across: bool,
        lines: &Lines,
    ) -> Vec<Spot> {
        type Pair<'n> = (&'n String, &'n String, usize, usize);
        let segments = self.segments();
        let copper = self.board.stackup.copper();
        let next_to = |a: usize, b: usize| {
            let place = |l: usize| copper.iter().position(|c| *c == l);
            matches!((place(a), place(b)), (Some(a), Some(b)) if a.abs_diff(b) == 1)
        };
        // How long, where, how close at the closest, and a piece of each.
        let mut found: BTreeMap<Pair<'_>, (f64, Rect, f64, [usize; 2])> = BTreeMap::new();
        for net in aggressors {
            for (i, s) in self.of_net(net) {
                let limit = match near {
                    Nearness::Distance(d) => d.0 as f64,
                    Nearness::Widths(n) => s.width.0 as f64 * n,
                };
                for j in segments.grid.near(&grow(&segments.boxes[i], Nm(rounded(limit)))) {
                    let t = &segments.all[j];
                    let Some(other) = self.net_of(t).filter(|n| *n != net && victims.contains(*n)) else {
                        continue;
                    };
                    let paired = lines.partners.get(net) == Some(other);
                    // Two aggressors are one pair, found from the first.
                    let seen = other < net && aggressors.contains(other);
                    let layers = if across {
                        next_to(s.layer, t.layer)
                    } else {
                        s.layer == t.layer
                    };
                    if paired || seen || !layers {
                        continue;
                    }
                    let Some((from, to, apart)) = beside((s.a, s.b), (t.a, t.b)) else {
                        continue;
                    };
                    let gap = (apart - (s.width.0 + t.width.0) as f64 / 2.0).max(0.0);
                    if gap > limit {
                        continue;
                    }
                    let at = box_of(along(s.a, s.b, from), along(s.a, s.b, to));
                    let at = grow(&at, Nm(s.width.0 / 2));
                    let entry = found.entry((net, other, s.layer, t.layer));
                    let entry = entry.or_insert((0.0, at, gap, [s.copper, t.copper]));
                    entry.0 += (to - from) * s.length();
                    entry.1 = union_box(&entry.1, &at);
                    entry.2 = entry.2.min(gap);
                }
            }
        }
        let e = self.elements();
        found
            .into_iter()
            .filter(|(_, (length, ..))| *length > longer.0 as f64)
            .map(|((.., layer, _), (length, at, _, of))| {
                let items = of.map(|i| item(self.board, &e.copper[i].owner, e.copper[i].net.as_ref()));
                Spot {
                    measured: false,
                    ..spot(items.to_vec(), Some(at), Some(layer), Nm(rounded(length)), longer)
                }
            })
            .collect()
    }

    // ---- supplies -----------------------------------------------------------------------------------------------------------

    fn supply_vias(&self, pins: &BTreeSet<Path>, count: usize, drill: Nm, reach: Nm) -> Vec<Spot> {
        let e = self.elements();
        let drilled = |c: &&Copper| match c.owner {
            Owner::Via { index } => self.board.vias.get(index).is_some_and(|v| v.drill >= drill),
            _ => false,
        };
        let vias: Vec<&Copper> = e.copper.iter().filter(drilled).collect();
        let boxes: Vec<Rect> = vias.iter().map(|c| c.bbox).collect();
        let grid = Grid::new(&boxes, reach, CELL);
        // The piece of copper that each pad and each via belongs to.
        let mut of_pad: BTreeMap<&Terminal, usize> = BTreeMap::new();
        let mut of_via: BTreeMap<usize, usize> = BTreeMap::new();
        for (piece, group) in self.groups().values().flatten().enumerate() {
            of_pad.extend(group.terminals.iter().map(|t| (t, piece)));
            of_via.extend(group.vias.iter().map(|v| (*v, piece)));
        }
        // Pads of one pin that nothing joins are supplied one by one.
        let mut found: BTreeMap<_, (BTreeSet<usize>, Rect, &Copper)> = BTreeMap::new();
        for pad in &e.copper {
            let Some(pin) = pad.pin.as_ref().filter(|p| pins.contains(*p)) else {
                continue;
            };
            let piece = pad.terminal.as_ref().and_then(|t| of_pad.get(t)).copied();
            let supplied = (pin, piece.filter(|_| !e.joined.contains(pin)));
            let entry = found.entry(supplied).or_insert((BTreeSet::new(), pad.bbox, pad));
            entry.1 = union_box(&entry.1, &pad.bbox);
            for k in grid.near(&grow(&pad.bbox, reach)) {
                let of = match vias[k].owner {
                    Owner::Via { index } => of_via.get(&index).copied(),
                    _ => None,
                };
                let is_joined = of.is_some() && of == piece;
                if is_joined && !vias[k].edges().apart(pad.edges(), Nm(reach.0 + 1)) {
                    entry.0.insert(k);
                }
            }
        }
        let few = found.into_values().filter(|(vias, ..)| vias.len() < count);
        few.map(|(vias, at, pad)| {
            let items = vec![item(self.board, &pad.owner, pad.net.as_ref())];
            Spot {
                count: vias.len(),
                measured: false,
                ..spot(items, Some(at), pad.layers.first().copied(), drill, reach)
            }
        })
        .collect()
    }

    fn plane_necks(&self, net: &str, layer: Option<&ZoneLayer>, below: Nm) -> Vec<Spot> {
        let on = layer.map(|l| self.board.layers_of(l, |_| true));
        let areas = |c: &Copper| {
            c.net.as_deref() == Some(net)
                && matches!(c.owner, Owner::Copper { track: false, .. })
                && on
                    .as_ref()
                    .is_none_or(|on| c.layers.iter().any(|l| on.contains(l)))
        };
        narrow_copper(self.elements(), self.board, below, areas)
    }
}

impl Signals for Laid<'_> {
    fn run(&self, course: &Course, lines: &Lines) -> Run {
        let legs = match course {
            Course::Track(track) => return self.of_track(*track, lines),
            Course::Nodes { track, from, to } => return self.of_nodes(*track, (*from, *to), lines),
            Course::Legs(legs) => legs,
        };
        let mut out = Run {
            whole: true,
            ..Run::default()
        };
        for leg in legs {
            let walk = self.graph(&leg.net).walk(leg.from.as_ref(), leg.to.as_ref());
            out.whole &= walk.whole;
            self.add_walk(&walk, lines, &mut out);
        }
        out
    }

    fn stretches(&self, net: &str, lines: &Lines) -> Vec<Stretch> {
        type Section = (usize, Nm, Option<Nm>, Vec<usize>);
        let segments = self.segments();
        let mut found: BTreeMap<Section, Stretch> = BTreeMap::new();
        for (i, s) in self.of_net(net) {
            for part in self.parts(i, lines) {
                let (a, b) = (along(s.a, s.b, part.from), along(s.a, s.b, part.to));
                let at = grow(&box_of(a, b), Nm(s.width.0 / 2));
                let length = Nm(rounded((part.to - part.from) * s.length()));
                let entry = found.entry((s.layer, s.width, part.gap, part.planes));
                let known = entry.or_insert_with(|| {
                    let c = &self.elements().copper[segments.all[i].copper];
                    Stretch {
                        item: item(self.board, &c.owner, c.net.as_ref()),
                        layer: s.layer,
                        width: s.width,
                        gap: part.gap,
                        length: Nm::ZERO,
                        impedance: part.values.map(|v| v.impedance),
                        at,
                    }
                });
                known.length.0 = known.length.0.saturating_add(length.0);
                known.at = union_box(&known.at, &at);
            }
        }
        found.into_values().collect()
    }

    fn signal_spots(&self, measure: &SignalMeasure, lines: &Lines) -> Vec<Spot> {
        match measure {
            SignalMeasure::ReturnGaps { nets, margin } => self.return_gaps(nets, *margin, lines),
            SignalMeasure::ReturnVias {
                nets,
                within,
                bridges,
            } => self.return_vias(nets, *within, bridges, lines),
            SignalMeasure::ParallelRuns {
                aggressors,
                victims,
                near,
                longer,
                across_layers,
            } => self.parallel_runs((aggressors, victims), *near, *longer, *across_layers, lines),
            SignalMeasure::SupplyVias {
                pins,
                count,
                drill,
                within,
            } => self.supply_vias(pins, *count, *drill, *within),
            SignalMeasure::PlaneNecks { net, layer, below } => self.plane_necks(net, layer.as_ref(), *below),
        }
    }

    fn cover(&self, part: &Path, net: &str, layer: &ZoneLayer) -> Option<f64> {
        let e = self.elements();
        let yards = e.courtyards.iter();
        let yard = yards
            .filter(|c| matches!(&c.owner, Owner::Part { part: p } if p == part))
            .map(|c| &c.shape);
        let under = Shape::union_all(yard);
        let whole = under.area();
        if whole <= 0 {
            return None;
        }
        let on = self.board.layer_of(layer, |region| region.overlaps(&under))?;
        let copper = self.copper_of(net).iter().map(|i| &e.copper[*i]);
        let copper = copper.filter(|c| c.layers.contains(&on)).map(|c| &c.shape);
        let covered = Shape::union_all(copper).intersection(&under).area();
        Some((covered as f64 / whole as f64).clamp(0.0, 1.0))
    }
}
