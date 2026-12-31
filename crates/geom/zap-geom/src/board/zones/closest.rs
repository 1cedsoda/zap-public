//! How near a finished pour comes to the copper it has to keep clear of, measured on that copper as it is made: a track
//! with round ends, a via as a circle, a pad with round corners. The shapes that the pour and the rules work with have
//! chords in place of the arcs, up to [`TOLERANCE`](super::TOLERANCE) within them.

use zap_base::num::{Nm, Point2};
use zap_model::{Design, ZoneSpec};

use super::via_layers;
use crate::board::copper::{CopperGeometry, LaidBy};
use crate::board::footprint::{Footprints, parts_at};
use crate::board::{Board, near};
use crate::footprint::{Pad, PadKind, PadShape};
use crate::poly::Shape;

type Segment = (Point2, Point2);

/// All that is at most `radius` away from some segments, on some layers.
struct Copper {
    net: Option<String>,
    layers: Vec<usize>,
    core: Vec<Segment>,
    radius: f64,
    /// The zone it is poured by.
    zone: Option<usize>,
}

/// Where the pour of a zone is nearest to something it keeps clear of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Closest {
    /// By its index in the layout.
    pub zone: usize,
    pub clearance: Nm,
    /// In nanometers.
    pub gap: f64,
    pub at: Point2,
}

impl Closest {
    /// By how many nanometers it is nearer than it may be.
    pub fn short(&self) -> f64 {
        self.clearance.0 as f64 - self.gap
    }
}

/// What lies farther than that beyond the clearance is not measured.
const BEYOND: i64 = 50_000;

/// For each zone of `zones` with copper on `board` the nearest copper of another net and, second, the nearest edge of the
/// board, where they are about as near as the clearance.
pub fn closest(
    zones: &[ZoneSpec],
    design: &Design,
    board: &Board,
    footprints: &Footprints,
) -> Vec<[Option<Closest>; 2]> {
    let copper = copper(design, board, footprints);
    let edge: Vec<Segment> = std::iter::once(&board.outline.outer)
        .chain(&board.outline.holes)
        .flat_map(|ring| around(ring))
        .collect();
    let mut out = Vec::new();
    for item in &board.copper {
        let (CopperGeometry::Area(shape), LaidBy::Zone(zone)) = (&item.geometry, &item.by) else {
            continue;
        };
        let Some(spec) = zones.get(*zone) else { continue };
        let ours: Vec<Segment> = segments(shape);
        let mut nearest: [Option<Closest>; 2] = [None, None];
        let mut look = |slot: usize, theirs: &[Segment], radius: f64| {
            let reach = spec.clearance.0 + BEYOND + radius as i64;
            let ends = theirs.iter().flat_map(|(a, b)| [a, b]);
            let area = near::grown(near::area_of(ends), reach);
            for a in ours.iter().filter(|(a, b)| meets(area, *a, *b)) {
                for b in theirs {
                    let (apart, at) = apart(*a, *b);
                    let gap = apart - radius;
                    if gap < reach as f64 - radius && nearest[slot].is_none_or(|n| gap < n.gap) {
                        nearest[slot] = Some(Closest {
                            zone: *zone,
                            clearance: spec.clearance,
                            gap,
                            at,
                        });
                    }
                }
            }
        };
        for other in &copper {
            let after = |theirs: usize| {
                // The one poured later keeps clear of the other.
                let order = |i: usize| zones.get(i).map(|z| (std::cmp::Reverse(z.priority), i));
                order(theirs) < order(*zone)
            };
            if other.net == item.net || !other.layers.contains(&item.layer) || !other.zone.is_none_or(after) {
                continue;
            }
            look(0, &other.core, other.radius);
        }
        look(1, &edge, 0.0);
        out.push(nearest);
    }
    out
}

/// What lies nearest beside a track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beside {
    /// The track by its index in [`Board::copper`].
    pub item: usize,
    /// In nanometers from edge to edge.
    pub gap: f64,
    pub at: Point2,
}

/// For each track on `board` the nearest copper of another net, or hole without copper, on its layer; poured areas give
/// way to tracks and do not count.
pub fn beside_tracks(design: &Design, board: &Board, footprints: &Footprints) -> Vec<Beside> {
    let copper = copper(design, board, footprints);
    let mut out = Vec::new();
    for (index, item) in board.copper.iter().enumerate() {
        let CopperGeometry::Track { points, width } = &item.geometry else {
            continue;
        };
        let mut nearest: Option<Beside> = None;
        let others = copper
            .iter()
            .filter(|c| c.net != item.net && c.zone.is_none() && c.layers.contains(&item.layer));
        for other in others {
            for ours in points.windows(2) {
                for theirs in &other.core {
                    let (apart, at) = apart((ours[0], ours[1]), *theirs);
                    let gap = apart - other.radius - width.0 as f64 / 2.0;
                    if nearest.is_none_or(|n| gap < n.gap) {
                        nearest = Some(Beside { item: index, gap, at });
                    }
                }
            }
        }
        out.extend(nearest);
    }
    out
}
fn copper(design: &Design, board: &Board, footprints: &Footprints) -> Vec<Copper> {
    let netlist = design.netlist();
    let mut out = Vec::new();
    for part in parts_at(design, &board.placements, footprints) {
        let Some(world) = &part.world else { continue };
        for (index, pad) in part.part.footprint.pads.iter().enumerate() {
            let Some(center) = world.frame.apply_point(pad.center) else {
                continue;
            };
            let (core, radius) = pad_core(pad);
            let placed = |p: Point2| world.frame.apply_point(p);
            let core = core
                .into_iter()
                .filter_map(|(a, b)| Some((placed(a)?, placed(b)?)));
            let pin = part.part.pins.get(index).and_then(Option::as_ref);
            let pin = pin.filter(|_| !matches!(pad.kind, PadKind::Hole(_)));
            out.push(Copper {
                net: pin.and_then(|p| netlist.net_of(p)).map(|n| n.name.clone()),
                layers: board.pad_layers(pad.kind, world.side, center).to_vec(),
                core: core.collect(),
                radius,
                zone: None,
            });
        }
    }
    for item in &board.copper {
        let (core, radius) = match &item.geometry {
            CopperGeometry::Track { points, width } => {
                let legs = points.windows(2).map(|w| (w[0], w[1]));
                (legs.collect(), width.0 as f64 / 2.0)
            }
            CopperGeometry::Area(shape) => (segments(shape), 0.0),
        };
        out.push(Copper {
            net: item.net.clone(),
            layers: vec![item.layer],
            core,
            radius,
            zone: match item.by {
                LaidBy::Zone(zone) => Some(zone),
                _ => None,
            },
        });
    }
    let layers = board.stackup.copper();
    out.extend(board.vias.iter().map(|via| Copper {
        net: via.net.clone(),
        layers: via_layers(via, &layers),
        core: vec![(via.at, via.at)],
        radius: via.diameter.0 as f64 / 2.0,
        zone: None,
    }));
    out
}

/// A pad in the frame of its footprint; of a hole without copper the hole.
fn pad_core(pad: &Pad) -> (Vec<Segment>, f64) {
    if let (PadKind::Hole(_), Some((a, b, width))) = (pad.kind, pad.bore()) {
        return (vec![(a, b)], width.0 as f64 / 2.0);
    }
    if let Some(points) = &pad.polygon {
        return (around(points).collect(), 0.0);
    }
    let radius = pad.shape.radius(pad.size.0.min(pad.size.1)).0;
    let (x, y) = (pad.size.0.0 / 2 - radius, pad.size.1.0 / 2 - radius);
    let corner = |sx: i64, sy: i64| Point2::new(Nm(pad.center.x.0 + sx * x), Nm(pad.center.y.0 + sy * y));
    let corners = vec![corner(-1, -1), corner(1, -1), corner(1, 1), corner(-1, 1)];
    let is_round = !matches!(pad.shape, PadShape::Rect);
    let radius = if is_round { radius as f64 } else { 0.0 };
    (around(&pad.turned(corners)).collect(), radius)
}

fn around(ring: &[Point2]) -> impl Iterator<Item = Segment> + '_ {
    let next = ring.iter().cycle().skip(1);
    ring.iter().copied().zip(next.copied())
}

fn segments(shape: &Shape) -> Vec<Segment> {
    shape.rings().flat_map(|ring| around(ring.points())).collect()
}

fn meets(area: near::Area, a: Point2, b: Point2) -> bool {
    a.x.0.min(b.x.0) <= area.2
        && a.x.0.max(b.x.0) >= area.0
        && a.y.0.min(b.y.0) <= area.3
        && a.y.0.max(b.y.0) >= area.1
}

/// The distance of two segments, and the end of one where they are as near; nothing if they cross.
fn apart(a: Segment, b: Segment) -> (f64, Point2) {
    let cross = |o: Point2, p: Point2, q: Point2| {
        let of = |p: Point2| (i128::from(p.x.0 - o.x.0), i128::from(p.y.0 - o.y.0));
        let (p, q) = (of(p), of(q));
        (p.0 * q.1 - p.1 * q.0).signum()
    };
    let splits = |(p, q): Segment, (r, s): Segment| cross(p, q, r) * cross(p, q, s) < 0;
    if splits(a, b) && splits(b, a) {
        return (0.0, a.0);
    }
    let all = [(a.0, b), (a.1, b), (b.0, a), (b.1, a)].map(|(p, s)| (from_segment(p, s), p));
    all.into_iter()
        .fold((f64::INFINITY, a.0), |n, m| if m.0 < n.0 { m } else { n })
}

fn from_segment(p: Point2, (a, b): Segment) -> f64 {
    let of = |a: Point2, b: Point2| ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
    let ((dx, dy), (px, py)) = (of(a, b), of(a, p));
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        ((px * dx + py * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    zap_base::num::math::hypot(px - t * dx, py - t * dy)
}
