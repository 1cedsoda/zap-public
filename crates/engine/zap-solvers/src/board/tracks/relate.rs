//! Relations of tracks in the search (spec section 12.3): what `no_cross`, `apart`, `clearance`, `inside`, `outside` and
//! `follow` ask of the routes of automatic spans, and in which order tracks that name each other are routed.
//!
//! A track goes by the copper of the others that is there. So of two that are both routed the second keeps the relation;
//! where it finds no way, it is tried first. One that others follow is led so that they have room beside it, and a
//! follower gets the line beside its leader and no search of its own.
//!
//! What no route can keep on this board, for example because the end of a track is already too near, is left out: the
//! check of the finished copper names it. Relations that exclude each other leave the track open, and both are named.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::math::hypot;
use zap_base::num::{Nm, Point2, Vec2};
use zap_geom::board::copper::{CopperGeometry, LaidBy};
use zap_geom::board::relation::Judge;
use zap_geom::board::relation::tracks::{stretch, text};
use zap_model::{BoardLayout, LayoutRule, LengthBound, Path, RuleEnd, TrackRelation, TrackRule, TrackSpec};

use super::keep::{self, Mode, blocked};
use super::{Ctx, Job, Laying, round_nm};
use crate::route::related::{Along, Beside, Keeps, Lead, Limit, Related};
use crate::route::{Obstacle, Piece, Problem, Request, Route, RouteVia, Router, Shape, Unrouted};

/// Points this near to each other are one, in nanometres.
const EXACT: f64 = 2.0;
/// A step of the router from a point beside its grid onto it is shorter.
const LINK: f64 = 150_000.0;
/// The length of a direction.
const UNIT: f64 = 1_000_000.0;
/// How many orders of tracks that name each other are tried.
const ORDERS: usize = 3;

type Outcome = Result<Route, Unrouted>;

// ---- lines ------------------------------------------------------------------------------------------------------------

fn between(a: Point2, b: Point2) -> (f64, f64) {
    ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64)
}

fn far(a: Point2, b: Point2) -> f64 {
    let (x, y) = between(a, b);
    hypot(x, y)
}

fn dot(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

fn cross(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.1 - a.1 * b.0
}

fn unit(v: (f64, f64)) -> Option<(f64, f64)> {
    let long = hypot(v.0, v.1);
    (long > 0.0).then(|| (v.0 / long, v.1 / long))
}

fn step(p: Point2, u: (f64, f64), by: f64) -> Option<Point2> {
    Some(Point2::new(
        round_nm(p.x.0 as f64 + u.0 * by)?,
        round_nm(p.y.0 as f64 + u.1 * by)?,
    ))
}

fn vector(u: (f64, f64)) -> Option<Vec2> {
    Some(Vec2::new(round_nm(u.0 * UNIT)?, round_nm(u.1 * UNIT)?))
}

fn direction(v: Vec2) -> (f64, f64) {
    unit((v.x.0 as f64, v.y.0 as f64)).unwrap_or((1.0, 0.0))
}

/// Whether two unit vectors lie on one line.
fn is_parallel(a: (f64, f64), b: (f64, f64)) -> bool {
    cross(a, b).abs() < 1e-5
}

/// Where the line through `p` along `u` meets the one through `q` along `v`.
fn meet(p: Point2, u: (f64, f64), q: Point2, v: (f64, f64)) -> Option<Point2> {
    let across = cross(u, v);
    if across.abs() < 1e-9 {
        return None;
    }
    step(p, u, cross(between(p, q), v) / across)
}

/// Without points that lie on the line through their neighbours, and without repeated ones.
fn straightened(points: &[Point2]) -> Vec<Point2> {
    let mut out: Vec<Point2> = Vec::new();
    for p in points {
        if out.last() == Some(p) {
            continue;
        }
        if let [.., a, b] = out[..]
            && let (Some(u), Some(v)) = (unit(between(a, b)), unit(between(b, *p)))
            && is_parallel(u, v)
            && dot(u, v) > 0.0
        {
            out.pop();
        }
        out.push(*p);
    }
    out
}

/// The line beside `points`, `left` of their direction. On the inside of a corner a short leg has no counterpart; with
/// `whole` there is no such line then.
fn shifted(points: &[Point2], left: f64, whole: bool) -> Option<Vec<Point2>> {
    let points = straightened(points);
    let mut legs = Vec::new();
    for w in points.windows(2) {
        let u = unit(between(w[0], w[1]))?;
        let normal = (-u.1, u.0);
        legs.push((step(w[0], normal, left)?, step(w[1], normal, left)?, u));
    }
    loop {
        let (first, last) = (legs.first()?, legs.last()?);
        let mut line = vec![first.0];
        for w in legs.windows(2) {
            line.push(meet(w[0].0, w[0].2, w[1].0, w[1].2)?);
        }
        line.push(last.1);
        let turned = line
            .windows(2)
            .zip(&legs)
            .position(|(w, leg)| dot(between(w[0], w[1]), leg.2) <= 0.0);
        match turned {
            None => return Some(line),
            Some(_) if whole => return None,
            Some(i) if i == 0 || i + 1 == legs.len() => return None,
            Some(i) => {
                legs.remove(i);
            }
        }
    }
}

/// `points` with the first leg on the line through `s` along `u`; the first of them is where the route leaves that line.
fn led_from(mut points: Vec<Point2>, s: Point2, u: (f64, f64)) -> Option<Vec<Point2>> {
    let [a, b, ..] = points[..] else {
        return Some(points);
    };
    let leg = unit(between(a, b))?;
    if is_parallel(u, leg) {
        if dot(u, leg) < 0.0 {
            return None;
        }
        points.remove(0);
        let [a, b, ..] = points[..] else {
            return Some(points);
        };
        points[0] = meet(s, u, a, unit(between(a, b))?)?;
    } else {
        points[0] = meet(s, u, a, leg)?;
    }
    (dot(between(s, points[0]), u) > 0.0).then_some(points)
}

/// The line from `s` to `e` that goes as `points` do on the grid, leaves `s` along `u` and arrives at `e` along `v`.
fn squared(
    points: &[Point2],
    (s, u): (Point2, (f64, f64)),
    (e, v): (Point2, (f64, f64)),
) -> Option<Vec<Point2>> {
    let mut points = points.to_vec();
    if points.len() > 2 && far(points[0], points[1]) < LINK {
        points.remove(0);
    }
    if let [.., a, b] = points[..]
        && points.len() > 2
        && far(a, b) < LINK
    {
        points.pop();
    }
    let mut points = led_from(straightened(&points), s, u)?;
    points.reverse();
    let mut points = led_from(points, e, (-v.0, -v.1))?;
    points.reverse();
    let mut out = vec![s];
    if points.len() > 1 {
        out.extend(points);
    } else if is_parallel(u, v) {
        let aside = cross(u, between(s, e));
        let along = dot(u, between(s, e));
        if aside.abs() > EXACT {
            if along <= aside.abs() {
                return None;
            }
            let a = step(s, u, (along - aside.abs()) / 2.0)?;
            out.push(a);
            out.push(step(step(a, u, aside.abs())?, (-u.1, u.0), aside)?);
        }
    } else {
        out.push(meet(s, u, e, v)?);
    }
    out.push(e);
    let whole = out.windows(2).all(|w| w[0] != w[1]);
    whole.then(|| straightened(&out))
}

fn on_one_layer(layer: usize, points: Vec<Point2>, width: Nm) -> Route {
    Route {
        pieces: vec![Piece {
            layer,
            widths: vec![width; points.len().saturating_sub(1)],
            points,
        }],
        vias: Vec::new(),
        width,
    }
}

/// `next` after `route`, whose end is its start.
fn joined(mut route: Route, next: Route) -> Route {
    route.vias.extend(next.vias.iter().copied());
    for (i, piece) in next.pieces.into_iter().enumerate() {
        match route.pieces.last_mut() {
            Some(last) if i == 0 && last.layer == piece.layer => {
                last.points.extend(piece.points.into_iter().skip(1));
                last.widths.extend(piece.widths);
            }
            Some(last) if i == 0 => {
                let at = piece.points.first().or(last.points.last()).copied();
                route.vias.extend(at.map(|at| RouteVia {
                    at,
                    from: last.layer,
                    to: piece.layer,
                }));
                route.pieces.push(piece);
            }
            _ => route.pieces.push(piece),
        }
    }
    route
}

// ---- routes that keep relations ----------------------------------------------------------------------------------------

/// The board that relations are kept on.
#[derive(Clone, Copy)]
pub(super) struct Field<'a> {
    pub router: &'a dyn Router,
    pub problem: Problem<'a>,
    /// The copper layers.
    pub copper: &'a [usize],
}

impl Field<'_> {
    fn is_clear(&self, request: &Request, route: &Route) -> bool {
        let Problem {
            edge,
            obstacles,
            distances,
        } = self.problem;
        blocked(request, route, obstacles, Some(&edge), self.copper, distances).is_none()
    }

    /// Whether a track could run beside all of a route on one layer.
    fn has_room(&self, route: &Route, b: &Beside) -> bool {
        let [piece] = &route.pieces[..] else { return true };
        let Some(line) = shifted(&piece.points, b.left.0 as f64, true) else {
            return false;
        };
        let (Some(from), Some(to)) = (line.first(), line.last()) else {
            return false;
        };
        let width = Nm(2 * b.half_width.0);
        let request = Request::on_layer(*from, *to, piece.layer, width, b.clearance, b.nets.clone());
        self.is_clear(&request, &on_one_layer(piece.layer, line, width))
    }

    /// Whether a route that is there already keeps what `request` asks for now, as far as any route can.
    pub fn is_kept(&self, request: &Request, route: &Route) -> bool {
        let related = &request.related;
        let is_along = |along: &Along| {
            let runs = |p: &Point2| {
                let mut legs = route.pieces.iter().flat_map(|p| p.points.windows(2));
                legs.any(|w| crate::route::dist_sq_point_segment(*p, w[0], w[1]) <= 4)
            };
            along
                .line
                .get(1..along.line.len() - 1)
                .is_none_or(|l| l.iter().all(runs))
        };
        let holds = |i: usize| match related.limits.get(i) {
            Some(limit) => limit.is_kept(route),
            None => related.along.as_ref().is_none_or(is_along),
        };
        let has_room = |lead: &Lead| lead.beside.iter().all(|b| self.has_room(route, b));
        if !related.leads.is_empty() && !related.leads.iter().any(has_room) {
            return false;
        }
        (0..=related.limits.len()).all(holds)
            || self
                .settle(request)
                .is_ok_and(|(kept, _)| kept.into_iter().all(holds))
    }

    /// The route of a track that others follow, straight at both ends.
    fn led(&self, request: &Request, lead: &Lead) -> Option<Route> {
        let (from, to) = (request.from, request.to);
        let widest = lead.beside.iter().map(|b| b.left.0.abs()).max()?;
        let out = (widest as f64 * 1.25).min(far(from, to) / 3.0);
        let (u, v) = (direction(lead.leaves), direction(lead.arrives));
        // Its ends are moved from the grid onto the exact lines, which may cost some of the clearance.
        [0, 100_000].into_iter().find_map(|more| {
            let inner = Request {
                from: step(from, u, out)?,
                to: step(to, v, -out)?,
                via: None,
                clearance: Nm(request.clearance.0 + more),
                related: Related {
                    limits: request.related.limits.clone(),
                    beside: lead.beside.clone(),
                    ..Related::default()
                },
                ..request.clone()
            };
            let found = self.router.route(&self.problem, &inner).ok()?;
            let points = squared(&found.points(), (from, u), (to, v))?;
            let route = on_one_layer(found.pieces.first()?.layer, points, request.width);
            let holds = self.is_clear(request, &route)
                && request.related.limits.iter().all(|l| l.is_kept(&route))
                && lead.beside.iter().all(|b| self.has_room(&route, b));
            holds.then_some(route)
        })
    }

    /// Whether `at` lies on the pad of `request` that has `end`.
    fn is_on_pad(&self, request: &Request, end: Point2, at: Point2) -> bool {
        self.problem.obstacles.iter().any(|o| {
            o.pad
                && o.net.as_ref().is_some_and(|n| request.nets.contains(n))
                && o.shape.within(at, Nm(1))
                && o.shape.within(end, Nm(1))
        })
    }

    /// The route on the line beside another track.
    fn along(&self, request: &Request, along: &Along) -> Option<Route> {
        let shared = request.from_layers.iter().find(|l| request.to_layers.contains(l));
        let layer = *shared.or(request.from_layers.first().filter(|_| along.joined))?;
        let mut line = along.line.clone();
        let [first, .., last] = line[..] else { return None };
        if far(request.from, last) + far(request.to, first) < far(request.from, first) + far(request.to, last)
        {
            line.reverse();
        }
        // The point of the line a route may start on without a way to it.
        let start = |line: &[Point2], end: Point2| -> Option<Point2> {
            let [a, b, ..] = line[..] else { return None };
            if far(a, end) <= EXACT {
                return Some(end);
            }
            let leg = between(a, b);
            let u = unit(leg)?;
            let along_leg = dot(between(a, end), u);
            let most = hypot(leg.0, leg.1) * 0.9;
            let at = step(a, u, along_leg.clamp(-(along.reach.0 as f64), most))?;
            self.is_on_pad(request, end, at).then_some(at)
        };
        let link = |from: Point2, from_layers: &[usize], to: Point2, to_layers: &[usize]| {
            let request = Request {
                from,
                to,
                from_layers: from_layers.to_vec(),
                to_layers: to_layers.to_vec(),
                related: Related {
                    limits: request.related.limits.clone(),
                    ..Related::default()
                },
                ..request.clone()
            };
            self.router.route(&self.problem, &request).ok()
        };
        let mut before = None;
        match start(&line, request.from) {
            Some(at) => line[0] = at,
            None if along.joined => {
                before = Some(link(request.from, &request.from_layers, line[0], &[layer])?);
            }
            None => return None,
        }
        line.reverse();
        let mut after = None;
        match start(&line, request.to) {
            Some(at) => line[0] = at,
            None if along.joined => {
                after = Some(link(line[0], &[layer], request.to, &request.to_layers)?);
            }
            None => return None,
        }
        line.reverse();
        let mut route = on_one_layer(layer, line, request.width);
        if let Some(before) = before {
            route = joined(before, route);
        }
        if let Some(after) = after {
            route = joined(route, after);
        }
        let holds =
            self.is_clear(request, &route) && request.related.limits.iter().all(|l| l.is_kept(&route));
        holds.then_some(route)
    }

    /// A route that keeps the limits numbered in `kept`, and the line it follows if that is the number after them.
    fn keeping(&self, request: &Request, kept: &[usize]) -> Outcome {
        let related = &request.related;
        let limits = related.limits.iter().enumerate();
        let limits = limits.filter(|(i, _)| kept.contains(i)).map(|(_, l)| l.clone());
        let request = Request {
            related: Related {
                limits: limits.collect(),
                ..Related::default()
            },
            ..request.clone()
        };
        match &related.along {
            Some(along) if kept.contains(&related.limits.len()) => {
                return self.along(&request, along).ok_or(Unrouted::NoPath);
            }
            _ => {}
        }
        let led = related.leads.iter().find_map(|lead| self.led(&request, lead));
        led.map_or_else(|| self.router.route(&self.problem, &request), Ok)
    }

    /// Which of its relations a request can keep, by number, or why there is no route.
    fn settle(&self, request: &Request) -> Result<(Vec<usize>, Route), Unrouted> {
        let related = &request.related;
        let count = related.limits.len() + usize::from(related.along.is_some());
        let all: Vec<usize> = (0..count).collect();
        if let Ok(route) = self.keeping(request, &all) {
            return Ok((all, route));
        }
        let bare = self.keeping(request, &[])?;
        // One that is not even kept alone is for the check of the finished copper to tell.
        let kept: Vec<usize> = all
            .into_iter()
            .filter(|i| self.keeping(request, &[*i]).is_ok())
            .collect();
        if kept.is_empty() {
            return Ok((kept, bare));
        }
        if let Ok(route) = self.keeping(request, &kept) {
            return Ok((kept, route));
        }
        let pairs = kept
            .iter()
            .enumerate()
            .flat_map(|(n, a)| kept[n + 1..].iter().map(|b| [*a, *b]));
        let pair = pairs
            .into_iter()
            .find(|pair| self.keeping(request, pair).is_err());
        let named = pair.map_or(kept, |pair| pair.to_vec());
        let said = |i: &usize| match related.limits.get(*i) {
            Some(limit) => format!("`{}`", limit.said),
            None => related
                .along
                .as_ref()
                .map_or_else(String::new, |a| format!("`{}`", a.said)),
        };
        let said: Vec<String> = named.iter().map(said).collect();
        Err(Unrouted::Relations(format!("{EXCLUDED}{}", said.join(" and "))))
    }

    /// Routes for all requests, as [`Router::route_all`] gives them, that keep what relations ask for.
    pub fn route_all(&self, requests: &[Request]) -> Vec<Outcome> {
        if requests.iter().all(|r| r.related.is_empty()) {
            return self.router.route_all(&self.problem, requests);
        }
        let mut out: Vec<Outcome> = vec![Err(Unrouted::NoPath); requests.len()];
        let mut laid = self.problem.obstacles.to_vec();
        let mut rest: Vec<(usize, Request)> = Vec::new();
        for (i, request) in requests.iter().enumerate() {
            let related = &request.related;
            if related.is_empty() {
                rest.push((i, request.clone()));
                continue;
            }
            let here = Field {
                problem: Problem {
                    obstacles: &laid,
                    ..self.problem
                },
                ..*self
            };
            match here.settle(request) {
                // Led by a line, its place is known. The others share the board with the rest.
                Ok((_, route)) if related.along.is_some() || !related.leads.is_empty() => {
                    let copper = keep::obstacles(request, &route, self.copper);
                    out[i] = Ok(route);
                    laid.extend(copper);
                }
                Ok((kept, _)) => {
                    let mut request = request.clone();
                    let mut number = 0..;
                    request
                        .related
                        .limits
                        .retain(|_| number.next().is_some_and(|n| kept.contains(&n)));
                    rest.push((i, request));
                }
                Err(why) => out[i] = Err(why),
            }
        }
        let batch: Vec<Request> = rest.iter().map(|(_, r)| r.clone()).collect();
        let problem = Problem {
            obstacles: &laid,
            ..self.problem
        };
        for ((i, _), found) in rest.iter().zip(self.router.route_all(&problem, &batch)) {
            out[*i] = found;
        }
        out
    }
}

/// How the reason begins that names relations which exclude each other. It is a text in the lock.
pub(super) const EXCLUDED: &str = "no way keeps both ";

// ---- what is asked ------------------------------------------------------------------------------------------------------

/// Copper of a track on some of its spans.
#[derive(Clone, Debug)]
struct Run {
    track: Path,
    spans: (usize, usize),
    points: Vec<Point2>,
    width: Nm,
}

/// An automatic run of a track before it is routed.
struct Ask<'l> {
    job: usize,
    track: &'l Path,
    spans: (usize, usize),
    ends: (Point2, Point2),
    width: Nm,
    clearance: Nm,
    net: Option<String>,
}

/// The relations of a layout that say where a track may run.
pub(super) struct Relations<'a> {
    layout: &'a BoardLayout,
    judge: Judge<'a>,
    list: Vec<&'a TrackRelation>,
    /// Where each track will have copper however it is routed: its nodes with a place, by number, and half its width.
    nodes: BTreeMap<&'a Path, Vec<(usize, Point2, Nm)>>,
}

/// The two tracks a relation is between, the one that follows first.
fn pair_of(rule: &TrackRule) -> Option<(&Path, &Path)> {
    match rule {
        TrackRule::Follow { track, other, .. } => Some((track, other)),
        TrackRule::NoCross { a, b } => Some((a, b)),
        TrackRule::Placed(LayoutRule::Gap {
            a: RuleEnd::Track(a),
            b: RuleEnd::Track(b),
            bound: LengthBound::AtLeast(_),
        })
        | TrackRule::Placed(LayoutRule::Clearance {
            a: RuleEnd::Track(a),
            b: RuleEnd::Track(b),
            ..
        }) => Some((a, b)),
        _ => None,
    }
    .filter(|(a, b)| a != b)
}

fn overlap(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

fn as_shape(outline: Vec<Point2>) -> Option<Shape> {
    match outline[..] {
        [] => None,
        [a] => Some((a, a)),
        [a, b] => Some((a, b)),
        _ => return Some(Shape::Polygon(outline)),
    }
    .map(|(a, b)| Shape::Segment {
        a,
        b,
        half_width: Nm::ZERO,
    })
}

fn sides(ring: &[Point2]) -> Vec<(Point2, Point2)> {
    let next = ring.iter().cycle().skip(1);
    ring.iter().copied().zip(next.copied()).collect()
}

impl<'a> Relations<'a> {
    pub fn of(ctx: &Ctx<'a, '_>, layout: &'a BoardLayout, laying: &[Laying<'a>]) -> Relations<'a> {
        let list = layout.track_relations.iter().filter(|r| r.rule.is_searched());
        let nodes = laying.iter().map(|l| {
            let half = Nm(l.widths.iter().min().map_or(0, |w| w.0 / 2));
            let placed = l.positions.iter().enumerate();
            let placed = placed.filter_map(|(i, at)| Some((i, (*at)?, half)));
            (&l.spec.path, placed.collect())
        });
        Relations {
            layout,
            judge: Judge::new(ctx.design, ctx.footprints, &ctx.board.placements),
            list: list.collect(),
            nodes: nodes.collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    fn spec(&self, track: &Path) -> Option<&'a TrackSpec> {
        let found = self.layout.tracks.iter().find(|t| t.path == *track);
        found.map(|t| &**t)
    }

    /// The spans of a track that a relation is about, if it names some of this one.
    fn stretch(&self, relation: &TrackRelation, track: &Path) -> Option<(usize, usize)> {
        let of = relation.between.as_ref().filter(|s| s.track == *track)?;
        stretch(self.spec(track)?, &of.from, &of.to)
    }

    pub fn is_followed(&self, a: &Path, b: &Path) -> bool {
        self.list.iter().any(|r| match &r.rule {
            TrackRule::Follow { track, other, .. } => (track, other) == (a, b) || (other, track) == (a, b),
            _ => false,
        })
    }

    /// Whether a relation names a track of both.
    pub fn is_between(&self, a: &[Path], b: &[Path]) -> bool {
        let pairs = self.list.iter().filter_map(|r| pair_of(&r.rule));
        pairs
            .into_iter()
            .any(|(x, y)| (a.contains(x) && b.contains(y)) || (a.contains(y) && b.contains(x)))
    }

    /// What the centre line of a track with this half width keeps on these spans, beside the copper there is and the
    /// nodes of tracks that are still to come. Relations to one of `fellows` are left out.
    fn limits(
        &self,
        track: &Path,
        spans: (usize, usize),
        half: Nm,
        runs: &[Run],
        fellows: &[Path],
    ) -> Vec<Limit> {
        let mut out = Vec::new();
        for relation in &self.list {
            if pair_of(&relation.rule).is_some_and(|(a, b)| fellows.contains(a) && fellows.contains(b)) {
                continue;
            }
            if self.stretch(relation, track).is_some_and(|s| !overlap(s, spans)) {
                continue;
            }
            let copper = |of: &Path| -> Vec<&Run> {
                let on = self.stretch(relation, of);
                let own = runs.iter().filter(|r| r.track == *of);
                own.filter(|r| on.is_none_or(|on| overlap(on, r.spans))).collect()
            };
            let of_track = |of: &Path| -> Vec<Shape> {
                let legs = copper(of).into_iter().flat_map(|r| {
                    let half_width = Nm(r.width.0 / 2);
                    let leg = move |w: &[Point2]| Shape::Segment {
                        a: w[0],
                        b: w[1],
                        half_width,
                    };
                    r.points.windows(2).map(leg)
                });
                let on = self.stretch(relation, of);
                let nodes = self.nodes.get(of).into_iter().flatten();
                let nodes = nodes.filter(|(i, ..)| on.is_none_or(|(from, to)| (from..=to).contains(i)));
                let nodes = nodes.map(|(_, at, half)| Shape::Segment {
                    a: *at,
                    b: *at,
                    half_width: *half,
                });
                legs.chain(nodes).collect()
            };
            let is_own = |end: &RuleEnd| matches!(end, RuleEnd::Track(t) if t == track);
            let keeps = match &relation.rule {
                TrackRule::NoCross { a, b } if a != b && (a == track || b == track) => {
                    let other = copper(if a == track { b } else { a });
                    let legs = other.iter().flat_map(|r| r.points.windows(2));
                    let legs: Vec<_> = legs.map(|w| (w[0], w[1])).collect();
                    (!legs.is_empty()).then_some(Keeps::Uncrossed(legs))
                }
                TrackRule::Placed(LayoutRule::Gap {
                    a,
                    b,
                    bound: LengthBound::AtLeast(min),
                }) if is_own(a) != is_own(b) => {
                    let shapes = match if is_own(a) { b } else { a } {
                        RuleEnd::Track(other) => of_track(other),
                        RuleEnd::Area(area) => {
                            let rings = self.judge.area(area, &relation.scope);
                            let sides = rings.iter().flat_map(|r| sides(r));
                            sides.filter_map(|(a, b)| as_shape(vec![a, b])).collect()
                        }
                        other => {
                            let pads = self.judge.pads(other).into_iter();
                            let at = pads.map(|p| {
                                if p.outline.is_empty() {
                                    vec![p.center]
                                } else {
                                    p.outline
                                }
                            });
                            at.filter_map(as_shape).collect()
                        }
                    };
                    let gap = Nm(min.0 + half.0);
                    (!shapes.is_empty()).then_some(Keeps::Off { shapes, gap })
                }
                TrackRule::Placed(LayoutRule::Clearance { a, b, min }) if is_own(a) != is_own(b) => {
                    let gap = Nm(min.0 + half.0);
                    match if is_own(a) { b } else { a } {
                        RuleEnd::Area(area) => Some(Keeps::Region {
                            rings: self.judge.area(area, &relation.scope),
                            gap,
                            outside: true,
                        }),
                        other => {
                            let shapes: Vec<Shape> = match other {
                                RuleEnd::Track(other) => of_track(other),
                                other => {
                                    let bodies = self.judge.bodies(other, &relation.scope);
                                    bodies.into_iter().filter_map(as_shape).collect()
                                }
                            };
                            (!shapes.is_empty()).then_some(Keeps::Off { shapes, gap })
                        }
                    }
                }
                TrackRule::Placed(LayoutRule::Region {
                    what,
                    area,
                    margin,
                    outside,
                }) if is_own(what) => Some(Keeps::Region {
                    rings: self.judge.area(area, &relation.scope),
                    gap: Nm(margin.0 + half.0),
                    outside: *outside,
                }),
                _ => None,
            };
            out.extend(keeps.map(|keeps| Limit {
                said: text(&relation.rule),
                keeps,
            }));
        }
        out
    }

    /// What the centre line of a bundle, `width` from its first member to its last, keeps so that each keeps its own.
    pub fn of_bundle(&self, ctx: &Ctx<'_, '_>, members: &[Path], width: Nm) -> Vec<Limit> {
        let runs = laid(ctx);
        let half = Nm(width.0 / 2);
        let all = (0, usize::MAX);
        // Between two members the bundle itself says how they lie.
        let limits = members
            .iter()
            .flat_map(|m| self.limits(m, all, half, &runs, members));
        limits.collect()
    }

    /// How a track is led that others follow.
    fn leads(&self, ask: &Ask<'_>, asks: &[Ask<'_>]) -> Vec<Lead> {
        let (s, e) = ask.ends;
        let mut beside: Vec<(Point2, Point2, bool, Nm, &Ask<'_>)> = Vec::new();
        for relation in &self.list {
            let TrackRule::Follow { track, other, offset } = &relation.rule else {
                continue;
            };
            let on = self.stretch(relation, other);
            if other != ask.track || on.is_some_and(|on| !overlap(on, ask.spans)) {
                continue;
            }
            let within = self.stretch(relation, track);
            let own = asks.iter().filter(|a| a.track == track);
            let own: Vec<&Ask<'_>> = own
                .filter(|a| within.is_none_or(|w| overlap(w, a.spans)))
                .collect();
            let is_off = |a: Point2, b: Point2| (far(a, b) - offset.0 as f64).abs() <= EXACT;
            let exact = own.iter().find_map(|a| {
                let (p, q) = a.ends;
                let ways = [(p, q), (q, p)];
                let found = ways.into_iter().find(|(p, q)| is_off(s, *p) && is_off(e, *q));
                found.map(|(p, q)| (p, q, true, *offset, *a))
            });
            let near = || {
                let a = own.first().filter(|_| own.len() == 1)?;
                let (p, q) = a.ends;
                let (p, q) = if far(s, q) < far(s, p) { (q, p) } else { (p, q) };
                Some((p, q, false, *offset, *a))
            };
            beside.extend(exact.or_else(near));
        }
        let Some(goal) = unit(between(s, e)).filter(|_| !beside.is_empty()) else {
            return Vec::new();
        };
        let exact = beside.iter().find(|b| b.2);
        // Square to the line to the one beside it, so that both leave their ends together.
        let square = |from: Point2, to: Point2| unit(between(from, to)).map(|u| (-u.1, u.0));
        let ways: Vec<((f64, f64), (f64, f64))> = match exact {
            Some((p, q, ..)) => {
                let (Some(u), Some(v)) = (square(s, *p), square(e, *q)) else {
                    return Vec::new();
                };
                // Both with the follower on their right, or both turned round.
                let turned = ((-u.0, -u.1), (-v.0, -v.1));
                if dot(u, goal) >= 0.0 {
                    vec![(u, v), turned]
                } else {
                    vec![turned, (u, v)]
                }
            }
            None => {
                let eighth = std::f64::consts::FRAC_PI_4;
                let angle = (zap_base::num::math::atan2(goal.1, goal.0) / eighth).round() * eighth;
                let u = (zap_base::num::math::cos(angle), zap_base::num::math::sin(angle));
                vec![(u, u)]
            }
        };
        let lead = |(u, v): ((f64, f64), (f64, f64))| {
            let beside = beside.iter().map(|(p, _, _, offset, a)| {
                let left = cross(u, between(s, *p)) >= 0.0;
                Beside {
                    left: if left { *offset } else { Nm(-offset.0) },
                    half_width: Nm(a.width.0 / 2),
                    clearance: a.clearance,
                    nets: a.net.iter().cloned().collect(),
                }
            });
            Some(Lead {
                leaves: vector(u)?,
                arrives: vector(v)?,
                beside: beside.collect(),
            })
        };
        ways.into_iter().filter_map(lead).collect()
    }

    /// The line beside the copper of the track that one follows.
    fn along(&self, ask: &Ask<'_>, asks: &[Ask<'_>], runs: &[Run]) -> Option<Along> {
        self.list.iter().find_map(|relation| {
            let TrackRule::Follow { track, other, offset } = &relation.rule else {
                return None;
            };
            let within = self.stretch(relation, track);
            if track != ask.track || other == track || within.is_some_and(|w| !overlap(w, ask.spans)) {
                return None;
            }
            let on = self.stretch(relation, other);
            let mut own: Vec<&Run> = runs.iter().filter(|r| r.track == *other).collect();
            own.retain(|r| on.is_none_or(|on| overlap(on, r.spans)));
            own.sort_by_key(|r| r.spans);
            // All of it as far as it hangs together, then piece by piece.
            let mut chains: Vec<Vec<Point2>> = Vec::new();
            for run in &own {
                match chains.last_mut() {
                    Some(chain) if chain.last() == run.points.first() => {
                        chain.extend(run.points.iter().skip(1));
                    }
                    _ => chains.push(run.points.clone()),
                }
            }
            let whole = chains.len();
            chains.extend(own.iter().map(|r| r.points.clone()));
            let offset = offset.0 as f64;
            let lines = chains.iter().enumerate().flat_map(|(i, chain)| {
                let beside = [offset, -offset].map(|left| shifted(chain, left, on.is_some()));
                beside.into_iter().flatten().map(move |line| (i < whole, line))
            });
            let lines: Vec<(bool, Vec<Point2>)> = lines.collect();
            let (s, e) = ask.ends;
            let off = |line: &[Point2]| -> f64 {
                let (Some(a), Some(b)) = (line.first(), line.last()) else {
                    return f64::INFINITY;
                };
                (far(s, *a) + far(e, *b)).min(far(s, *b) + far(e, *a))
            };
            let exact = lines.iter().find(|(_, line)| off(line) <= 2.0 * EXACT);
            let alone = asks.iter().filter(|a| a.track == track).count() == 1;
            let (line, is_joined) = match exact {
                Some((_, line)) => (line, false),
                None if alone => {
                    let wholes = lines.iter().filter(|(whole, _)| *whole);
                    let (_, line) = wholes.min_by(|(_, a), (_, b)| off(a).total_cmp(&off(b)))?;
                    (line, on.is_some())
                }
                None => return None,
            };
            Some(Along {
                said: text(&relation.rule),
                line: line.clone(),
                joined: is_joined,
                reach: round_nm(offset)?,
            })
        })
    }
}

/// The copper of tracks that is there.
fn laid(ctx: &Ctx<'_, '_>) -> Vec<Run> {
    let runs = ctx.out.copper.iter().filter_map(|c| match (&c.by, &c.geometry) {
        (LaidBy::Track { path, span, .. }, CopperGeometry::Track { points, width }) => Some(Run {
            track: path.clone(),
            spans: span.map_or((0, usize::MAX), |s| (s, s + 1)),
            points: points.clone(),
            width: *width,
        }),
        _ => None,
    });
    runs.collect()
}

// ---- the order ----------------------------------------------------------------------------------------------------------

/// The automatic runs with what is known of them.
fn asks<'l>(ctx: &Ctx<'_, '_>, laying: &[Laying<'l>], jobs: &[Job]) -> Vec<Ask<'l>> {
    let ask = |(job, j): (usize, &Job)| {
        let l = laying.get(j.track)?;
        let request = ctx.job_request(j, l)?;
        Some(Ask {
            job,
            track: &l.spec.path,
            spans: (j.from, j.to),
            ends: (request.from, request.to),
            width: request.width,
            clearance: request.clearance,
            net: l.net.clone(),
        })
    };
    jobs.iter().enumerate().filter_map(ask).collect()
}

impl Relations<'_> {
    fn related(&self, ask: &Ask<'_>, asks: &[Ask<'_>], runs: &[Run]) -> Related {
        Related {
            limits: self.limits(ask.track, ask.spans, Nm(ask.width.0 / 2), runs, &[]),
            beside: Vec::new(),
            leads: self.leads(ask, asks),
            along: self.along(ask, asks, runs),
        }
    }

    /// What the runs that stand alone keep, by the index of the job.
    pub fn of_jobs(
        &self,
        ctx: &Ctx<'_, '_>,
        laying: &[Laying<'_>],
        jobs: &[Job],
    ) -> BTreeMap<usize, Related> {
        if self.is_empty() {
            return BTreeMap::new();
        }
        let (asks, runs) = (asks(ctx, laying, jobs), laid(ctx));
        asks.iter()
            .map(|a| (a.job, self.related(a, &asks, &runs)))
            .collect()
    }

    /// Routes and lays the runs of tracks that relations tie to each other, and says which jobs they were.
    pub fn route_tied(
        &self,
        ctx: &mut Ctx<'_, '_>,
        laying: &mut [Laying<'_>],
        jobs: &[Job],
        name: &dyn Fn(&Job, &Laying<'_>) -> String,
    ) -> BTreeSet<usize> {
        let asks = asks(ctx, laying, jobs);
        let routed: BTreeSet<&Path> = asks.iter().map(|a| a.track).collect();
        let ties: Vec<(&Path, &Path, bool)> = self
            .list
            .iter()
            .filter_map(|r| {
                let (a, b) = pair_of(&r.rule)?;
                Some((a, b, matches!(r.rule, TrackRule::Follow { .. })))
            })
            .filter(|(a, b, _)| routed.contains(a) && routed.contains(b))
            .collect();
        let mut order: Vec<&Path> = Vec::new();
        for a in &asks {
            if ties.iter().any(|(x, y, _)| *x == a.track || *y == a.track) && !order.contains(&a.track) {
                order.push(a.track);
            }
        }
        if order.is_empty() {
            return BTreeSet::new();
        }
        // Whoever is followed goes first. Where they follow each other in a circle, the order stays as it is.
        let sorted = |order: Vec<&'_ Path>| -> Vec<Path> {
            let mut out: Vec<Path> = Vec::new();
            let mut rest = order;
            while !rest.is_empty() {
                let waits = |t: &Path| ties.iter().any(|(a, b, f)| *f && *a == t && rest.contains(b));
                let next = rest.iter().position(|t| !waits(t)).unwrap_or(0);
                out.push(rest.remove(next).clone());
            }
            out
        };
        let mut order = sorted(order);
        let may_search = ctx
            .keep
            .as_ref()
            .is_none_or(|k| matches!(k.mode, Mode::Solve { .. }));
        let mut best: Option<((usize, usize), Vec<Path>)> = None;
        let mut found = Vec::new();
        let mut tried: Vec<Vec<Path>> = Vec::new();
        while tried.len() < ORDERS && !tried.contains(&order) {
            found = self.in_order(ctx, laying, jobs, &asks, &order, name);
            tried.push(order.clone());
            let failing = |f: &&(usize, Path, Request, Outcome)| match &f.3 {
                Ok(route) => !f.2.related.limits.iter().all(|l| l.is_kept(route)),
                Err(why) => *why != Unrouted::Waiting,
            };
            let failed: Vec<&Path> = found.iter().filter(failing).map(|f| &f.1).collect();
            let open = found.iter().filter(failing).filter(|f| f.3.is_err()).count();
            let faults = (open, failed.len());
            if best.as_ref().is_none_or(|(least, _)| faults < *least) {
                best = Some((faults, order.clone()));
            }
            if failed.is_empty() || !may_search {
                break;
            }
            let rest = order.iter().filter(|t| !failed.contains(t));
            let mut next: Vec<&Path> = Vec::new();
            for t in failed.iter().copied().chain(rest) {
                if !next.contains(&t) {
                    next.push(t);
                }
            }
            order = sorted(next);
        }
        if let Some((_, best)) = best
            && tried.last() != Some(&best)
        {
            found = self.in_order(ctx, laying, jobs, &asks, &best, name);
        }
        let mut done = BTreeSet::new();
        for (job, _, _, outcome) in &found {
            if let Some(l) = laying.get_mut(jobs[*job].track) {
                ctx.apply_job(&jobs[*job], l, outcome);
            }
            done.insert(*job);
        }
        done
    }

    /// The routes of tracks one after the other, each beside those before it. Nothing is laid.
    fn in_order(
        &self,
        ctx: &mut Ctx<'_, '_>,
        laying: &[Laying<'_>],
        jobs: &[Job],
        asks: &[Ask<'_>],
        order: &[Path],
        name: &dyn Fn(&Job, &Laying<'_>) -> String,
    ) -> Vec<(usize, Path, Request, Outcome)> {
        let there = ctx.obstacles.len();
        let copper = ctx.board.stackup.copper();
        let mut runs = laid(ctx);
        let mut out = Vec::new();
        for track in order {
            let own: Vec<&Ask<'_>> = asks.iter().filter(|a| a.track == track).collect();
            let (mut names, mut requests, mut of) = (Vec::new(), Vec::new(), Vec::new());
            for ask in own {
                let job = &jobs[ask.job];
                let l = &laying[job.track];
                let Some(mut request) = ctx.job_request(job, l) else {
                    continue;
                };
                request.related = self.related(ask, asks, &runs);
                names.push(name(job, l));
                requests.push(request);
                of.push(ask);
            }
            let found = ctx.route_batch(&names, &requests);
            for ((ask, request), outcome) in of.into_iter().zip(requests).zip(found) {
                if let Ok(route) = &outcome {
                    let laid: Vec<Obstacle> = keep::obstacles(&request, route, &copper);
                    ctx.obstacles.extend(laid);
                    for (at, via) in keep::vias_of(&request, route) {
                        ctx.keep_from_hole(at, via.drill, ask.net.as_ref());
                    }
                    runs.extend(route.pieces.iter().map(|p| Run {
                        track: track.clone(),
                        spans: ask.spans,
                        points: p.points.clone(),
                        width: ask.width,
                    }));
                }
                out.push((ask.job, track.clone(), request, outcome));
            }
        }
        ctx.obstacles.truncate(there);
        out
    }
}

#[cfg(test)]
mod tests;
