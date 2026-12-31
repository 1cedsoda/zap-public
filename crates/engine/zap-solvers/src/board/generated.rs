//! Copper by rule (spec section 12.4): teardrops, fences of vias and stitching. It is laid last and gives way to all
//! other copper: a piece without room is left out, and the rest stays where it is. So a new track takes away what is in
//! its way and changes nothing else. A pour is no obstacle; it is made around these vias.
//!
//! A via that joins no copper of its net on two layers does nothing. Whether it does is known with the pours only
//! ([`drop_idle`]).

use std::collections::BTreeSet;

use zap_base::diag::Diagnostic;
use zap_base::num::math::hypot;
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2};
use zap_geom::board::copper::{CopperGeometry, CopperItem, LaidBy, Via};
use zap_geom::board::near::{Area, Near, Rings, area_of, area_of_shape, grown};
use zap_geom::board::{Board, Footprints, codes};
use zap_geom::poly::{ArcFit, Shape, circle_points, stroke_track};
use zap_model::{BoardLayout, Design, FenceSpec, Generated, GeneratedVia, Netlist, Path, TeardropSpec};

use crate::board::RouteRules;
use crate::board::spacing::Spacing;
use crate::board::vias::{self, ViaMenu};
use crate::route::geom::segs_within;
use crate::route::interactive::{
    self, BoardNets, Copper, Kind, Line, Net, Rules, SolidShape, Vertex, World, from_board,
};
use crate::route::{dist_sq_point_segment, point_in_polygon};

#[cfg(test)]
mod tests;

/// How far a chord may lie beside its arc.
const TOLERANCE: Nm = Nm(5_000);
/// The straight pieces of a hollow side of a teardrop.
const HOLLOW: usize = 8;
/// The key of copper that is not on the board yet.
const NEW: u64 = u64::MAX;

// ---- room ---------------------------------------------------------------------------------------------------------------

/// The distances of a board, with a least gap that a statement asks for and the gap between holes.
struct Wider<'a> {
    of: &'a Spacing,
    least: Nm,
    holes: Nm,
}

impl Rules for Wider<'_> {
    fn clearance(&self, a: &Copper, b: &Copper, layer: usize) -> Nm {
        let own = self.of.clearance(a, b, layer);
        if b.kind == Kind::Edge {
            own
        } else {
            own.max(self.least)
        }
    }

    fn max_clearance(&self) -> Nm {
        self.of.max_clearance().max(self.least).max(self.holes)
    }

    fn hole_to_hole(&self, _: &Copper, _: &Copper) -> Nm {
        self.holes
    }
}

/// A via that was made, with the gap it asks for.
struct Placed {
    net: Net,
    at: Point2,
    diameter: Nm,
    drill: Nm,
    clearance: Nm,
}

/// A teardrop that was made.
struct Drop {
    net: Net,
    layer: usize,
    ring: Vec<Point2>,
}

fn far(a: Point2, b: Point2) -> f64 {
    hypot((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64)
}

fn sides(ring: &[Point2]) -> impl Iterator<Item = (Point2, Point2)> + '_ {
    let next = ring.iter().cycle().skip(1);
    ring.iter().copied().zip(next.copied())
}

/// Copper around `points`, as the rules see it.
fn piece(kind: Kind, net: Net, points: &[Point2], width: Nm) -> Copper {
    let half = width.0 / 2;
    let xs = || points.iter().map(|p| p.x.0);
    let ys = || points.iter().map(|p| p.y.0);
    let corner = |x: Option<i64>, y: Option<i64>, by: i64| {
        Point2::new(Nm(x.unwrap_or(0) + by), Nm(y.unwrap_or(0) + by))
    };
    Copper {
        kind,
        net,
        key: NEW,
        min: corner(xs().min(), ys().min(), -half),
        max: corner(xs().max(), ys().max(), half),
    }
}
/// A pad or a via, which a track may leave with a teardrop.
struct Land {
    net: Net,
    layers: Vec<usize>,
    ring: Vec<Point2>,
}

/// Things with the boxes around them, for the few that lie near a place.
struct Placing<T> {
    all: Vec<T>,
    near: Near,
}

impl<T> Default for Placing<T> {
    fn default() -> Placing<T> {
        Placing {
            all: Vec::new(),
            near: Near::default(),
        }
    }
}

impl<T> Placing<T> {
    fn push(&mut self, area: Area, of: T) {
        self.near.push(area);
        self.all.push(of);
    }

    /// Whether `test` holds for all whose box meets `area`.
    fn all_near(&self, area: Area, test: impl Fn(&T) -> bool) -> bool {
        !self
            .near
            .any(area, |i| self.all.get(i).is_some_and(|of| !test(of)))
    }

    /// Those around `at`, in the order they came.
    fn around(&self, at: Point2) -> impl Iterator<Item = &T> {
        let near = self.near.all(area_of([&at])).into_iter();
        near.filter_map(|i| self.all.get(i))
    }
}

/// The box of a disk.
fn disk(at: Point2, diameter: Nm) -> Area {
    grown(area_of([&at]), diameter.0 / 2)
}
struct Maker<'a> {
    board: &'a Board,
    netlist: &'a Netlist,
    nets: BoardNets,
    spacing: Spacing,
    world: World,
    rules: &'a RouteRules,
    menu: ViaMenu,
    /// The stackup index of each copper layer.
    copper: Vec<usize>,
    vias: Placing<Placed>,
    drops: Placing<Drop>,
    lands: Placing<Land>,
    /// No two pieces ask for more room than this.
    reach: Nm,
}

impl Maker<'_> {
    fn net(&self, of: &Path) -> Option<(String, Net)> {
        let name = &self.netlist.net_of(of)?.name;
        Some((name.clone(), self.nets.number(name)))
    }

    /// The gap that two pieces keep on whatever layer they meet, what the voltage between them asks included.
    fn gap(&self, a: &Copper, b: &Copper) -> Nm {
        let layers = 0..self.copper.len();
        let gaps = layers.map(|l| self.spacing.clearance(a, b, l));
        gaps.max().unwrap_or(Nm::ZERO)
    }

    // ---- vias ---------------------------------------------------------------------------------------------------------

    /// The via of `spec` at `at`, if there is room for it.
    fn via(&self, spec: &GeneratedVia, at: Point2, net: Net) -> Option<Via> {
        let ends = (*self.copper.first()?, *self.copper.last()?);
        let via = vias::stated(self.board, &self.menu, self.rules, at, ends, None, spec.size);
        let position = |layer: usize| self.copper.iter().position(|c| *c == layer);
        let probe = interactive::Via {
            key: NEW,
            net,
            at,
            diameter: via.diameter,
            drill: via.drill,
            from: position(via.from)?,
            to: position(via.to)?,
            fixed: true,
        };
        let rules = Wider {
            of: &self.spacing,
            least: spec.clearance,
            holes: self.rules.hole_gap,
        };
        let own = piece(Kind::Via, net, &[at], via.diameter);
        let beside = |other: &Placed| {
            let holes = (via.drill.0 + other.drill.0) / 2 + self.rules.hole_gap.0;
            let pads = (via.diameter.0 + other.diameter.0) / 2;
            let need = if other.net == net {
                // Two pads of one net may touch, but one via in another is one too many.
                holes.max(pads)
            } else {
                let of = piece(Kind::Via, other.net, &[other.at], other.diameter);
                let gap = self.gap(&own, &of).max(spec.clearance).max(other.clearance);
                holes.max(pads + gap.0)
            };
            far(at, other.at) >= need as f64
        };
        let off = |drop: &Drop| {
            if drop.net == net {
                return true;
            }
            let of = piece(Kind::Track, drop.net, &drop.ring, Nm::ZERO);
            let need = via.diameter.0 / 2 + self.gap(&own, &of).max(spec.clearance).0;
            let near = |(a, b)| dist_sq_point_segment(at, a, b) < i128::from(need) * i128::from(need);
            !(point_in_polygon(at, &drop.ring) || sides(&drop.ring).any(near))
        };
        let around = grown(disk(at, via.diameter), self.reach.0);
        let has_room = self.vias.all_near(around, beside)
            && self.drops.all_near(around, off)
            && self.world.has_room_for_via(&rules, &probe);
        has_room.then_some(via)
    }

    fn vias_at(
        &mut self,
        points: impl IntoIterator<Item = Point2>,
        net: &Path,
        spec: &GeneratedVia,
        index: usize,
    ) -> Vec<Via> {
        let Some((name, number)) = self.net(net) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for at in points {
            if let Some(via) = self.via(spec, at, number) {
                let placed = Placed {
                    net: number,
                    at,
                    diameter: via.diameter,
                    drill: via.drill,
                    clearance: spec.clearance,
                };
                self.vias.push(disk(at, via.diameter), placed);
                out.push(Via {
                    net: Some(name.clone()),
                    by: LaidBy::Generated(index),
                    ..via
                });
            }
        }
        out
    }

    // ---- teardrops ----------------------------------------------------------------------------------------------------

    /// The teardrop of a track whose copper leaves a land on `leg`, or `None` where it has no room or no use.
    fn teardrop(
        &self,
        spec: &TeardropSpec,
        land: &[Point2],
        leg: Leg,
        layer: usize,
        net: Net,
    ) -> Option<Drop> {
        let mut long = leg.length(spec, land)?;
        for _ in 0..3 {
            if let Some(ring) = leg.outline(spec, land, long)
                && self.is_clear(&ring, layer, net)
            {
                return Some(Drop { net, layer, ring });
            }
            long /= 2.0;
        }
        None
    }

    fn is_clear(&self, ring: &[Point2], layer: usize, net: Net) -> bool {
        let line = Line {
            key: NEW,
            net,
            layer,
            width: Nm::ZERO,
            path: ring
                .iter()
                .chain(ring.first())
                .map(|p| Vertex::from(*p))
                .collect(),
            fixed: true,
        };
        let own = piece(Kind::Track, net, ring, Nm::ZERO);
        let off = |other: &Drop| {
            if other.net == net || other.layer != layer {
                return true;
            }
            let of = piece(Kind::Track, other.net, &other.ring, Nm::ZERO);
            let gap = i128::from(self.gap(&own, &of).0);
            !sides(ring).any(|(a, b)| sides(&other.ring).any(|(c, d)| segs_within(a, b, c, d, gap)))
        };
        self.drops.all_near(grown(area_of(ring), self.reach.0), off)
            && self.world.has_room(&self.spacing, &line)
    }
}

/// The straight piece of a track that leaves a pad or a via.
#[derive(Clone, Copy)]
struct Leg {
    /// Its last point on the land and the next one.
    from: Point2,
    to: Point2,
    width: Nm,
    /// Whether `to` lies on another land, which needs its half of the leg.
    is_shared: bool,
}

/// How far it is from `at` in the direction `u` to the edge of `ring`, which is around it.
fn reach(ring: &[Point2], at: Point2, u: (f64, f64)) -> Option<f64> {
    let hits = sides(ring).filter_map(|(a, b)| {
        let edge = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
        let to = ((a.x.0 - at.x.0) as f64, (a.y.0 - at.y.0) as f64);
        let across = u.0 * edge.1 - u.1 * edge.0;
        if across == 0.0 {
            return None;
        }
        let along = (to.0 * edge.1 - to.1 * edge.0) / across;
        let on = (to.0 * u.1 - to.1 * u.0) / across;
        (along >= 0.0 && (0.0..=1.0).contains(&on)).then_some(along)
    });
    hits.min_by(f64::total_cmp)
}

impl Leg {
    fn direction(&self) -> Option<(f64, f64)> {
        let long = far(self.from, self.to);
        let part = |a: Nm, b: Nm| (b.0 - a.0) as f64 / long;
        (long > 0.0).then(|| (part(self.from.x, self.to.x), part(self.from.y, self.to.y)))
    }

    /// How far the land reaches to the left and the right of the leg, up to half of the width a teardrop may have.
    fn halves(&self, spec: &TeardropSpec, land: &[Point2]) -> Option<(f64, f64)> {
        let u = self.direction()?;
        let most = spec.width.0 as f64 / 2.0;
        let half = |n| {
            Some(
                reach(land, self.from, n)?
                    .min(most)
                    .max(self.width.0 as f64 / 2.0),
            )
        };
        Some((half((-u.1, u.0))?, half((u.1, -u.0))?))
    }

    /// How far beyond the land the teardrop may reach; `None` where the land is hardly wider than the track.
    fn length(&self, spec: &TeardropSpec, land: &[Point2]) -> Option<f64> {
        let (left, right) = self.halves(spec, land)?;
        let width = self.width.0 as f64;
        let free = far(self.from, self.to) - reach(land, self.from, self.direction()?)?;
        let free = if self.is_shared { free / 2.0 } else { free };
        let long = ((left + right) / 2.0).min(spec.length.0 as f64).min(free);
        (left + right > width * 1.1 && long > width / 4.0).then_some(long)
    }

    fn outline(&self, spec: &TeardropSpec, land: &[Point2], long: f64) -> Option<Vec<Point2>> {
        let u = self.direction()?;
        let (left, right) = self.halves(spec, land)?;
        let edge = reach(land, self.from, u)?;
        let half = self.width.0 as f64 / 2.0;
        // Along the leg and to its left.
        let at = |x: f64, y: f64| {
            let x_nm = self.from.x.0 as f64 + x * u.0 - y * u.1;
            let y_nm = self.from.y.0 as f64 + x * u.1 + y * u.0;
            Some(Point2::new(
                Nm(round_f64_to_i64(x_nm)?),
                Nm(round_f64_to_i64(y_nm)?),
            ))
        };
        let tip = edge + long;
        let side = |wide: f64, sign: f64| -> Option<Vec<Point2>> {
            if !spec.curved {
                return Some(vec![at(0.0, sign * wide)?, at(tip, sign * half)?]);
            }
            let points = (0..=HOLLOW).map(|k| {
                let t = k as f64 / HOLLOW as f64;
                let (a, b, c) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
                at(b * edge + c * tip, sign * (a * wide + (b + c) * half))
            });
            points.collect()
        };
        let mut ring = side(right, -1.0)?;
        ring.extend(side(left, 1.0)?.into_iter().rev());
        ring.dedup();
        Some(ring)
    }
}

/// Where a course leaves the land around its first point: the piece with the crossing.
fn leaving(points: &[Point2], land: &[Point2]) -> Option<(Point2, Point2)> {
    let is_on = |p: Point2| point_in_polygon(p, land);
    if !is_on(*points.first()?) {
        return None;
    }
    let step = points.windows(2).find(|w| !is_on(w[1]))?;
    Some((step[0], step[1]))
}

/// The teardrop statement that holds for each net: one that names it before one for all, and of equals the first.
fn of_net<'l>(layout: &'l BoardLayout, netlist: &Netlist, net: &str) -> Option<(usize, &'l TeardropSpec)> {
    let all = || {
        let stated = layout.generated.iter().enumerate();
        stated.filter_map(|(i, g)| match &g.makes {
            Generated::Teardrops(spec) => Some((i, spec)),
            _ => None,
        })
    };
    let names = |spec: &TeardropSpec| {
        let mut nets = spec.nets.iter().flatten();
        nets.any(|n| netlist.net_of(n).is_some_and(|n| n.name == net))
    };
    all()
        .find(|(_, spec)| names(spec))
        .or_else(|| all().find(|(_, spec)| spec.nets.is_none()))
}

/// The pads and vias of a board.
fn lands(world: &World) -> Placing<Land> {
    let pads = world.solids().iter().filter(|s| s.kind == Kind::Pad);
    let pads = pads.filter_map(|s| match &s.shape {
        SolidShape::Polygon(ring) => Some(Land {
            net: s.net,
            layers: s.layers.clone(),
            ring: ring.clone(),
        }),
        SolidShape::Segment { .. } => None,
    });
    let vias = world.vias().iter().filter_map(|v| {
        let ring = circle_points(v.at, Nm(v.diameter.0 / 2), TOLERANCE, ArcFit::Inscribed).ok()?;
        Some(Land {
            net: v.net,
            layers: (v.from..=v.to).collect(),
            ring,
        })
    });
    let mut out = Placing::default();
    for land in pads.chain(vias) {
        out.push(area_of(&land.ring), land);
    }
    out
}

fn teardrops(maker: &mut Maker<'_>, layout: &BoardLayout) -> Vec<CopperItem> {
    let mut out = Vec::new();
    for item in &maker.board.copper {
        let (CopperGeometry::Track { points, width }, Some(name)) = (&item.geometry, &item.net) else {
            continue;
        };
        let Some((index, spec)) = of_net(layout, maker.netlist, name) else {
            continue;
        };
        let Some(layer) = maker.copper.iter().position(|l| *l == item.layer) else {
            continue;
        };
        let net = maker.nets.number(name);
        let on = |l: &&Land| l.net == net && l.layers.contains(&layer);
        let back: Vec<Point2> = points.iter().rev().copied().collect();
        for course in [points, &back] {
            let Some(first) = course.first() else { continue };
            let mut lands = maker.lands.around(*first).filter(on);
            let left = lands.find_map(|land| Some((&land.ring, leaving(course, &land.ring)?)));
            let Some((land, (from, to))) = left else { continue };
            let mut lands = maker.lands.around(to).filter(on);
            let is_shared = lands.any(|l| point_in_polygon(to, &l.ring));
            let leg = Leg {
                from,
                to,
                width: *width,
                is_shared,
            };
            let Some(drop) = maker.teardrop(spec, land, leg, layer, net) else {
                continue;
            };
            let Ok(shape) = Shape::polygon(&drop.ring) else {
                continue;
            };
            out.push(CopperItem {
                layer: item.layer,
                net: item.net.clone(),
                geometry: CopperGeometry::Area(shape),
                by: LaidBy::Generated(index),
            });
            maker.drops.push(area_of(&drop.ring), drop);
        }
    }
    out
}

// ---- fences ---------------------------------------------------------------------------------------------------------------

/// Points around the tracks, `offset` from their centre lines and at most `pitch` apart along the way.
fn fence(board: &Board, spec: &FenceSpec) -> Vec<Point2> {
    let of = board.copper.iter().filter_map(|c| match (&c.by, &c.geometry) {
        (LaidBy::Track { path, .. }, CopperGeometry::Track { points, .. }) if spec.tracks.contains(path) => {
            stroke_track(points, Nm(2 * spec.offset.0), TOLERANCE).ok()
        }
        _ => None,
    });
    let of: Vec<Shape> = of.collect();
    let around = Shape::union_all(&of);
    around
        .rings()
        .flat_map(|ring| spaced(ring.points(), spec.pitch))
        .collect()
}

/// Points along a closed line, evenly spaced from its first one on.
fn spaced(ring: &[Point2], pitch: Nm) -> Vec<Point2> {
    let whole: f64 = sides(ring).map(|(a, b)| far(a, b)).sum();
    let Some(count) = round_f64_to_i64((whole / pitch.0 as f64).ceil()).filter(|n| *n > 0) else {
        return Vec::new();
    };
    let step = whole / count as f64;
    let mut out = Vec::new();
    let mut gone = 0.0;
    for (a, b) in sides(ring) {
        let long = far(a, b);
        while (out.len() as i64) < count && out.len() as f64 * step < gone + long {
            let share = (out.len() as f64 * step - gone) / long;
            let part = |p: Nm, q: Nm| round_f64_to_i64(p.0 as f64 + (q.0 - p.0) as f64 * share).map(Nm);
            let (Some(x), Some(y)) = (part(a.x, b.x), part(a.y, b.y)) else {
                return out;
            };
            out.push(Point2::new(x, y));
        }
        gone += long;
    }
    out
}

// ---- the board ------------------------------------------------------------------------------------------------------------

/// Lays what `layout` asks for on `board`, which has its tracks and vias and no pours yet. Says whether there is anything.
pub(crate) fn lay(
    design: &Design,
    board: &mut Board,
    layout: &BoardLayout,
    footprints: &Footprints,
    rules: &RouteRules,
) -> bool {
    if layout.generated.is_empty() {
        return false;
    }
    let netlist = design.netlist();
    let (parts, nets) = from_board(design, board, layout, footprints, rules, |_| false);
    let spacing = Spacing::of(design, layout, &nets, rules, None, board);
    let asked = layout.generated.iter().map(|g| match &g.makes {
        Generated::Teardrops(_) => Nm::ZERO,
        Generated::Fence(spec) => spec.via.clearance,
        Generated::Stitching(spec) => spec.via.clearance,
    });
    let reach = asked.fold(spacing.max_clearance().max(rules.hole_gap), Nm::max);
    let world = World::new(parts);
    let mut maker = Maker {
        board,
        netlist: &netlist,
        nets,
        spacing,
        lands: lands(&world),
        reach,
        world,
        rules,
        menu: ViaMenu::of(board, rules),
        copper: board.stackup.copper(),
        vias: Placing::default(),
        drops: Placing::default(),
    };
    let copper = teardrops(&mut maker, layout);
    let mut vias = Vec::new();
    for (index, stated) in layout.generated.iter().enumerate() {
        vias.extend(match &stated.makes {
            Generated::Teardrops(_) => Vec::new(),
            Generated::Fence(spec) => {
                let points = fence(maker.board, spec);
                maker.vias_at(points, &spec.net, &spec.via, index)
            }
            Generated::Stitching(spec) => {
                let frame = maker.board.placements.frame(&stated.instance).unwrap_or_default();
                let points = spec.at.iter().filter_map(|p| frame.apply_point(*p));
                let points: Vec<Point2> = points.collect();
                maker.vias_at(points, &spec.net, &spec.via, index)
            }
        });
    }
    let any = !(copper.is_empty() && vias.is_empty());
    board.copper.extend(copper);
    board.vias.extend(vias);
    any
}

/// Takes the generated vias away that touch copper of their net on fewer than two layers of `board`, which has its pours.
/// Says whether there was one.
pub(crate) fn drop_idle(board: &mut Board) -> bool {
    let copper = &board.copper;
    // A plane has a ring around everything that crosses it, and is asked about every via.
    let planes: Vec<Option<Rings<'_>>> = copper
        .iter()
        .map(|item| match &item.geometry {
            CopperGeometry::Area(shape) if matches!(item.by, LaidBy::Zone(_)) => Some(Rings::of(shape)),
            _ => None,
        })
        .collect();
    let near = Near::of(copper.iter().map(|item| match &item.geometry {
        CopperGeometry::Area(shape) => area_of_shape(shape),
        CopperGeometry::Track { points, width } => grown(area_of(points), width.0 / 2),
    }));
    let joins = |via: &Via, i: usize| match (copper.get(i).map(|c| &c.geometry), planes.get(i)) {
        (_, Some(Some(plane))) => plane.contains(via.at),
        (Some(CopperGeometry::Area(shape)), _) => shape.contains(via.at),
        (Some(CopperGeometry::Track { points, width }), _) => {
            let near = i128::from((width.0 + via.diameter.0) / 2);
            let mut legs = points.windows(2);
            legs.any(|w| dist_sq_point_segment(via.at, w[0], w[1]) < near * near)
        }
        (None, _) => false,
    };
    let is_idle = |via: &Via| {
        if !via.by.is_generated() {
            return false;
        }
        let mut first = None;
        let joins_two = near.any(disk(via.at, via.diameter), |i| {
            let Some(item) = copper.get(i) else { return false };
            let is_new = first != Some(item.layer) && (via.from..=via.to).contains(&item.layer);
            if !is_new || item.net != via.net || !joins(via, i) {
                return false;
            }
            first.replace(item.layer).is_some()
        });
        !joins_two
    };
    let idle: Vec<bool> = board.vias.iter().map(is_idle).collect();
    let mut at = idle.iter();
    board.vias.retain(|_| !at.next().copied().unwrap_or(false));
    idle.contains(&true)
}

/// A finding for each fence and each stitching that has no via on the finished board.
pub(crate) fn unmet(board: &Board, layout: &BoardLayout) -> Vec<Diagnostic> {
    let made: BTreeSet<usize> = board.vias.iter().filter_map(|v| generated(&v.by)).collect();
    let laid = |track: &Path| {
        let mut by = board.copper.iter().map(|c| &c.by);
        by.any(|by| matches!(by, LaidBy::Track { path, .. } if path == track))
    };
    let stated = layout.generated.iter().enumerate();
    let empty = stated.filter(|(i, _)| !made.contains(i));
    let said = empty.filter_map(|(_, of)| {
        let (what, net) = match &of.makes {
            Generated::Teardrops(_) => return None,
            // The router reports a track without copper.
            Generated::Fence(spec) if !spec.tracks.iter().all(laid) => return None,
            Generated::Fence(spec) => ("this fence", &spec.net),
            Generated::Stitching(spec) => ("this stitching", &spec.net),
        };
        let message = format!(
            "{what} has no via: nowhere is there room for one that joins copper of `{net}` on two layers"
        );
        Some(
            Diagnostic::warning(codes::ROUTE_GENERATED, of.span, message)
                .with_hint("pour the net on two layers (`zone`), or state other points, a smaller via or a smaller clearance"),
        )
    });
    said.collect()
}

fn generated(by: &LaidBy) -> Option<usize> {
    match by {
        LaidBy::Generated(index) => Some(*index),
        _ => None,
    }
}
