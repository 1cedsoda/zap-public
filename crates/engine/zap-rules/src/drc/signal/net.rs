//! The copper of one net as a graph: from pin to pin along the centre lines of its tracks and down its vias.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use zap_base::num::{Nm, Point2};
use zap_geom::board::measure::Owner;
use zap_geom::poly::Rect;
use zap_model::Path;

use super::super::elements::Elements;
use super::super::index::Grid;
use super::super::measure::{CELL, shares_layer, touches};
use super::{along, distance, middle, rounded};

/// What an edge of the graph is.
#[derive(Clone, Copy, Debug)]
pub(super) enum Way {
    /// A piece of segment `segment` of the track `copper`, as fractions of it.
    Track {
        copper: usize,
        segment: usize,
        from: f64,
        to: f64,
    },
    /// The barrel of a plated hole between two layers.
    Barrel { copper: usize, from: usize, to: usize },
    /// Copper that touches.
    Joint,
}

#[derive(Debug)]
struct Edge {
    to: usize,
    length: i64,
    way: Way,
}

/// The nodes and edges of the copper of a net.
#[derive(Debug, Default)]
pub(super) struct NetGraph {
    edges: Vec<Vec<Edge>>,
    /// The nodes of each pin: one for each of its pads, a single one where the part joins them.
    pins: BTreeMap<Path, Vec<usize>>,
}

/// A way through the copper.
#[derive(Debug, Default)]
pub(super) struct Walk {
    pub length: i64,
    pub ways: Vec<Way>,
    /// It reaches both of its ends.
    pub whole: bool,
}

/// The point of a polyline nearest to `p`: its segment, how far along it, and the distance.
fn nearest(points: &[Point2], p: Point2) -> Option<(usize, f64, f64)> {
    let mut best: Option<(usize, f64, f64)> = None;
    for (i, w) in points.windows(2).enumerate() {
        let d = ((w[1].x.0 - w[0].x.0) as f64, (w[1].y.0 - w[0].y.0) as f64);
        let to = ((p.x.0 - w[0].x.0) as f64, (p.y.0 - w[0].y.0) as f64);
        let square = d.0 * d.0 + d.1 * d.1;
        let t = if square < 0.5 {
            0.0
        } else {
            ((to.0 * d.0 + to.1 * d.1) / square).clamp(0.0, 1.0)
        };
        let far = distance(along(w[0], w[1], t), p);
        if best.is_none_or(|(_, _, b)| far < b) {
            best = Some((i, t, far));
        }
    }
    best
}

/// Where two polylines cross, as a place on each.
fn crossing(a: &[Point2], b: &[Point2]) -> Option<((usize, f64), (usize, f64))> {
    for (i, s) in a.windows(2).enumerate() {
        for (j, t) in b.windows(2).enumerate() {
            let float = |p: Point2, q: Point2| ((q.x.0 - p.x.0) as f64, (q.y.0 - p.y.0) as f64);
            let (d, e, to) = (float(s[0], s[1]), float(t[0], t[1]), float(s[0], t[0]));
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

/// The graph while it is made.
struct Making<'e> {
    e: &'e Elements,
    graph: NetGraph,
    /// The nodes on each track by where they are.
    taps: BTreeMap<usize, Vec<(usize, f64, usize)>>,
    /// The node of each layer of anything that is no track.
    layers: BTreeMap<(usize, usize), usize>,
}

impl Making<'_> {
    fn node(&mut self) -> usize {
        self.graph.edges.push(Vec::new());
        self.graph.edges.len() - 1
    }

    fn join(&mut self, a: usize, b: usize, length: i64, way: Way) {
        self.graph.edges[a].push(Edge { to: b, length, way });
        self.graph.edges[b].push(Edge { to: a, length, way });
    }

    fn tap(&mut self, track: usize, segment: usize, t: f64) -> usize {
        let node = self.node();
        self.taps.entry(track).or_default().push((segment, t, node));
        node
    }

    fn points(&self, i: usize) -> Option<&(Nm, Vec<Point2>)> {
        self.e.copper[i].track.as_ref()
    }

    /// Joins two pieces of copper that touch on `layer`.
    fn touch(&mut self, i: usize, j: usize, layer: usize) {
        let e = self.e;
        match (&e.copper[i].track, &e.copper[j].track) {
            (None, None) => {
                for layer in e.copper[i].layers.clone() {
                    let (a, b) = (self.layers.get(&(i, layer)), self.layers.get(&(j, layer)));
                    if let (Some(a), Some(b)) = (a.copied(), b.copied()) {
                        self.join(a, b, 0, Way::Joint);
                    }
                }
            }
            (Some(_), None) => self.land(i, j, layer),
            (None, Some(_)) => self.land(j, i, layer),
            (Some((w, a)), Some((v, b))) => {
                let reach = (w.0 + v.0) as f64 / 2.0 + 1.0;
                let mut joined = false;
                for (track, points, other, on) in [(i, a, j, b), (j, b, i, a)] {
                    let last = points.len().saturating_sub(2);
                    for (segment, t, end) in [(0, 0.0, points.first()), (last, 1.0, points.last())] {
                        let near = end.and_then(|p| nearest(on, *p)).filter(|n| n.2 <= reach);
                        let Some((k, s, far)) = near else { continue };
                        let (x, y) = (self.tap(track, segment, t), self.tap(other, k, s));
                        self.join(x, y, rounded(far), Way::Joint);
                        joined = true;
                    }
                }
                if !joined && let Some(((k, t), (l, s))) = crossing(a, b) {
                    let (x, y) = (self.tap(i, k, t), self.tap(j, l, s));
                    self.join(x, y, 0, Way::Joint);
                }
            }
        }
    }

    /// Joins a track to a pad, a via or an area: at the ends that lie in it, else where it comes nearest to the middle.
    fn land(&mut self, track: usize, other: usize, layer: usize) {
        let e = self.e;
        let Some(node) = self.layers.get(&(other, layer)).copied() else {
            return;
        };
        let Some((_, points)) = self.points(track).cloned() else {
            return;
        };
        let last = points.len().saturating_sub(2);
        let ends = [(0, 0.0, points.first()), (last, 1.0, points.last())];
        let mut joined = false;
        for (segment, t, end) in ends {
            if end.is_some_and(|p| e.copper[other].shape.contains(*p)) {
                let tap = self.tap(track, segment, t);
                self.join(tap, node, 0, Way::Joint);
                joined = true;
            }
        }
        if !joined && let Some((segment, t, _)) = nearest(&points, middle(&e.copper[other].bbox)) {
            let tap = self.tap(track, segment, t);
            self.join(tap, node, 0, Way::Joint);
        }
    }
}

impl NetGraph {
    /// The graph of the pieces `of` of one net; `barrel` is the length of a hole between two layers.
    pub fn new(e: &Elements, of: &[usize], barrel: impl Fn(usize, usize) -> Nm) -> NetGraph {
        NetGraph::between(e, of, &[], barrel)
    }

    /// The graph with places that count as pins, each where the tracks come nearest to it.
    pub fn between(
        e: &Elements,
        of: &[usize],
        places: &[(Path, Point2)],
        barrel: impl Fn(usize, usize) -> Nm,
    ) -> NetGraph {
        let mut making = Making {
            e,
            graph: NetGraph::default(),
            taps: BTreeMap::new(),
            layers: BTreeMap::new(),
        };
        for &i in of {
            let c = &e.copper[i];
            if let Some((_, points)) = &c.track {
                for k in 0..points.len().saturating_sub(1) {
                    making.tap(i, k, 0.0);
                }
                making.tap(i, points.len().saturating_sub(2), 1.0);
                continue;
            }
            let mut before: Option<(usize, usize)> = None;
            for &layer in &c.layers {
                let node = making.node();
                making.layers.insert((i, layer), node);
                if let Some((from, above)) = before {
                    let way = Way::Barrel {
                        copper: i,
                        from,
                        to: layer,
                    };
                    making.join(above, node, barrel(from, layer).0, way);
                }
                before = Some((layer, node));
            }
            // The lead of a part is on every layer of its pad. Another pad of the pin is a place of its own, or copper that
            // is missing between them would be found as a way through the part.
            if let Some(pin) = &c.pin {
                let known = making
                    .graph
                    .pins
                    .get(pin)
                    .and_then(|nodes| nodes.first())
                    .copied();
                let of_pin = known.filter(|_| e.joined.contains(pin)).unwrap_or_else(|| {
                    let node = making.node();
                    making.graph.pins.entry(pin.clone()).or_default().push(node);
                    node
                });
                for &layer in &c.layers {
                    if let Some(node) = making.layers.get(&(i, layer)).copied() {
                        making.join(of_pin, node, 0, Way::Joint);
                    }
                }
            }
        }
        for (name, at) in places {
            let mut best: Option<(f64, usize, usize, f64)> = None;
            for &i in of {
                let near = e.copper[i].track.as_ref().and_then(|(_, p)| nearest(p, *at));
                if let Some((segment, t, far)) = near
                    && best.is_none_or(|b| far < b.0)
                {
                    best = Some((far, i, segment, t));
                }
            }
            if let Some((_, track, segment, t)) = best {
                let node = making.tap(track, segment, t);
                making.graph.pins.insert(name.clone(), vec![node]);
            }
        }
        let boxes: Vec<Rect> = of.iter().map(|i| e.copper[*i].bbox).collect();
        for (a, b) in Grid::new(&boxes, Nm(1), CELL).pairs(&boxes, Nm(1)) {
            let (i, j) = (of[a], of[b]);
            let (x, y) = (&e.copper[i], &e.copper[j]);
            let Some(layer) = shares_layer(&x.layers, &y.layers) else {
                continue;
            };
            if touches((&x.shape, x.edges()), (&y.shape, y.edges())) {
                making.touch(i, j, layer);
            }
        }
        for (track, mut taps) in std::mem::take(&mut making.taps) {
            let Some((_, points)) = making.points(track).cloned() else {
                continue;
            };
            taps.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
            for pair in taps.windows(2) {
                let ((k, t, a), (l, s, b)) = (pair[0], pair[1]);
                // The start of a segment is the end of the one before it.
                let to = if l > k { 1.0 } else { s };
                let Some(ends) = points.get(k..=k + 1) else {
                    continue;
                };
                let length = distance(ends[0], ends[1]) * (to - t);
                let way = Way::Track {
                    copper: track,
                    segment: k,
                    from: t,
                    to,
                };
                making.join(a, b, rounded(length), way);
            }
        }
        making.graph
    }

    /// The shortest way from the nearest of `from` to every node: its length and the node and edge before each.
    fn reach(&self, from: &[usize]) -> Vec<Option<(i64, usize, Way)>> {
        let mut best: Vec<Option<(i64, usize, Way)>> = Vec::new();
        best.resize_with(self.edges.len(), || None);
        let mut queue: BinaryHeap<Reverse<(i64, usize)>> = BinaryHeap::new();
        for &from in from {
            if let Some(start) = best.get_mut(from) {
                *start = Some((0, from, Way::Joint));
                queue.push(Reverse((0, from)));
            }
        }
        while let Some(Reverse((so_far, at))) = queue.pop() {
            if best[at].is_none_or(|(b, ..)| b < so_far) {
                continue;
            }
            for edge in &self.edges[at] {
                let length = so_far.saturating_add(edge.length);
                if best[edge.to].is_none_or(|(b, ..)| length < b) {
                    best[edge.to] = Some((length, at, edge.way));
                    queue.push(Reverse((length, edge.to)));
                }
            }
        }
        best
    }

    /// The way between two pins. Without one it runs to the pin that is farthest from the other; the tracks of a net
    /// without a loop are a tree, in which that of the farthest from any pin is the longest there is.
    /// Of a pin on several pads the nearest counts, and no way leads through the part from one to another.
    pub fn walk(&self, from: Option<&Path>, to: Option<&Path>) -> Walk {
        let pin = |p: Option<&Path>| p.and_then(|p| self.pins.get(p)).cloned().unwrap_or_default();
        let ends = || self.pins.values().flatten();
        let farthest = |best: &[Option<(i64, usize, Way)>]| {
            let known = ends().filter_map(|n| Some((best[*n]?.0, Reverse(*n))));
            known.max().map(|(_, Reverse(n))| n)
        };
        let (from, to) = match (from, to) {
            (None, Some(_)) => (to, None),
            ends => ends,
        };
        let starts = match (from, ends().next()) {
            (Some(_), _) => pin(from),
            (None, Some(first)) => farthest(&self.reach(&[*first])).into_iter().collect(),
            (None, None) => Vec::new(),
        };
        if starts.is_empty() {
            return Walk::default();
        }
        let best = self.reach(&starts);
        let end = match to {
            Some(_) => {
                let known = pin(to).into_iter().filter_map(|n| Some((best[n]?.0, n)));
                known.min().map(|(_, n)| n)
            }
            None => farthest(&best),
        };
        let mut out = Walk::default();
        let Some(mut at) = end.filter(|n| best[*n].is_some()) else {
            return out;
        };
        out.length = best[at].map_or(0, |b| b.0);
        // Between two named pins the rest of the net may be open.
        out.whole = to.is_some() || ends().all(|n| best[*n].is_some());
        while !starts.contains(&at) {
            let Some((_, before, way)) = best[at] else { break };
            out.ways.push(way);
            at = before;
        }
        out
    }
}

impl Walk {
    /// The vias it goes through; the plated pads of parts are none.
    pub fn vias(&self, e: &Elements) -> usize {
        let through = self.ways.iter().filter_map(|w| match w {
            Way::Barrel { copper, .. } => Some(*copper),
            _ => None,
        });
        let through: BTreeSet<usize> = through.collect();
        let is_via = |i: &&usize| matches!(e.copper[**i].owner, Owner::Via { .. });
        through.iter().filter(is_via).count()
    }
}
