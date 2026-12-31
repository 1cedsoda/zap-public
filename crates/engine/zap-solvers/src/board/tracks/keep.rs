//! Copper the router chose, kept from one build to the next: how a wire is written in the lock ([`Wire`]) and how a
//! batch of requests keeps the wires that still fit ([`Keep`]).
//!
//! A wire stays if its request is the same (ends, widths, layers, clearance) and it keeps its clearance from what is on
//! the board now. The others are routed around those that stay. One that finds no way so may push some aside: exactly
//! those its best way without them runs into, which are then routed again too, and so on for a few rounds. The attempt
//! that leaves the fewest open wins, among equals the first, which changed the least.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use zap_base::num::{Decimal, Nm, Point2};
use zap_geom::board::distances::Distances;
use zap_geom::board::fingerprint::Fingerprint;
use zap_geom::layers::Stackup;
use zap_geom::sketch::Frame;

use super::relate::{EXCLUDED, Field};
use super::{JOIN, TO, why_text};
use crate::board::layout::mm;
use crate::route::geom::{asked_of, group_of};
use crate::route::{
    END, Edge, Obstacle, Piece, Problem, Request, Route, RouteVia, Router, Shape, Unrouted, ViaChoice,
};
use crate::solver::{Bounds, Conflict, Pin, Pins};

/// What rounding may take from a clearance.
const ROUNDING: i64 = 2;

/// A wire as the lock writes it: a text per layer it runs on, `L1: 0.25 1.2,3 4.5,3`, in millimetres and exact. A number
/// is the width from there on, a pair a point; where one text ends and the next begins is a via.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<String>", into = "Vec<String>")]
pub struct Wire {
    pieces: Vec<Run>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    layer: String,
    points: Vec<Point2>,
    /// Of each segment.
    widths: Vec<Nm>,
}

/// A length in millimetres without the unit.
fn number(v: Nm) -> String {
    mm(v).trim_end_matches("mm").to_owned()
}

fn length(text: &str) -> Option<Nm> {
    let value = Decimal::parse(text).ok()?.to_scaled_i128(6)?;
    Some(Nm(i64::try_from(value).ok()?))
}

impl From<Wire> for Vec<String> {
    fn from(wire: Wire) -> Vec<String> {
        let text = |run: &Run| {
            let mut out = format!("{}:", run.layer);
            let mut width = None;
            for (i, p) in run.points.iter().enumerate() {
                let next = i
                    .checked_sub(1)
                    .and_then(|i| run.widths.get(i))
                    .or(run.widths.first());
                if let Some(next) = next.filter(|w| width != Some(**w)) {
                    out.push_str(&format!(" {}", number(*next)));
                    width = Some(*next);
                }
                out.push_str(&format!(" {},{}", number(p.x), number(p.y)));
            }
            out
        };
        wire.pieces.iter().map(text).collect()
    }
}

impl TryFrom<Vec<String>> for Wire {
    type Error = &'static str;

    fn try_from(texts: Vec<String>) -> Result<Wire, &'static str> {
        let run = |text: &String| -> Option<Run> {
            let (layer, rest) = text.split_once(": ")?;
            let mut run = Run {
                layer: layer.to_owned(),
                points: Vec::new(),
                widths: Vec::new(),
            };
            let mut width = None;
            for word in rest.split(' ') {
                match word.split_once(',') {
                    Some((x, y)) => {
                        if !run.points.is_empty() {
                            run.widths.push(width?);
                        }
                        run.points.push(Point2::new(length(x)?, length(y)?));
                    }
                    None => width = Some(length(word).filter(|w| w.0 > 0)?),
                }
            }
            (!run.points.is_empty()).then_some(run)
        };
        let pieces: Option<Vec<Run>> = texts.iter().map(run).collect();
        pieces
            .filter(|p| !p.is_empty())
            .map(|pieces| Wire { pieces })
            .ok_or("a wire is written `L1: 0.25 1.2,3 4.5,3`")
    }
}

impl Wire {
    /// Its length on every layer, in nanometres.
    pub fn length(&self) -> f64 {
        let runs = self.pieces.iter().flat_map(|r| r.points.windows(2));
        runs.map(|w| distance(w[0], w[1])).sum()
    }

    /// The straight line between its ends.
    pub fn direct(&self) -> f64 {
        let first = self.pieces.first().and_then(|r| r.points.first());
        let last = self.pieces.last().and_then(|r| r.points.last());
        first.zip(last).map_or(0.0, |(a, b)| distance(*a, *b))
    }

    pub fn vias(&self) -> usize {
        self.pieces.len().saturating_sub(1)
    }

    /// The wire carried along by `by`.
    pub(crate) fn carried(&self, by: &Frame) -> Option<Wire> {
        let mut out = self.clone();
        for run in &mut out.pieces {
            for p in &mut run.points {
                *p = by.apply_point(*p)?;
            }
        }
        Some(out)
    }
    pub(super) fn of(route: &Route, stackup: &Stackup) -> Option<Wire> {
        let run = |piece: &Piece| {
            Some(Run {
                layer: stackup.layer(piece.layer)?.name.clone(),
                points: piece.points.clone(),
                widths: (1..piece.points.len())
                    .map(|i| piece.widths.get(i - 1).copied().unwrap_or(route.width))
                    .collect(),
            })
        };
        let pieces = route.pieces.iter().map(run).collect::<Option<Vec<Run>>>()?;
        (!pieces.is_empty()).then_some(Wire { pieces })
    }

    /// On the layers of `stackup`; `None` when it lacks one, or the pieces do not meet.
    pub(super) fn route(&self, stackup: &Stackup, width: Nm) -> Option<Route> {
        let piece = |run: &Run| {
            Some(Piece {
                layer: stackup.index_of(&run.layer)?,
                points: run.points.clone(),
                widths: run.widths.clone(),
            })
        };
        let pieces = self.pieces.iter().map(piece).collect::<Option<Vec<Piece>>>()?;
        let vias = pieces
            .windows(2)
            .map(|w| {
                let (at, next) = (w[0].points.last()?, w[1].points.first()?);
                (at == next).then_some(RouteVia {
                    at: *at,
                    from: w[0].layer,
                    to: w[1].layer,
                })
            })
            .collect::<Option<Vec<RouteVia>>>()?;
        Some(Route { pieces, vias, width })
    }
}

/// What a batch does with the pins.
#[derive(Clone, Debug)]
pub(crate) enum Mode {
    /// Keeps what fits and routes the rest.
    Solve { bounds: Bounds, rounds: u32 },
    /// Lays what is pinned and asks no router.
    Lay,
    /// Lays what is pinned and notes what breaks a bound.
    Check,
}

/// The pins during one pass over a board.
#[derive(Debug)]
pub(crate) struct Keep<'p> {
    pub previous: Option<&'p Pins<Wire>>,
    pub mode: Mode,
    /// The wires of this pass.
    pub found: Pins<Wire>,
    pub conflicts: Vec<Conflict>,
    pub derivation: Vec<String>,
}

/// What was asked for a wire, as a hash.
pub(super) fn asked(request: &Request, stackup: &Stackup) -> String {
    let names = |layers: &[usize]| -> Vec<&str> {
        layers
            .iter()
            .filter_map(|l| Some(stackup.layer(*l)?.name.as_str()))
            .collect()
    };
    let via = match &request.via {
        Some(rule) => format!("Some({})", rule.said()),
        None => "None".to_owned(),
    };
    let mut all = Fingerprint::new();
    all.debug(&(
        request.from,
        request.to,
        request.width,
        request.clearance,
        request.neck,
    ))
    .debug(&(
        names(&request.from_layers),
        names(&request.to_layers),
        names(&request.layers),
        names(&request.confined),
    ))
    .debug(&format_args!("{via}"));
    format!("{:016x}", all.finish() >> 64)
}

/// The same copper from its other end.
fn turn(mut route: Route) -> Route {
    route.pieces.reverse();
    for piece in &mut route.pieces {
        piece.points.reverse();
        piece.widths.reverse();
    }
    route.vias.reverse();
    for via in &mut route.vias {
        std::mem::swap(&mut via.from, &mut via.to);
    }
    route
}
/// Why a pinned wire is not there. The reasons are texts in the lock.
fn reason(why: &str) -> Unrouted {
    if why.starts_with(EXCLUDED) {
        return Unrouted::Relations(why.to_owned());
    }
    [Unrouted::NoPath, Unrouted::OutsideOutline]
        .into_iter()
        .find(|u| why_text(u) == why)
        .unwrap_or_else(|| {
            let digits: String = why.chars().filter(char::is_ascii_digit).collect();
            digits
                .parse()
                .map_or(Unrouted::NoPath, |cells| Unrouted::TooLarge { cells })
        })
}

/// A wire on the board while a batch is decided.
#[derive(Clone)]
struct Laid<'r> {
    request: &'r Request,
    route: Route,
}

/// The vias of a route with their copper.
pub(super) fn vias_of<'r>(
    request: &'r Request,
    route: &'r Route,
) -> impl Iterator<Item = (Point2, &'r ViaChoice)> {
    let rule = request.via.as_ref();
    let vias = route.vias.iter();
    vias.filter_map(move |v| Some((v.at, rule?.between(v.at, v.from, v.to)?)))
}

/// The copper of a route as obstacles, on those of the layers `copper` it has some on.
pub(super) fn obstacles(request: &Request, route: &Route, copper: &[usize]) -> Vec<Obstacle> {
    let net = request.nets.first();
    let mut out = Vec::new();
    let mut add = |layer: usize, a: Point2, b: Point2, width: Nm| {
        out.push(Obstacle {
            layer,
            net: net.cloned(),
            shape: Shape::Segment {
                a,
                b,
                half_width: Nm(width.0 / 2),
            },
            pad: false,
            vias_only: false,
            clearance: request.clearance,
        });
    };
    for piece in &route.pieces {
        for (i, w) in piece.points.windows(2).enumerate() {
            add(
                piece.layer,
                w[0],
                w[1],
                piece.widths.get(i).copied().unwrap_or(route.width),
            );
        }
    }
    for (at, via) in vias_of(request, route) {
        for layer in copper.iter().filter(|l| (via.from..=via.to).contains(l)) {
            add(*layer, at, at, via.diameter);
        }
    }
    out
}

fn distance(a: Point2, b: Point2) -> f64 {
    zap_base::num::math::hypot((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64)
}

/// The segments of a route as (layer, a, b, half width, near an end), cut where the ends stop being near.
fn stretches(route: &Route) -> Vec<(usize, Point2, Point2, i64, bool)> {
    let total: f64 = route.length();
    let end = END.0 as f64;
    let mut out = Vec::new();
    let mut walked = 0.0;
    for piece in &route.pieces {
        for (i, w) in piece.points.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            let len = distance(a, b);
            let half = piece.widths.get(i).copied().unwrap_or(route.width).0 / 2;
            let at = |s: f64| -> Point2 {
                let f = if len > 0.0 {
                    ((s - walked) / len).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let on = |p: Nm, q: Nm| {
                    let step = f * (q.0 - p.0) as f64;
                    Nm(p.0 + zap_base::num::round::round_f64_to_i64(step).unwrap_or(0))
                };
                Point2::new(on(a.x, b.x), on(a.y, b.y))
            };
            let mut cuts = vec![a];
            for s in [end, total - end] {
                if s > walked && s < walked + len {
                    cuts.push(at(s));
                }
            }
            if let [_, first, second] = cuts[..]
                && distance(a, second) < distance(a, first)
            {
                cuts.swap(1, 2);
            }
            cuts.push(b);
            let mut done = walked;
            for c in cuts.windows(2) {
                let middle = done + distance(c[0], c[1]) / 2.0;
                out.push((
                    piece.layer,
                    c[0],
                    c[1],
                    half,
                    middle < end || middle > total - end,
                ));
                done += distance(c[0], c[1]);
            }
            walked += len;
        }
    }
    out
}

/// What a wire is too close to.
pub(super) struct Tight {
    what: String,
    /// The gap that is there and the one asked for, where it is a matter of a gap.
    gap: Option<(Nm, Nm)>,
}

impl std::fmt::Display for Tight {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Tight { what, gap } = self;
        match gap {
            Some((there, asked)) => {
                write!(
                    f,
                    "it is {} from {what}, {} are asked for",
                    mm(*there),
                    mm(*asked)
                )
            }
            None => f.write_str(what),
        }
    }
}

/// The largest gap up to `asked` that `keeps`, to a micrometre.
fn widest(asked: i64, keeps: impl Fn(i64) -> bool) -> Nm {
    let (mut low, mut high) = (0, asked / 1000);
    while low < high {
        let middle = (low + high + 1) / 2;
        match keeps(middle * 1000) {
            true => low = middle,
            false => high = middle - 1,
        }
    }
    Nm(low * 1000)
}

/// Where the wire breaks its clearance to one of `others` or to the edge, or a via the distance between holes.
pub(super) fn blocked(
    request: &Request,
    route: &Route,
    others: &[Obstacle],
    edge: Option<&Edge<'_>>,
    copper: &[usize],
    distances: Option<&Distances>,
) -> Option<Tight> {
    let own = group_of(distances, &request.nets);
    let stretches = stretches(route);
    let choices: Vec<(Point2, &ViaChoice)> = vias_of(request, route).collect();
    let bare = |what: &str| {
        Some(Tight {
            what: what.to_owned(),
            gap: None,
        })
    };
    if choices.len() != route.vias.len() {
        return bare("no such via can be made here any more");
    }
    let vias: Vec<(Point2, i64)> = choices.iter().map(|(at, v)| (*at, v.diameter.0 / 2)).collect();
    for other in others {
        if other.net.as_ref().is_some_and(|n| request.nets.contains(n)) {
            continue;
        }
        if other.vias_only {
            let inside = |(at, r): &(Point2, i64)| other.shape.within(*at, Nm((r - ROUNDING).max(0)));
            if vias.iter().any(inside) {
                return bare("it has a via where none is allowed");
            }
            continue;
        }
        let asked = asked_of(distances, own, other);
        let clearance = request.clearance.max(other.clearance).max(asked.straight).0;
        let widest_half = stretches
            .iter()
            .map(|s| s.3)
            .chain(vias.iter().map(|v| v.1))
            .max()
            .unwrap_or(0);
        let Some((lo, hi)) = other.shape.bounds(Nm(widest_half + clearance)) else {
            continue;
        };
        let apart = |a: Point2, b: Point2| {
            a.x.max(b.x) < lo.x || a.x.min(b.x) > hi.x || a.y.max(b.y) < lo.y || a.y.min(b.y) > hi.y
        };
        let keeps = |clearance: i64| {
            let touches = stretches.iter().any(|(layer, a, b, half, near)| {
                let gap = if *near { 0 } else { clearance };
                *layer == other.layer
                    && !apart(*a, *b)
                    && other
                        .shape
                        .segment_within(*a, *b, Nm((half + gap - ROUNDING).max(0)))
            });
            let drilled = copper.contains(&other.layer)
                && choices.iter().any(|(at, via)| {
                    let reach = via.diameter.0 / 2 + clearance - ROUNDING;
                    (via.from..=via.to).contains(&other.layer)
                        && !apart(*at, *at)
                        && other.shape.within(*at, Nm(reach.max(0)))
                });
            !touches && !drilled
        };
        if !keeps(clearance) {
            let kind = if other.pad { "a pad" } else { "copper" };
            let what = match &other.net {
                Some(net) => format!("{kind} of `{net}`"),
                None => format!("{kind} of no net"),
            };
            return Some(Tight {
                what,
                gap: Some((widest(clearance, keeps), Nm(clearance))),
            });
        }
        if asked.surface.0 > clearance
            && let Some(distances) = distances
        {
            let there = other.shape.prepared();
            let creeps = |a: Point2, b: Point2, half: i64| {
                let own = Shape::Segment {
                    a,
                    b,
                    half_width: Nm(half),
                };
                distances.is_near(asked, &own.prepared(), &there, Nm(-ROUNDING))
            };
            if stretches
                .iter()
                .any(|(layer, a, b, half, near)| *layer == other.layer && !near && creeps(*a, *b, *half))
                || copper.contains(&other.layer)
                    && choices.iter().any(|(at, via)| {
                        (via.from..=via.to).contains(&other.layer) && creeps(*at, *at, via.diameter.0 / 2)
                    })
            {
                return bare(
                    "the way along the surface to other copper is too short for the voltage between them",
                );
            }
        }
    }
    // Between two wires there is no edge to look at.
    let edge = edge?;
    let asked = edge.clearance.0;
    let keeps = |gap: i64| {
        let on = |a: Point2, b: Point2, r: i64| edge.allows(a, b, Nm(r - ROUNDING));
        stretches
            .iter()
            .all(|(_, a, b, half, near)| on(*a, *b, half + if *near { 0 } else { gap }))
            && vias.iter().all(|(at, r)| on(*at, *at, r + gap))
    };
    (!keeps(asked)).then(|| Tight {
        what: "the edge of the board".to_owned(),
        gap: Some((widest(asked, keeps), Nm(asked))),
    })
}

/// Why two wires cannot both be there.
fn clash(a: &Laid<'_>, b: &Laid<'_>, copper: &[usize], distances: Option<&Distances>) -> Option<Tight> {
    let holes = |of: &Laid<'_>| of.request.via.as_ref().map_or(0, |v| v.spacing.0);
    let spacing = i128::from(holes(a).max(holes(b)) - ROUNDING).max(0);
    let holes_close = a.route.vias.iter().any(|v| {
        b.route.vias.iter().any(|w| {
            let (dx, dy) = (i128::from(v.at.x.0 - w.at.x.0), i128::from(v.at.y.0 - w.at.y.0));
            // Wires of one net may share a via.
            v.at != w.at && dx * dx + dy * dy < spacing * spacing
        })
    });
    if holes_close {
        return Some(Tight {
            what: "its via is too close to another via".to_owned(),
            gap: None,
        });
    }
    if a.request.nets.iter().any(|n| b.request.nets.contains(n)) {
        return None;
    }
    let on = |x: &Laid<'_>, y: &Laid<'_>| {
        let others = obstacles(y.request, &y.route, copper);
        blocked(x.request, &x.route, &others, None, copper, distances)
    };
    on(a, b).or_else(|| on(b, a))
}

/// The board one batch is routed on.
pub(super) struct Place<'a> {
    pub edge: Edge<'a>,
    pub obstacles: &'a [Obstacle],
    pub distances: Option<&'a Distances>,
    pub stackup: &'a Stackup,
    pub router: &'a dyn Router,
}

impl Place<'_> {
    /// Why a wire cannot be here, beside the copper that is there already.
    fn blocked(&self, request: &Request, route: &Route, copper: &[usize]) -> Option<Tight> {
        blocked(
            request,
            route,
            self.obstacles,
            Some(&self.edge),
            copper,
            self.distances,
        )
    }
}

type Outcome = Result<Route, Unrouted>;

fn field<'f>(place: &Place<'f>, problem: Problem<'f>, copper: &'f [usize]) -> Field<'f> {
    Field {
        router: place.router,
        problem,
        copper,
    }
}

impl Keep<'_> {
    pub fn new(previous: Option<&Pins<Wire>>, mode: Mode) -> Keep<'_> {
        Keep {
            previous,
            mode,
            found: Pins::default(),
            conflicts: Vec::new(),
            derivation: Vec::new(),
        }
    }

    /// The pinned wire `name` if the same was asked for; `Err` with the reason it was pinned without one.
    fn pinned(&self, name: &str, request: &Request, place: &Place<'_>) -> Option<Outcome> {
        let found = self
            .held(name, &asked(request, place.stackup), request.width, place.stackup)
            .or_else(|| self.held_from_the_other_end(name, request, place.stackup))?;
        // The router stops on its grid as soon as it is on the pad.
        let meets = |at: Point2, wanted: Point2| {
            at == wanted
                || place.obstacles.iter().any(|o| {
                    o.pad
                        && o.net.as_ref().is_some_and(|n| request.nets.contains(n))
                        && o.shape.within(at, Nm(1))
                        && o.shape.within(wanted, Nm(1))
                })
        };
        let ends = |route: &Route| -> Option<bool> {
            let first = route.pieces.first()?.points.first()?;
            let last = route.pieces.last()?.points.last()?;
            Some(meets(*first, request.from) && meets(*last, request.to))
        };
        match &found {
            Ok(route) if ends(route) != Some(true) => None,
            _ => Some(found),
        }
    }

    /// A link runs from the pin that comes first by name, so a renamed part may turn it round.
    fn held_from_the_other_end(&self, name: &str, request: &Request, stackup: &Stackup) -> Option<Outcome> {
        let kind = if name.starts_with(JOIN) { JOIN } else { "" };
        let (a, b) = name.strip_prefix(kind)?.split_once(TO)?;
        let turned = Request {
            from: request.to,
            to: request.from,
            from_layers: request.to_layers.clone(),
            to_layers: request.from_layers.clone(),
            ..request.clone()
        };
        let name = format!("{kind}{b}{TO}{a}");
        let found = self.held(&name, &asked(&turned, stackup), request.width, stackup)?;
        Some(found.map(turn))
    }
    /// The pinned wire `name` where the hash of what was asked for is `asked`.
    pub(super) fn held(&self, name: &str, asked: &str, width: Nm, stackup: &Stackup) -> Option<Outcome> {
        let pin = self.previous?.items.get(name).filter(|p| p.asked == asked)?;
        match (&pin.result, &pin.unsolved) {
            (Some(wire), _) => wire.route(stackup, width).map(Ok),
            (None, Some(why)) => Some(Err(reason(why))),
            (None, None) => None,
        }
    }

    /// The names of the pinned items that begin with `kind`.
    pub(super) fn names(&self, kind: &str) -> Vec<String> {
        let names = self.previous.iter().flat_map(|p| p.items.keys());
        names.filter(|n| n.starts_with(kind)).cloned().collect()
    }
    pub(super) fn note(&mut self, item: &str, why: &str) {
        self.conflicts.push(Conflict {
            item: item.to_owned(),
            why: why.to_owned(),
        });
    }

    fn record(&mut self, name: &str, request: &Request, outcome: &Outcome, stackup: &Stackup) {
        self.put(name, asked(request, stackup), outcome, stackup);
    }

    pub(super) fn put(&mut self, name: &str, asked: String, outcome: &Outcome, stackup: &Stackup) {
        let pin = match outcome {
            Ok(route) => match Wire::of(route, stackup) {
                Some(wire) => Pin::solved(asked, wire),
                None => return,
            },
            Err(why) => Pin::unsolved(asked, why_text(why)),
        };
        self.found.items.insert(name.to_owned(), pin);
    }
    /// The routes of `requests`, called `names`, in their order.
    pub(super) fn batch(
        &mut self,
        place: &Place<'_>,
        names: &[String],
        requests: &[Request],
    ) -> Vec<Outcome> {
        let copper = place.stackup.copper();
        let pinned: Vec<Option<Outcome>> = names
            .iter()
            .zip(requests)
            .map(|(name, r)| self.pinned(name, r, place))
            .collect();
        let (bounds, rounds) = match self.mode.clone() {
            Mode::Solve { bounds, rounds } => (bounds, rounds),
            Mode::Lay => {
                return pinned
                    .into_iter()
                    .map(|p| p.unwrap_or(Err(Unrouted::Waiting)))
                    .collect();
            }
            Mode::Check => {
                let mut laid: Vec<Laid<'_>> = Vec::new();
                for ((name, request), outcome) in names.iter().zip(requests).zip(&pinned) {
                    match outcome {
                        None => self.note(name, "it is not routed"),
                        Some(Err(_)) => {}
                        Some(Ok(route)) => {
                            let new = Laid {
                                request,
                                route: route.clone(),
                            };
                            let beside =
                                || laid.iter().find_map(|l| clash(&new, l, &copper, place.distances));
                            let tight = place.blocked(request, route, &copper).or_else(beside);
                            if let Some(tight) = tight {
                                self.note(name, &tight.to_string());
                            }
                            laid.push(new);
                        }
                    }
                }
                return pinned
                    .into_iter()
                    .map(|p| p.unwrap_or(Err(Unrouted::Waiting)))
                    .collect();
            }
        };

        let alone = Problem {
            edge: place.edge,
            distances: place.distances,
            obstacles: place.obstacles,
        };
        // Who stays: in the order the router takes them, each beside those before it.
        let mut order: Vec<usize> = (0..requests.len()).collect();
        order.sort_by_key(|i| (std::cmp::Reverse(requests[*i].priority), *i));
        let mut kept: BTreeMap<usize, Laid<'_>> = BTreeMap::new();
        for i in order {
            let Some(Ok(route)) = &pinned[i] else { continue };
            let new = Laid {
                request: &requests[i],
                route: route.clone(),
            };
            let fits = place.blocked(new.request, route, &copper).is_none()
                && field(place, alone, &copper).is_kept(new.request, route)
                && !kept
                    .values()
                    .any(|l| clash(&new, l, &copper, place.distances).is_some());
            if fits || !bounds.allows(&names[i]) {
                kept.insert(i, new);
            }
        }
        let wanted = |i: &usize| !kept.contains_key(i) && bounds.allows(&names[*i]);
        let free: BTreeSet<usize> = (0..requests.len()).filter(wanted).collect();
        let route = |kept: &BTreeMap<usize, Laid<'_>>, free: &BTreeSet<usize>| -> BTreeMap<usize, Outcome> {
            let mut all = place.obstacles.to_vec();
            for l in kept.values() {
                all.extend(obstacles(l.request, &l.route, &copper));
            }
            let problem = Problem {
                edge: place.edge,
                distances: place.distances,
                obstacles: &all,
            };
            let batch: Vec<Request> = free.iter().map(|i| requests[*i].clone()).collect();
            let found = field(place, problem, &copper).route_all(&batch);
            let mut out = BTreeMap::new();
            for (i, outcome) in free.iter().zip(found) {
                // What the router cannot see: the holes of the wires that stay, those of its own net included.
                let outcome = outcome.and_then(|route| {
                    let new = Laid {
                        request: &requests[*i],
                        route,
                    };
                    match kept
                        .values()
                        .any(|l| clash(&new, l, &copper, place.distances).is_some())
                    {
                        true => Err(Unrouted::NoPath),
                        false => Ok(new.route),
                    }
                });
                out.insert(*i, outcome);
            }
            out
        };
        let open = |found: &BTreeMap<usize, Outcome>| -> Vec<usize> {
            found
                .iter()
                .filter(|(_, o)| o.is_err())
                .map(|(i, _)| *i)
                .collect()
        };
        let mut best = (kept.clone(), route(&kept, &free));
        let (mut kept, mut free, mut failing) = (kept, free, open(&best.1));
        for _ in 0..rounds {
            if failing.is_empty() || kept.is_empty() {
                break;
            }
            let mut aside: BTreeSet<usize> = BTreeSet::new();
            for i in &failing {
                if let Some(Ok(route)) = field(place, alone, &copper).route_all(&requests[*i..=*i]).pop() {
                    let new = Laid {
                        request: &requests[*i],
                        route,
                    };
                    let in_the_way = kept.iter().filter(|(k, _)| bounds.allows(&names[**k]));
                    aside.extend(
                        in_the_way
                            .filter(|(_, l)| clash(&new, l, &copper, place.distances).is_some())
                            .map(|(k, _)| *k),
                    );
                }
            }
            if aside.is_empty() {
                break;
            }
            let told: Vec<&str> = aside.iter().map(|i| names[*i].as_str()).collect();
            self.derivation
                .push(format!("made room with {}", told.join(", ")));
            kept.retain(|i, _| !aside.contains(i));
            free.extend(aside);
            let found = route(&kept, &free);
            failing = open(&found);
            if failing.len() < open(&best.1).len() {
                best = (kept.clone(), found);
            }
        }
        let (kept, found) = best;
        let mut out = Vec::with_capacity(requests.len());
        for (i, (name, request)) in names.iter().zip(requests).enumerate() {
            let outcome = match (kept.get(&i), found.get(&i)) {
                (Some(l), _) => Ok(l.route.clone()),
                (None, Some(outcome)) => outcome.clone(),
                // Not asked for: whatever is pinned stays pinned, laid or not.
                (None, None) => {
                    if let Some(pin) = self.previous.and_then(|p| p.items.get(name)) {
                        self.found.items.insert(name.clone(), pin.clone());
                    }
                    out.push(Err(Unrouted::Waiting));
                    continue;
                }
            };
            self.record(name, request, &outcome, place.stackup);
            out.push(outcome);
        }
        out
    }
    /// The pinned wire `name` beside what is there, for a wire that no batch asks for: `request` says what it has to
    /// keep to, `asked` what it was made for. `None` where it cannot stay.
    pub(super) fn lay(
        &mut self,
        place: &Place<'_>,
        name: &str,
        asked: &str,
        request: &Request,
    ) -> Option<Outcome> {
        let outcome = self.held(name, asked, request.width, place.stackup)?;
        if let Ok(route) = &outcome {
            let copper = place.stackup.copper();
            if let Some(tight) = place.blocked(request, route, &copper) {
                match &self.mode {
                    Mode::Check => self.note(name, &tight.to_string()),
                    Mode::Solve { bounds, .. } if bounds.allows(name) => return None,
                    _ => {}
                }
            }
        }
        if matches!(self.mode, Mode::Solve { .. }) {
            self.put(name, asked.to_owned(), &outcome, place.stackup);
        }
        Some(outcome)
    }
}
