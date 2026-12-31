//! Direct current through the copper of one net: a network of resistors over its tracks, areas, pads and vias on all
//! layers, solved for the currents that the design states (`zap_geom::board::current`).
//!
//! - A *track* is a line of resistance. Where it runs inside a pad, a via or an area it is part of that; where it runs
//!   along another track the wider one counts, as it is the same copper.
//! - An *area* is a [`sheet`]. All areas of the net on a layer are one, as they are on the board.
//! - A *pad* has one potential, on every layer it has copper on: solder and the lead of the part see to it. So has the
//!   ring of a via on each layer; its barrel is a resistance between them.
//!
//! The sources of a net are held at one potential. A load draws the same from each pad of its pin that copper leads to.

mod levels;
mod network;
mod sheet;

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2, math};
use zap_geom::board::current::{
    Conductor, ConductorKind, Cooling, Currents, Draw, NetDrop, NetFlow, Patch, PinDrop, RESISTIVITY,
    barrel_section, rise,
};
use zap_geom::board::measure::Owner;
use zap_geom::poly::Rect;
use zap_model::Path;

use self::network::Network;
use self::sheet::{Cells, Joints, Sheet};
use super::elements::{Copper, Elements};
use super::index::{Grid, grow};
use super::measure::{CELL, Laid, find, item, shares_layer, touches, unite};

/// Necks told of one layer, the warmest ones.
const NECKS_OF_A_LAYER: usize = 16;
/// Of the density in the middle of a neck, how much its edge has at least.
const STILL_NECK: f64 = 0.1;
/// A cut that the current crosses at a flatter angle than this cosine says nothing: across the other axis the same copper
/// is cut at 45° or steeper.
const ACROSS: f64 = 0.6;

/// A cut across the current in a sheet, on a line of the raster.
struct Cut {
    along_x: bool,
    line: usize,
    /// The pixels on the line from the first to the one after the last.
    pixels: (usize, usize),
    amperes: f64,
    /// Square to the current, in metres.
    width: f64,
    /// The cosine of the angle between the current and the axis.
    slant: f64,
}
/// Cells of areas in a drawing of a net.
const MOST_PATCHES: usize = 12_000;
/// Segments run along each other up to the sine of one degree.
const ALONG: f64 = 0.0175;

type At = (usize, f64);

/// What the copper under a piece of a track belongs to.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Under {
    Own,
    /// A pad or a via, by its node.
    Place(usize),
    Area,
    /// Another track.
    Track(usize),
}

/// A line of resistance.
#[derive(Clone, Copy, Debug)]
enum Way {
    Track { copper: usize, a: Point2, b: Point2 },
    Barrel { copper: usize, upper: usize },
}

/// A place on a track, in the order of its centre line.
#[derive(Clone, Copy, Debug)]
struct Station {
    at: At,
    node: usize,
    /// Something else is joined here, so it has to reach the area it lies in.
    is_joint: bool,
}

struct Line {
    copper: usize,
    layer: usize,
    width: Nm,
    points: Vec<Point2>,
    /// The pieces of each segment that belong to something else, by what they lie under.
    under: Vec<Vec<(f64, f64, Under)>>,
    stations: Vec<Station>,
}

impl Line {
    fn point(&self, (k, t): At) -> Point2 {
        between(self.points[k], self.points[k + 1], t)
    }

    /// What is at a place; a pad counts before an area.
    fn under(&self, (k, t): At) -> Under {
        let here = self.under[k].iter().filter(|(a, b, _)| *a <= t && t <= *b);
        here.map(|(.., u)| *u)
            .min_by_key(|u| rank(*u))
            .unwrap_or(Under::Own)
    }
}

fn rank(under: Under) -> u8 {
    match under {
        Under::Place(_) => 0,
        Under::Area => 1,
        Under::Track(_) => 2,
        Under::Own => 3,
    }
}

fn between(a: Point2, b: Point2, t: f64) -> Point2 {
    let at = |v: Nm, w: Nm| Nm(v.0 + round_f64_to_i64((w.0 - v.0) as f64 * t).unwrap_or(0));
    Point2::new(at(a.x, b.x), at(a.y, b.y))
}

fn distance(a: Point2, b: Point2) -> f64 {
    math::hypot((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64)
}

/// Where a segment lies inside a ring-shaped outline: the places where it crosses the edges, and which pieces between
/// them are inside.
fn inside(c: &Copper, a: Point2, b: Point2) -> Vec<(f64, f64)> {
    let mut cuts = vec![0.0, 1.0];
    let d = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
    for ring in c.shape.rings() {
        let points = ring.points();
        for (p, q) in points.iter().zip(points.iter().cycle().skip(1)) {
            let e = ((q.x.0 - p.x.0) as f64, (q.y.0 - p.y.0) as f64);
            let to = ((p.x.0 - a.x.0) as f64, (p.y.0 - a.y.0) as f64);
            let area = d.0 * e.1 - d.1 * e.0;
            if area.abs() < 0.5 {
                continue;
            }
            let (t, s) = ((to.0 * e.1 - to.1 * e.0) / area, (to.0 * d.1 - to.1 * d.0) / area);
            if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&s) {
                cuts.push(t);
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    let pieces = cuts.windows(2).filter(|w| w[1] > w[0]);
    let pieces = pieces.filter(|w| c.shape.contains(between(a, b, (w[0] + w[1]) / 2.0)));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for w in pieces {
        match out.last_mut() {
            Some(last) if last.1 >= w[0] => last.1 = w[1],
            _ => out.push((w[0], w[1])),
        }
    }
    out
}

/// The place on a polyline nearest to `p`, and how far that is.
fn nearest(points: &[Point2], p: Point2) -> Option<(At, f64)> {
    let mut best: Option<(At, f64)> = None;
    for (k, w) in points.windows(2).enumerate() {
        let t = project(w[0], w[1], p).clamp(0.0, 1.0);
        let far = distance(between(w[0], w[1], t), p);
        if best.is_none_or(|(_, b)| far < b) {
            best = Some(((k, t), far));
        }
    }
    best
}

/// Where the foot of `p` is on the line through `a` and `b`, as a fraction of the segment.
fn project(a: Point2, b: Point2, p: Point2) -> f64 {
    let d = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
    let square = d.0 * d.0 + d.1 * d.1;
    if square < 0.5 {
        return 0.0;
    }
    ((p.x.0 - a.x.0) as f64 * d.0 + (p.y.0 - a.y.0) as f64 * d.1) / square
}

/// Where two polylines cross.
fn crossing(a: &[Point2], b: &[Point2]) -> Option<(At, At)> {
    for (i, s) in a.windows(2).enumerate() {
        for (j, t) in b.windows(2).enumerate() {
            let vector = |p: Point2, q: Point2| ((q.x.0 - p.x.0) as f64, (q.y.0 - p.y.0) as f64);
            let (d, e, to) = (vector(s[0], s[1]), vector(t[0], t[1]), vector(s[0], t[0]));
            let area = d.0 * e.1 - d.1 * e.0;
            if area.abs() < 0.5 {
                continue;
            }
            let u = (to.0 * e.1 - to.1 * e.0) / area;
            let v = (to.0 * d.1 - to.1 * d.0) / area;
            if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                return Some(((i, u), (j, v)));
            }
        }
    }
    None
}

/// The copper of a net while it becomes a network.
struct Making<'e> {
    e: &'e Elements,
    of: &'e [usize],
    /// The node of each pad and via on each of its layers.
    places: BTreeMap<(usize, usize), usize>,
    lines: Vec<Line>,
    /// The position in `lines` of each track.
    line_of: BTreeMap<usize, usize>,
    sheets: BTreeMap<usize, Sheet>,
    /// The areas each of them is made of.
    areas: BTreeMap<usize, Vec<usize>>,
    nodes: usize,
    joints: Joints,
    ways: Vec<(usize, usize, f64, Way)>,
}

/// The areas on one layer.
struct Layer {
    layer: usize,
    sheet: Sheet,
    cells: Cells,
    /// The pieces of copper it is made of.
    areas: Vec<usize>,
}

/// A net ready to be solved for any currents.
struct Net {
    nodes: usize,
    /// The node that stands for each.
    parent: Vec<usize>,
    ways: Vec<(usize, usize, f64, Way)>,
    sheets: Vec<Layer>,
    /// The nodes of the pads of each pin, by the piece of copper.
    pins: BTreeMap<Path, Vec<(usize, usize)>>,
    /// The resistance of a square of each layer.
    square: BTreeMap<usize, f64>,
}

impl<'e> Making<'e> {
    fn node(&mut self) -> usize {
        self.nodes += 1;
        self.nodes - 1
    }

    fn new(e: &'e Elements, of: &'e [usize]) -> Making<'e> {
        let mut making = Making {
            e,
            of,
            places: BTreeMap::new(),
            lines: Vec::new(),
            line_of: BTreeMap::new(),
            sheets: BTreeMap::new(),
            areas: BTreeMap::new(),
            nodes: 0,
            joints: Vec::new(),
            ways: Vec::new(),
        };
        making.make_sheets();
        for &i in of {
            let c = &e.copper[i];
            match (&c.owner, &c.track) {
                (_, Some((width, points))) if points.len() > 1 => {
                    making.line_of.insert(i, making.lines.len());
                    making.lines.push(Line {
                        copper: i,
                        layer: c.layers.first().copied().unwrap_or(0),
                        width: *width,
                        points: points.clone(),
                        under: vec![Vec::new(); points.len() - 1],
                        stations: Vec::new(),
                    });
                }
                (Owner::Pad { .. }, _) => {
                    // Solder and lead go through all layers.
                    let node = making.node();
                    for &layer in &c.layers {
                        making.places.insert((i, layer), node);
                    }
                }
                (Owner::Via { .. }, _) => {
                    for &layer in &c.layers {
                        let node = making.node();
                        making.places.insert((i, layer), node);
                    }
                }
                _ => {}
            }
        }
        making
    }

    /// The areas of each layer, with the rings of the vias in them.
    fn make_sheets(&mut self) {
        let e = self.e;
        let mut areas: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &i in self.of {
            let c = &e.copper[i];
            if matches!(c.owner, Owner::Copper { track: false, .. })
                && let Some(layer) = c.layers.first()
            {
                areas.entry(*layer).or_default().push(i);
            }
        }
        for (&layer, of) in &areas {
            let shapes: Vec<_> = of.iter().map(|i| &e.copper[*i].shape).collect();
            let boxes = of.iter().map(|i| e.copper[*i].bbox);
            if let Some(bounds) = boxes.reduce(|a, b| super::measure::union_box(&a, &b)) {
                self.sheets.insert(layer, Sheet::new(&shapes, bounds));
            }
        }
        self.areas = areas;
    }

    /// Notes where each track lies in pads, vias, areas and other tracks.
    fn cover(&mut self, pairs: &[(usize, usize)]) {
        let e = self.e;
        for &(i, j) in pairs {
            for (track, other) in [(i, j), (j, i)] {
                let Some(&line) = self.line_of.get(&track) else {
                    continue;
                };
                let layer = self.lines[line].layer;
                if let Some(&node) = self.places.get(&(other, layer)) {
                    let points = self.lines[line].points.clone();
                    for (k, w) in points.windows(2).enumerate() {
                        for (a, b) in inside(&e.copper[other], w[0], w[1]) {
                            self.lines[line].under[k].push((a, b, Under::Place(node)));
                        }
                    }
                }
            }
            if let (Some(&a), Some(&b)) = (self.line_of.get(&i), self.line_of.get(&j)) {
                // Of two that run along each other the narrower one lies under the wider, of equals the later.
                let first = (std::cmp::Reverse(self.lines[a].width), a);
                let (over, under) = if first < (std::cmp::Reverse(self.lines[b].width), b) {
                    (a, b)
                } else {
                    (b, a)
                };
                self.lay_under(over, under);
            }
        }
        for line in &mut self.lines {
            let Some(sheet) = self.sheets.get(&line.layer) else {
                continue;
            };
            for (k, w) in line.points.windows(2).enumerate() {
                let long = distance(w[0], w[1]);
                let steps = round_f64_to_i64((long / sheet.grain().0 as f64).ceil())
                    .unwrap_or(1)
                    .max(1);
                let mut open: Option<f64> = None;
                for step in 0..=steps {
                    let t = step as f64 / steps as f64;
                    match (sheet.covers(between(w[0], w[1], t)), open) {
                        (true, None) => open = Some(t),
                        (false, Some(from)) => {
                            let last = (step - 1) as f64 / steps as f64;
                            line.under[k].push((from, last, Under::Area));
                            open = None;
                        }
                        _ => {}
                    }
                }
                if let Some(from) = open {
                    line.under[k].push((from, 1.0, Under::Area));
                }
            }
        }
    }

    fn lay_under(&mut self, over: usize, under: usize) {
        if self.lines[over].layer != self.lines[under].layer {
            return;
        }
        let wide = self.lines[over].points.clone();
        let reach = self.lines[over].width.0 as f64 / 2.0;
        let own = self.lines[under].points.clone();
        for (k, s) in own.windows(2).enumerate() {
            for w in wide.windows(2) {
                let (d, e) = (
                    ((s[1].x.0 - s[0].x.0) as f64, (s[1].y.0 - s[0].y.0) as f64),
                    ((w[1].x.0 - w[0].x.0) as f64, (w[1].y.0 - w[0].y.0) as f64),
                );
                let (long, other) = (distance(s[0], s[1]), distance(w[0], w[1]));
                if long < 1.0 || other < 1.0 || (d.0 * e.1 - d.1 * e.0).abs() > ALONG * long * other {
                    continue;
                }
                let (a, b) = (project(s[0], s[1], w[0]), project(s[0], s[1], w[1]));
                let (from, to) = (a.min(b).max(0.0), a.max(b).min(1.0));
                if (to - from) * long < 1_000.0 {
                    continue;
                }
                let middle = between(s[0], s[1], (from + to) / 2.0);
                let foot = between(w[0], w[1], project(w[0], w[1], middle).clamp(0.0, 1.0));
                if distance(middle, foot) < reach {
                    self.lines[under].under[k].push((from, to, Under::Track(over)));
                }
            }
        }
    }

    /// A node at a place on a track.
    fn station(&mut self, line: usize, at: At, is_joint: bool) -> usize {
        let node = self.node();
        self.lines[line].stations.push(Station { at, node, is_joint });
        node
    }

    /// Joins what touches.
    fn join(&mut self, pairs: &[(usize, usize)]) {
        let e = self.e;
        for &(i, j) in pairs {
            let (x, y) = (&e.copper[i], &e.copper[j]);
            match (self.line_of.get(&i).copied(), self.line_of.get(&j).copied()) {
                (Some(a), Some(b)) => self.join_lines(a, b),
                (Some(line), None) => self.land(line, j, y),
                (None, Some(line)) => self.land(line, i, x),
                (None, None) => {
                    for layer in &x.layers {
                        let (a, b) = (self.places.get(&(i, *layer)), self.places.get(&(j, *layer)));
                        if let (Some(a), Some(b)) = (a, b) {
                            self.joints.push((*a, *b));
                        }
                    }
                }
            }
        }
    }

    /// Joins a track to a pad or via that its copper touches and its centre line does not reach.
    fn land(&mut self, line: usize, other: usize, c: &Copper) {
        let of = &self.lines[line];
        let Some(&node) = self.places.get(&(other, of.layer)) else {
            return;
        };
        if of.under.iter().flatten().any(|(.., u)| *u == Under::Place(node)) {
            return;
        }
        if let Some((at, _)) = nearest(&of.points, c.bbox.min.midpoint(c.bbox.max)) {
            let tap = self.station(line, at, true);
            self.joints.push((tap, node));
        }
    }

    fn join_lines(&mut self, a: usize, b: usize) {
        let (x, y) = (&self.lines[a], &self.lines[b]);
        if x.layer != y.layer {
            return;
        }
        let reach = (x.width.0 + y.width.0) as f64 / 2.0 + 1.0;
        let mut found: Vec<(At, At)> = Vec::new();
        for (of, on, turned) in [(x, y, false), (y, x, true)] {
            let last = of.points.len() - 2;
            for (at, end) in [((0, 0.0), of.points.first()), ((last, 1.0), of.points.last())] {
                let near = end.and_then(|p| nearest(&on.points, *p)).filter(|n| n.1 <= reach);
                if let Some((there, _)) = near {
                    found.push(if turned { (there, at) } else { (at, there) });
                }
            }
        }
        if found.is_empty() {
            found.extend(crossing(&x.points, &y.points));
        }
        for (at, there) in found {
            let (p, q) = (self.station(a, at, true), self.station(b, there, true));
            self.joints.push((p, q));
        }
    }

    /// Cuts the tracks at every place where what they lie under changes, and joins them to it.
    fn stretch(&mut self, square: &BTreeMap<usize, f64>) {
        // Narrow tracks first: they put stations on the wider ones they lie under.
        let mut order: Vec<usize> = (0..self.lines.len()).collect();
        order.sort_by_key(|l| (self.lines[*l].width, std::cmp::Reverse(*l)));
        for l in order {
            let mut cuts: Vec<At> = Vec::new();
            for (k, under) in self.lines[l].under.iter().enumerate() {
                cuts.extend([(k, 0.0), (k, 1.0)]);
                cuts.extend(under.iter().flat_map(|(a, b, _)| [(k, *a), (k, *b)]));
            }
            for at in cuts {
                self.station(l, at, false);
            }
            let mut stations = std::mem::take(&mut self.lines[l].stations);
            stations.sort_by(|a, b| {
                a.at.0
                    .cmp(&b.at.0)
                    .then(a.at.1.total_cmp(&b.at.1))
                    .then(a.node.cmp(&b.node))
            });
            let mut before = Under::Own;
            for i in 0..stations.len() {
                let here = stations[i];
                let next = stations.get(i + 1).copied();
                let after = match next {
                    Some(n) if n.at.0 == here.at.0 && n.at.1 > here.at.1 => {
                        self.lines[l].under((here.at.0, (here.at.1 + n.at.1) / 2.0))
                    }
                    // The next segment begins where this one ends.
                    Some(_) => before,
                    None => Under::Own,
                };
                for (under, other) in [(before, after), (after, before)] {
                    self.reach(l, here, under, other);
                }
                if let Some(n) = next {
                    let line = &self.lines[l];
                    let (a, b) = (line.point(here.at), line.point(n.at));
                    let long = distance(a, b);
                    if long < 1.0 {
                        self.joints.push((here.node, n.node));
                    } else if after == Under::Own {
                        let g = line.width.0 as f64 / long / square.get(&line.layer).copied().unwrap_or(1.0);
                        let way = Way::Track {
                            copper: line.copper,
                            a,
                            b,
                        };
                        self.ways.push((here.node, n.node, g, way));
                    }
                }
                before = after;
            }
            self.lines[l].stations = stations;
        }
    }

    /// Joins a station to what the track lies under on one side of it.
    fn reach(&mut self, line: usize, here: Station, under: Under, other: Under) {
        match under {
            Under::Place(node) => self.joints.push((here.node, node)),
            Under::Area if here.is_joint || other != Under::Area => {
                let (at, radius) = (self.lines[line].point(here.at), Nm(self.lines[line].width.0 / 2));
                if let Some(sheet) = self.sheets.get_mut(&self.lines[line].layer) {
                    sheet.stamp_disc(at, radius, here.node, &mut self.joints);
                }
            }
            Under::Track(over) if here.is_joint || other != under => {
                let at = self.lines[line].point(here.at);
                if let Some((there, _)) = nearest(&self.lines[over].points, at) {
                    let node = self.station(over, there, true);
                    self.joints.push((here.node, node));
                }
            }
            _ => {}
        }
    }

    /// Cuts the pads and barrels out of the areas they lie in.
    fn stamp(&mut self) {
        let e = self.e;
        let is_via = |c: &Copper| matches!(c.owner, Owner::Via { .. });
        for &(i, layer) in self.places.keys() {
            if let Some(sheet) = self.sheets.get_mut(&layer).filter(|_| is_via(&e.copper[i])) {
                sheet.add(&e.copper[i].shape);
            }
        }
        let holes = e.holes.iter().filter(|h| matches!(h.owner, Owner::Via { .. }));
        let drills: BTreeMap<&Owner, Nm> = holes.map(|h| (&h.owner, h.size)).collect();
        for (&(i, layer), &node) in &self.places {
            let Some(sheet) = self.sheets.get_mut(&layer) else {
                continue;
            };
            let c = &e.copper[i];
            if is_via(c) {
                let drill = drills.get(&c.owner).copied().unwrap_or(Nm::ZERO);
                let middle = c.bbox.min.midpoint(c.bbox.max);
                sheet.stamp_disc(middle, Nm(drill.0 / 2), node, &mut self.joints);
            } else {
                sheet.stamp(&c.shape, node, &mut self.joints);
            }
        }
    }
}

impl Net {
    fn of(laid: &Laid<'_>, name: &str) -> Net {
        let e = laid.elements();
        let of = laid.copper_of(name);
        let layers = laid.board.stackup.layers();
        let square: BTreeMap<usize, f64> = laid
            .board
            .stackup
            .copper()
            .into_iter()
            .map(|l| (l, RESISTIVITY / (layers[l].thickness.0.max(1) as f64 * 1e-9)))
            .collect();
        let mut making = Making::new(e, of);
        // Areas are met on the raster of their sheet.
        let boxes: Vec<Rect> = of.iter().map(|i| e.copper[*i].bbox).collect();
        let is_area = |i: usize| matches!(e.copper[i].owner, Owner::Copper { track: false, .. });
        let pairs: Vec<(usize, usize)> = Grid::new(&boxes, Nm(1), CELL)
            .pairs(&boxes, Nm(1))
            .into_iter()
            .map(|(a, b)| (of[a], of[b]))
            .filter(|(i, j)| !is_area(*i) && !is_area(*j))
            .filter(|(i, j)| {
                let (x, y) = (&e.copper[*i], &e.copper[*j]);
                shares_layer(&x.layers, &y.layers).is_some()
                    && touches((&x.shape, x.edges()), (&y.shape, y.edges()))
            })
            .collect();
        making.cover(&pairs);
        making.stamp();
        making.join(&pairs);
        making.stretch(&square);
        for &i in of {
            let (Owner::Via { index }, layers) = (&e.copper[i].owner, &e.copper[i].layers) else {
                continue;
            };
            let section = barrel_section(laid.board.vias.get(*index).map_or(Nm::ZERO, |v| v.drill));
            for w in layers.windows(2) {
                let long = laid.barrel(w[0], w[1]).0.0.max(1) as f64 * 1e-9;
                if let (Some(a), Some(b)) = (making.places.get(&(i, w[0])), making.places.get(&(i, w[1]))) {
                    let g = section / RESISTIVITY / long;
                    let way = Way::Barrel {
                        copper: i,
                        upper: w[0],
                    };
                    making.ways.push((*a, *b, g, way));
                }
            }
        }
        let mut pins: BTreeMap<Path, Vec<(usize, usize)>> = BTreeMap::new();
        for &i in of {
            if let (Some(pin), Some(layer)) = (&e.copper[i].pin, e.copper[i].layers.first())
                && let Some(node) = making.places.get(&(i, *layer))
            {
                pins.entry(pin.clone()).or_default().push((i, *node));
            }
        }
        let Making {
            sheets,
            mut areas,
            mut nodes,
            mut joints,
            ways,
            ..
        } = making;
        let mut with_cells = Vec::new();
        for (layer, sheet) in sheets {
            let mut cells = sheet.cells(nodes);
            nodes += cells.middles.len();
            joints.append(&mut cells.joints);
            with_cells.push(Layer {
                layer,
                sheet,
                cells,
                areas: areas.remove(&layer).unwrap_or_default(),
            });
        }
        let mut parent: Vec<usize> = (0..nodes).collect();
        for (a, b) in joints {
            unite(&mut parent, a, b);
        }
        for (pin, pads) in &pins {
            if e.joined.contains(pin) {
                pads.windows(2).for_each(|w| unite(&mut parent, w[0].1, w[1].1));
            }
        }
        Net {
            nodes,
            parent,
            ways,
            sheets: with_cells,
            pins,
            square,
        }
    }

    /// The resistances between the nodes that stand for others.
    fn edges(&self) -> Vec<(usize, usize, f64)> {
        let of = |n: usize| self.parent[n];
        let mut out: Vec<(usize, usize, f64)> = self
            .ways
            .iter()
            .map(|(a, b, g, _)| (of(*a), of(*b), *g))
            .collect();
        for Layer { layer, cells, .. } in &self.sheets {
            let square = self.square.get(layer).copied().unwrap_or(1.0);
            let faces = cells.faces.iter().zip(&cells.squares);
            out.extend(faces.map(|(f, g)| (of(f.nodes.0), of(f.nodes.1), g / square)));
            let contacts = cells.contacts.iter();
            out.extend(contacts.map(|(a, b, _, g)| (of(*a), of(*b), g / square)));
        }
        out
    }
}

/// What the cases left behind at one conductor.
struct Most {
    rise: f64,
    conductor: Conductor,
}

fn snapped(x: f64, per_unit: f64) -> i64 {
    round_f64_to_i64(x * per_unit).unwrap_or(i64::MAX)
}

/// A conductor that carries `amperes` over `width` metres of copper `thick` metres thick.
struct Section {
    amperes: f64,
    width: f64,
    thick: f64,
    cooling: Cooling,
}

impl Section {
    fn rise(&self) -> f64 {
        rise(self.amperes, self.width * self.thick, self.cooling)
    }
}

impl Laid<'_> {
    fn cooling(&self, layer: usize) -> Cooling {
        let position = self.board.stackup.copper_position(layer);
        match position {
            Some(p) if p > 0 && p + 1 < self.board.stackup.copper_count() => Cooling::Inside,
            _ => Cooling::Outside,
        }
    }

    fn thick(&self, layer: usize) -> f64 {
        let of = self.board.stackup.layer(layer);
        of.map_or(0.0, |l| l.thickness.0 as f64 * 1e-9)
    }

    fn solve(&self, flow: &NetFlow) -> NetDrop {
        let mut net = Net::of(self, &flow.net);
        let mut out = NetDrop {
            net: flow.net.clone(),
            ..NetDrop::default()
        };
        for i in 0..net.nodes {
            net.parent[i] = find(&mut net.parent, i);
        }
        let sources = flow.sources.iter().filter_map(|p| net.pins.get(p)).flatten();
        let mut held = vec![false; net.nodes];
        let mut reach: Vec<usize> = (0..net.nodes).collect();
        let mut first = None;
        for (_, node) in sources {
            let node = net.parent[*node];
            held[node] = true;
            unite(&mut reach, *first.get_or_insert(node), node);
        }
        let edges = net.edges();
        for (a, b, _) in &edges {
            unite(&mut reach, *a, *b);
        }
        let from = first.map(|n| find(&mut reach, n));
        let reached: Vec<bool> = (0..net.nodes)
            .map(|n| net.parent[n] == n && from.is_some() && Some(find(&mut reach, n)) == from)
            .collect();
        let network = Network::new(net.nodes, &edges, &held, &reached);
        let mut pins: BTreeMap<&Path, PinDrop> = BTreeMap::new();
        let mut most: BTreeMap<(ConductorKind, usize), Most> = BTreeMap::new();
        let mut patches: Vec<Patch> = Vec::new();
        for (case, draws) in flow.cases.iter().enumerate() {
            let mut drawn = vec![0.0; net.nodes];
            for Draw { pin, ua } in draws.iter().filter(|d| !flow.sources.contains(&d.pin)) {
                let pads = net.pins.get(pin).map_or(&[][..], Vec::as_slice);
                let fed: Vec<usize> = pads
                    .iter()
                    .map(|(_, n)| net.parent[*n])
                    .filter(|n| reached[*n])
                    .collect();
                for node in &fed {
                    drawn[*node] += *ua as f64 * 1e-6 / fed.len() as f64;
                }
            }
            let Some(potential) = network.solve(&drawn) else {
                return out;
            };
            for Draw { pin, ua } in draws.iter().filter(|d| !flow.sources.contains(&d.pin)) {
                let pads = net.pins.get(pin).map_or(&[][..], Vec::as_slice);
                for (copper, node) in pads {
                    let node = net.parent[*node];
                    let nv = reached[node].then(|| snapped(-potential[node], 1e9));
                    let at = self.elements().copper[*copper].bbox;
                    let known = pins.entry(pin).or_insert_with(|| PinDrop {
                        pin: pin.clone(),
                        ua: *ua,
                        nv,
                        at,
                    });
                    known.ua = known.ua.max(*ua);
                    // One pad without copper is what counts.
                    if nv.is_none() || (known.nv.is_some() && nv > known.nv) {
                        (known.nv, known.at) = (nv, at);
                    }
                }
            }
            self.conductors(&net, &potential, &reached, &mut most);
            let drawn = self.patches(&net, &potential, &reached);
            if case == 0 {
                patches = drawn;
            } else {
                for (known, new) in patches.iter_mut().zip(drawn) {
                    known.nv = known.nv.max(new.nv);
                    known.density = known.density.max(new.density);
                }
            }
        }
        out.patches = thinned(patches);
        out.solved = true;
        out.pins = pins.into_values().collect();
        out.conductors = most.into_values().map(|m| m.conductor).collect();
        out.conductors
            .sort_by_key(|c| (std::cmp::Reverse(c.rise_mk), c.at.min, c.layer));
        out
    }

    /// Notes the most that flows through every track, via and neck.
    fn conductors(
        &self,
        net: &Net,
        potential: &[f64],
        reached: &[bool],
        most: &mut BTreeMap<(ConductorKind, usize), Most>,
    ) {
        let e = self.elements();
        let of = |n: usize| net.parent[n];
        let flows = |a: usize, b: usize, g: f64| {
            let (a, b) = (of(a), of(b));
            if reached[a] && reached[b] {
                (potential[a] - potential[b]) * g
            } else {
                0.0
            }
        };
        let mut note =
            |key: (ConductorKind, usize), section: &Section, at: Rect, layer: usize, copper: usize| {
                let rise = section.rise();
                if most.get(&key).is_some_and(|m| m.rise >= rise) {
                    return;
                }
                let c = &e.copper[copper];
                let conductor = Conductor {
                    kind: key.0,
                    item: item(self.board, &c.owner, c.net.as_ref()),
                    at,
                    layer,
                    ua: snapped(section.amperes, 1e6),
                    width: Nm(snapped(section.width, 1e9)),
                    density: snapped(section.amperes / (section.width * section.thick), 1e-3),
                    rise_mk: snapped(rise, 1e3),
                };
                most.insert(key, Most { rise, conductor });
            };
        for (a, b, g, way) in &net.ways {
            let amperes = flows(*a, *b, *g).abs();
            match *way {
                Way::Track { copper, a, b } => {
                    let c = &e.copper[copper];
                    let (Some((width, _)), Some(&layer)) = (&c.track, c.layers.first()) else {
                        continue;
                    };
                    let section = Section {
                        amperes,
                        width: width.0 as f64 * 1e-9,
                        thick: self.thick(layer),
                        cooling: self.cooling(layer),
                    };
                    let (min_x, max_x) = (a.x.min(b.x), a.x.max(b.x));
                    let (min_y, max_y) = (a.y.min(b.y), a.y.max(b.y));
                    let at = Rect {
                        min: Point2::new(min_x, min_y),
                        max: Point2::new(max_x, max_y),
                    };
                    let at = grow(&at, Nm(width.0 / 2));
                    note((ConductorKind::Track, copper), &section, at, layer, copper);
                }
                Way::Barrel { copper, upper } => {
                    let c = &e.copper[copper];
                    let Owner::Via { index } = c.owner else { continue };
                    let drill = self.board.vias.get(index).map_or(Nm::ZERO, |v| v.drill);
                    let area = barrel_section(drill);
                    let width = drill.0 as f64 * 1e-9;
                    let section = Section {
                        amperes,
                        width,
                        thick: area / width.max(1e-12),
                        cooling: Cooling::Inside,
                    };
                    note((ConductorKind::Via, copper), &section, c.bbox, upper, copper);
                }
            }
        }
        for (
            s,
            Layer {
                layer,
                sheet,
                cells,
                areas,
            },
        ) in net.sheets.iter().enumerate()
        {
            let square = net.square.get(layer).copied().unwrap_or(1.0);
            let necks = necks(sheet, cells, |k| {
                let f = &cells.faces[k];
                flows(f.nodes.0, f.nodes.1, cells.squares[k] / square)
            });
            let (thick, cooling) = (self.thick(*layer), self.cooling(*layer));
            let mut sections: Vec<(f64, Section, Rect)> = necks
                .into_iter()
                .map(|(amperes, width, at)| {
                    let section = Section {
                        amperes,
                        width,
                        thick,
                        cooling,
                    };
                    (section.rise(), section, at)
                })
                .collect();
            // The copper between a pad and the area around it, such as its spokes.
            let mut around: BTreeMap<usize, (f64, f64, Rect)> = BTreeMap::new();
            let pads: std::collections::BTreeSet<usize> =
                net.pins.values().flatten().map(|(_, n)| of(*n)).collect();
            for (terminal, beside, length, g) in &cells.contacts {
                if !pads.contains(&of(*terminal)) {
                    continue;
                }
                let amperes = flows(*terminal, *beside, g / square);
                let at = cells.cells[beside - cells.first];
                let width = *length as f64 * sheet.grain().0 as f64 * 1e-9;
                let of_pad = around.entry(of(*terminal)).or_insert((0.0, 0.0, at));
                of_pad.0 += amperes.abs();
                of_pad.1 += width;
                of_pad.2 = super::measure::union_box(&of_pad.2, &at);
            }
            for (amperes, width, at) in around.into_values() {
                let section = Section {
                    amperes,
                    width,
                    thick,
                    cooling,
                };
                sections.push((section.rise(), section, at));
            }
            sections.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut told: Vec<Rect> = Vec::new();
            for (_, section, at) in sections {
                if told.len() >= NECKS_OF_A_LAYER {
                    break;
                }
                let near = grow(&at, Nm(snapped(section.width, 1e9)));
                if told.iter().any(|t| super::index::touch(t, &near)) {
                    continue;
                }
                told.push(at);
                let middle = at.min.midpoint(at.max);
                let area = areas.iter().find(|i| e.copper[**i].shape.contains(middle));
                if let Some(&copper) = area.or(areas.first()) {
                    let place = s * NECKS_OF_A_LAYER + told.len() - 1;
                    note((ConductorKind::Neck, place), &section, at, *layer, copper);
                }
            }
        }
    }

    /// The same pieces in the same order for every case.
    fn patches(&self, net: &Net, potential: &[f64], reached: &[bool]) -> Vec<Patch> {
        let e = self.elements();
        let of = |n: usize| net.parent[n];
        let mut out = Vec::new();
        for (from, to, g, way) in &net.ways {
            let (from, to) = (of(*from), of(*to));
            let Way::Track { copper, a, b } = *way else {
                continue;
            };
            let c = &e.copper[copper];
            let (Some((width, _)), Some(&layer)) = (&c.track, c.layers.first()) else {
                continue;
            };
            if reached[from] && reached[to] {
                let amperes = ((potential[from] - potential[to]) * g).abs();
                let section = width.0 as f64 * 1e-9 * self.thick(layer);
                out.push(Patch {
                    layer,
                    a,
                    b,
                    width: Some(*width),
                    nv: snapped(-(potential[from] + potential[to]) / 2.0, 1e9),
                    density: snapped(amperes / section, 1e-3),
                });
            }
        }
        for Layer {
            layer, sheet, cells, ..
        } in &net.sheets
        {
            let square = net.square.get(layer).copied().unwrap_or(1.0);
            // The current through each node along both axes, half of what goes in and out.
            let mut through = vec![(0.0, 0.0); cells.middles.len()];
            for (f, g) in cells.faces.iter().zip(&cells.squares) {
                let (a, b) = (of(f.nodes.0), of(f.nodes.1));
                if !reached[a] || !reached[b] {
                    continue;
                }
                let amperes = (potential[a] - potential[b]) * g / square / 2.0;
                for node in [f.nodes.0, f.nodes.1] {
                    let sum = &mut through[node - cells.first];
                    if f.along_x {
                        sum.0 += amperes;
                    } else {
                        sum.1 += amperes;
                    }
                }
            }
            for (i, at) in cells.cells.iter().enumerate() {
                let node = of(cells.first + i);
                if !reached[node] {
                    continue;
                }
                let side = (at.max.x.0 - at.min.x.0).max(sheet.grain().0) as f64 * 1e-9;
                let amperes = math::hypot(through[i].0, through[i].1);
                out.push(Patch {
                    layer: *layer,
                    a: at.min,
                    b: at.max,
                    width: None,
                    nv: snapped(-potential[node], 1e9),
                    density: snapped(amperes / (side * self.thick(*layer)), 1e-3),
                });
            }
        }
        out
    }
}

/// Whether the cells may lie in no more squares of a pitch than are drawn. Neighbours in a row come one after the other,
/// so what can be counted without sorting is how many squares each row has.
fn are_few(cells: &[Patch], pitch: i64) -> bool {
    let square = |c: &Patch| (c.layer, c.a.x.0.div_euclid(pitch), c.a.y.0.div_euclid(pitch));
    let mut rows: BTreeMap<(usize, i64), usize> = BTreeMap::new();
    for row in cells.chunk_by(|a, b| a.layer == b.layer && a.a.y == b.a.y) {
        let own = row.chunk_by(|a, b| square(a) == square(b)).count();
        let (layer, _, y) = square(&row[0]);
        let most = rows.entry((layer, y)).or_default();
        *most = own.max(*most);
    }
    rows.values().sum::<usize>() <= MOST_PATCHES
}
/// Cells of areas side by side drawn as one, with the most of each, until no more than [`MOST_PATCHES`] are left.
fn thinned(patches: Vec<Patch>) -> Vec<Patch> {
    let (mut out, cells): (Vec<Patch>, Vec<Patch>) = patches.into_iter().partition(|p| p.width.is_some());
    if cells.len() <= MOST_PATCHES {
        out.extend(cells);
        return out;
    }
    let mut pitch = 100_000_i64;
    while pitch <= i64::MAX / 4 && !are_few(&cells, pitch) {
        pitch *= 2;
    }
    let mut squares: Vec<((usize, i64, i64), &Patch)> = Vec::with_capacity(cells.len());
    loop {
        squares.clear();
        squares.extend(cells.iter().map(|cell| {
            let (x, y) = (cell.a.x.0.div_euclid(pitch), cell.a.y.0.div_euclid(pitch));
            ((cell.layer, x, y), cell)
        }));
        squares.sort_unstable_by_key(|(key, _)| *key);
        let of_one = || squares.chunk_by(|a, b| a.0 == b.0);
        if of_one().count() <= MOST_PATCHES || pitch > i64::MAX / 4 {
            out.extend(of_one().filter_map(|cells| {
                cells.iter().map(|(_, cell)| **cell).reduce(|a, b| Patch {
                    a: Point2::new(a.a.x.min(b.a.x), a.a.y.min(b.a.y)),
                    b: Point2::new(a.b.x.max(b.b.x), a.b.y.max(b.b.y)),
                    nv: a.nv.max(b.nv),
                    density: a.density.max(b.density),
                    ..a
                })
            }));
            return out;
        }
        pitch *= 2;
    }
}

/// The cuts across the current in a sheet, each with its current, its width in metres and where it is: on every line of
/// cells the copper that hangs together and carries current to one side.
fn necks(sheet: &Sheet, cells: &Cells, flow: impl Fn(usize) -> f64) -> Vec<(f64, f64, Rect)> {
    let flows: Vec<f64> = (0..cells.faces.len()).map(flow).collect();
    // Along both axes through each node, to tell how slanted a cut is.
    let mut through = vec![(0.0_f64, 0.0_f64); cells.middles.len()];
    for (f, amperes) in cells.faces.iter().zip(&flows) {
        for node in [f.nodes.0, f.nodes.1] {
            let sum = &mut through[node - cells.first];
            if f.along_x {
                sum.0 += amperes;
            } else {
                sum.1 += amperes;
            }
        }
    }
    let grain = sheet.grain().0 as f64 * 1e-9;
    let density = |k: usize| {
        let pixels = cells.faces[k].pixels;
        flows[k] / ((pixels.1 - pixels.0) as f64 * grain)
    };
    let mut cuts: Vec<Cut> = Vec::new();
    let mut run: Vec<usize> = Vec::new();
    for k in 0..=cells.faces.len() {
        let goes_on = run.last().is_some_and(|last| {
            cells.faces.get(k).is_some_and(|f| {
                let l = &cells.faces[*last];
                (f.along_x, f.line, f.pixels.0) == (l.along_x, l.line, l.pixels.1)
                    && (flows[k] > 0.0) == (flows[*last] > 0.0)
            })
        });
        if !goes_on && !run.is_empty() {
            let dense = |k: &usize| density(*k).abs();
            let peak = run.iter().copied().max_by(|a, b| dense(a).total_cmp(&dense(b)));
            if let Some(peak) = peak.filter(|p| dense(p) > 0.0) {
                let least = dense(&peak) * STILL_NECK;
                let middle = run.iter().position(|k| *k == peak).unwrap_or(0);
                let from = run[..middle]
                    .iter()
                    .rposition(|k| dense(k) < least)
                    .map_or(0, |i| i + 1);
                let to = run[middle..].iter().position(|k| dense(k) < least);
                let of = &run[from..to.map_or(run.len(), |i| middle + i)];
                let amperes: f64 = of.iter().map(|k| flows[*k].abs()).sum();
                let (first, last) = (&cells.faces[of[0]], &cells.faces[of[of.len() - 1]]);
                let pixels = (first.pixels.0, last.pixels.1);
                // Summed over the cut: what flows in from both sides of a strip is not slanted.
                let sides = of.iter().flat_map(|k| <[usize; 2]>::from(cells.faces[*k].nodes));
                let (x, y) = sides
                    .map(|node| through[node - cells.first])
                    .fold((0.0, 0.0), |(x, y), (u, v)| (x + u, y + v));
                let across = if first.along_x { x } else { y };
                let slant = across.abs() / math::hypot(x, y).max(1e-30);
                cuts.push(Cut {
                    along_x: first.along_x,
                    line: first.line,
                    pixels,
                    amperes,
                    width: (pixels.1 - pixels.0) as f64 * grain * slant.max(ACROSS),
                    slant,
                });
            }
            run.clear();
        }
        if k < cells.faces.len() {
            run.push(k);
        }
    }
    spread(sheet, &cuts)
}

/// The cuts as sections of a long conductor that would get as warm. Its equation knows nothing of the copper at the ends of
/// a neck, which takes the heat of a short one: the heat of a cut therefore counts as the mean over the copper within its
/// own width before and behind it, and at least one cell. In a neck longer than that nothing changes; a sliver or the
/// corner of a pour is what its surroundings are.
fn spread(sheet: &Sheet, cuts: &[Cut]) -> Vec<(f64, f64, Rect)> {
    let grain = sheet.grain().0 as f64 * 1e-9;
    let mut lines: BTreeMap<(bool, usize), Vec<usize>> = BTreeMap::new();
    for (i, cut) in cuts.iter().enumerate() {
        lines.entry((cut.along_x, cut.line)).or_default().push(i);
    }
    let heat = |cut: &Cut| (cut.amperes / cut.width) * (cut.amperes / cut.width);
    let mut out = Vec::new();
    for cut in cuts.iter().filter(|c| c.slant >= ACROSS) {
        let own = snapped(cut.width / grain, 1.0);
        let reach = usize::try_from(own).unwrap_or(0).max(sheet.side());
        let near = (cut.along_x, cut.line.saturating_sub(reach))..=(cut.along_x, cut.line + reach);
        let (mut sum, mut count) = (0.0, 0.0);
        for on_line in lines.range(near).map(|(_, on_line)| on_line) {
            // Of several pieces beside it the densest: the heat has to go somewhere cooler.
            let beside = on_line
                .iter()
                .map(|i| &cuts[*i])
                .filter(|c| c.pixels.0 < cut.pixels.1 && cut.pixels.0 < c.pixels.1)
                .map(heat)
                .max_by(f64::total_cmp);
            if let Some(beside) = beside {
                sum += beside;
                count += 1.0;
            }
        }
        let density = math::sqrt(sum / count);
        let width = (cut.amperes / density).max(cut.width);
        out.push((
            cut.amperes,
            width,
            sheet.stretch(cut.along_x, cut.line, cut.pixels),
        ));
    }
    out
}

impl Currents for Laid<'_> {
    fn flow(&self, of: &NetFlow) -> Arc<NetDrop> {
        if let Some(known) = self.flows.borrow().get(of) {
            return Arc::clone(known);
        }
        let found = Arc::new(self.solve(of));
        self.flows.borrow_mut().insert(of.clone(), Arc::clone(&found));
        found
    }
}
