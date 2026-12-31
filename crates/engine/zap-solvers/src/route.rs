//! Routing behind a port (`docs/07-layout.typ`, "Track nodes": spans in `auto` mode are left to the
//! router). [`Router`] is the port: plain data in ([`Problem`], [`Request`]s), routes out ([`Route`]:
//! polylines per copper layer and the vias between them). The adapter here is [`GridRouter`]: A* over a
//! square grid in nanometres with 45° moves on every allowed layer and vias between layers, negotiated
//! congestion (PathFinder) so that a batch of requests shares the board without depending on the order it
//! is given in, and a smoothing pass that pulls routes taut. A better router (walkaround, push-and-shove,
//! topological) replaces it behind the same trait. Routing by hand, with the pointer, is the separate
//! geometric engine in [`interactive`].
//!
//! Geometry is integer: distances are compared squared in `i128`, so the same input gives the same routes
//! on every platform.

pub(crate) mod geom;
mod grid;
pub mod interactive;
mod memo;
mod raster;
pub mod related;
mod search;
mod smooth;

pub use geom::{Edge, Shape, dist_sq_point_segment, point_in_polygon, segment_clearance_ok};
pub use grid::{DEFAULT_PITCH, GridRouter, MAX_CELLS, NECK_REACH};
pub use memo::Memo;

use std::sync::Arc;

use zap_base::num::{Nm, Point2};
use zap_geom::board::distances::Distances;

/// How near its own ends a route may be closer to other copper than its clearance: a pad may itself lie that close to
/// its neighbour. The search and whoever checks a route later both go by it.
pub const END: Nm = Nm(250_000);

/// Copper the routes have to keep away from (unless it is on their net).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Obstacle {
    /// The copper layer (an index the caller chooses, the same as in [`Request::layers`]).
    pub layer: usize,
    /// The net; copper of a request's net is not an obstacle for it. `None` is copper of no net.
    pub net: Option<String>,
    pub shape: Shape,
    /// A pad: no via is put on it, not even by a route of its own net.
    pub pad: bool,
    /// An area where only vias are not allowed; tracks run through it. It stops every via, whatever the
    /// layer it is given on.
    pub vias_only: bool,
    /// The clearance this copper asks for itself; a route keeps the larger of it and its own.
    pub clearance: Nm,
}

impl Obstacle {
    /// A track of another net has to keep away from it.
    pub fn stops_tracks(&self) -> bool {
        !self.vias_only
    }
}

/// What every request on one board shares: its edge and the copper already there.
#[derive(Clone, Copy, Debug)]
pub struct Problem<'a> {
    pub edge: Edge<'a>,
    pub obstacles: &'a [Obstacle],
    /// What the voltages between nets ask for beyond the clearances.
    pub distances: Option<&'a Distances>,
}

/// A via a route may put down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ViaChoice {
    /// The first and the last layer it has copper on; it takes its room on every layer between them, also on those
    /// the route does not use there.
    pub from: usize,
    pub to: usize,
    pub drill: Nm,
    /// The copper diameter (the via keeps the request's clearance from other nets' copper).
    pub diameter: Nm,
    /// Drilled by laser.
    pub micro: bool,
}

/// The vias a route may put down to change layers.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ViaRule {
    /// In the order of preference among those that join as few layers.
    pub choices: Vec<ViaChoice>,
    /// Where the stackup or the fab allows others: there these alone.
    pub elsewhere: Vec<ViaArea>,
    /// What a via costs, in tenths of a grid pitch of track length.
    pub cost: u32,
    /// The least distance between the centres of two vias, of any nets (the drill's hole-to-hole rule).
    pub spacing: Nm,
}

/// A part of the board with vias of its own.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ViaArea {
    /// Simple polygons that cover it.
    pub pieces: Arc<[Vec<Point2>]>,
    pub choices: Vec<ViaChoice>,
}

impl ViaArea {
    pub fn contains(&self, p: Point2) -> bool {
        self.pieces.iter().any(|piece| point_in_polygon(p, piece))
    }
}

/// The one of `choices` that joins two layers with the least copper beyond them.
fn between(choices: &[ViaChoice], a: usize, b: usize) -> Option<&ViaChoice> {
    let (low, high) = (a.min(b), a.max(b));
    let covers = choices.iter().filter(|c| c.from <= low && high <= c.to);
    covers.min_by_key(|c| c.to - c.from)
}

impl ViaRule {
    /// The via at `at` that joins two layers with the least copper beyond them. The route reports the two layers
    /// ([`RouteVia`]); whoever draws it asks here for the via.
    pub fn between(&self, at: Point2, a: usize, b: usize) -> Option<&ViaChoice> {
        let area = self.elsewhere.iter().find(|area| area.contains(at));
        between(area.map_or(&self.choices, |area| &area.choices), a, b)
    }

    /// The vias of the whole board.
    pub fn all(&self) -> impl Iterator<Item = &ViaChoice> {
        let others = self.elsewhere.iter().flat_map(|area| &area.choices);
        self.choices.iter().chain(others)
    }

    /// The rule as text for the hash of what a wire was asked with. The only via of a standard fab, one through the whole
    /// board, reads as it did before there were others, so pinned wires keep. Where the areas lie is not part of it:
    /// a wire stays where its vias are still right.
    pub(crate) fn said(&self) -> String {
        let (cost, spacing) = (self.cost, self.spacing);
        match self.choices.as_slice() {
            [via] if !via.micro && self.elsewhere.is_empty() => {
                let diameter = via.diameter;
                format!(
                    "ViaRule {{ diameter: {diameter:?}, cost: {cost}, spacing: {spacing:?}, through: true }}"
                )
            }
            _ => {
                let others: Vec<_> = self.elsewhere.iter().map(|area| &area.choices).collect();
                format!("{:?} {others:?} {cost} {spacing:?}", self.choices)
            }
        }
    }
}

/// One connection to route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub from: Point2,
    pub to: Point2,
    /// The layers the route may start on (the copper at `from`: an SMD pad's side, every layer of a
    /// through-hole pad), at least one.
    pub from_layers: Vec<usize>,
    /// The layers the route may end on.
    pub to_layers: Vec<usize>,
    /// Further layers the route may use in between (through its vias; with `via: None` it stays on the
    /// layers of its ends).
    pub layers: Vec<usize>,
    pub via: Option<ViaRule>,
    /// The copper width; a bundle routes its centre line with the width of the whole group.
    pub width: Nm,
    /// The gap the copper keeps to other nets' copper.
    pub clearance: Nm,
    /// The nets the route belongs to: their copper is no obstacle (a bundle routes several at once).
    /// Requests of the same nets do not obstruct each other.
    pub nets: Vec<String>,
    /// Higher routes first and yields less to congestion (decoupling, short critical links); 0 is normal.
    pub priority: u32,
    /// A narrower width for when `width` cannot leave an end's pad (a power pin among fine-pitch pins):
    /// the route takes it within [`NECK_REACH`] of that end and its own width beyond
    /// ([`Piece::widths`]).
    pub neck: Option<Nm>,
    /// Layers the route only leaves its ends on: within [`NECK_REACH`] of the pad there.
    pub confined: Vec<usize>,
    /// What relations of tracks ask of it.
    pub related: related::Related,
}

impl Request {
    /// A request that stays on one layer.
    pub fn on_layer(
        from: Point2,
        to: Point2,
        layer: usize,
        width: Nm,
        clearance: Nm,
        nets: Vec<String>,
    ) -> Request {
        Request {
            from,
            to,
            from_layers: vec![layer],
            to_layers: vec![layer],
            layers: Vec::new(),
            via: None,
            width,
            clearance,
            nets,
            priority: 0,
            neck: None,
            confined: Vec::new(),
            related: related::Related::default(),
        }
    }

    /// Every layer the route may use, sorted.
    pub fn all_layers(&self) -> Vec<usize> {
        let extra: &[usize] = if self.via.is_some() { &self.layers } else { &[] };
        let mut all: Vec<usize> = self
            .from_layers
            .iter()
            .chain(&self.to_layers)
            .chain(extra)
            .copied()
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }
}

/// A run of a route on one layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub layer: usize,
    pub points: Vec<Point2>,
    /// The width of each segment (`points.len() - 1` entries): the route's width, or its neck near an end
    /// the full width cannot leave.
    pub widths: Vec<Nm>,
}

/// A via of a route, between the layers of the pieces it joins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteVia {
    pub at: Point2,
    pub from: usize,
    pub to: usize,
}

/// A routed connection: pieces in order from `from` to `to`; `vias[k]` joins `pieces[k]` and
/// `pieces[k + 1]` at the end of the first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub pieces: Vec<Piece>,
    pub vias: Vec<RouteVia>,
    /// The copper width: the request's (pieces may neck down near an end, see [`Piece::widths`]).
    pub width: Nm,
}

impl Piece {
    /// The piece split where its width changes: maximal runs of segments of one width, as `(width,
    /// points)`; a piece of one point is one run of `fallback` width.
    pub fn runs(&self, fallback: Nm) -> Vec<(Nm, Vec<Point2>)> {
        let mut out: Vec<(Nm, Vec<Point2>)> = Vec::new();
        for (k, w) in self.points.windows(2).enumerate() {
            let width = self.widths.get(k).copied().unwrap_or(fallback);
            match out.last_mut() {
                Some((rw, pts)) if *rw == width => pts.push(w[1]),
                _ => out.push((width, vec![w[0], w[1]])),
            }
        }
        if out.is_empty() && !self.points.is_empty() {
            out.push((fallback, self.points.clone()));
        }
        out
    }
}
impl Route {
    /// The points of every piece in order, without repeating the via points.
    pub fn points(&self) -> Vec<Point2> {
        let mut out: Vec<Point2> = Vec::new();
        for piece in &self.pieces {
            for p in &piece.points {
                if out.last() != Some(p) {
                    out.push(*p);
                }
            }
        }
        out
    }

    /// The length along every piece, in nanometres.
    pub fn length(&self) -> f64 {
        self.pieces
            .iter()
            .flat_map(|p| p.points.windows(2))
            .map(|w| zap_base::num::math::hypot((w[1].x.0 - w[0].x.0) as f64, (w[1].y.0 - w[0].y.0) as f64))
            .sum()
    }
}

/// Why a request has no route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unrouted {
    /// Every way from `from` to `to` is blocked (by obstacles, or by the routes of the other requests).
    NoPath,
    /// The grid over the outline would have more cells than the router allows.
    TooLarge { cells: u64 },
    /// An end lies outside the board outline.
    OutsideOutline,
    /// There are ways, but none that keeps the relations of the track: the text names those that exclude each other.
    Relations(String),
    /// Nobody has asked for a route since what it joins changed.
    Waiting,
}

/// The routing port.
pub trait Router {
    /// Routes for all `requests` at once, in their order: every route keeps its clearance to the
    /// obstacles, to the board edge and to the routes of the other nets. The answer depends on the set of
    /// requests, not on their order, and the same input always gives the same answer.
    fn route_all(&self, problem: &Problem<'_>, requests: &[Request]) -> Vec<Result<Route, Unrouted>>;

    /// [`Router::route_all`] with search results of earlier batches kept in `memo`: the same answer, found
    /// faster where little changed since. The default ignores the memo.
    fn route_all_memo(
        &self,
        problem: &Problem<'_>,
        requests: &[Request],
        memo: &mut Memo,
    ) -> Vec<Result<Route, Unrouted>> {
        let _ = memo;
        self.route_all(problem, requests)
    }

    /// One request alone.
    fn route(&self, problem: &Problem<'_>, request: &Request) -> Result<Route, Unrouted> {
        self.route_all(problem, std::slice::from_ref(request))
            .pop()
            .unwrap_or(Err(Unrouted::NoPath))
    }
}
