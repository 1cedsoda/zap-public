//! Distances measured without the engine's code: floating point, every pair, no index, arcs as arcs.

use zap_base::num::{Nm, Point2};

use crate::route::interactive::{Copper, Kind, Rules, SolidShape, World};

type P = (f64, f64);

#[derive(Clone, Debug)]
enum Shape {
    Capsule(P, P, f64),
    /// Center, radius, start angle, counter-clockwise sweep, half width.
    Arc(P, f64, f64, f64, f64),
    Polygon(Vec<P>),
}

#[derive(Clone, Debug)]
struct Piece {
    layer: usize,
    copper: Copper,
    /// Pieces of one line or one via are not compared with each other.
    owner: (u8, usize),
    shape: Shape,
}

fn f(p: Point2) -> P {
    (p.x.0 as f64, p.y.0 as f64)
}

fn point_seg(p: P, a: P, b: P) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

fn seg_seg(a: P, b: P, c: P, d: P) -> f64 {
    let cross = |o: P, p: P, q: P| (p.0 - o.0) * (q.1 - o.1) - (p.1 - o.1) * (q.0 - o.0);
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    if ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0)) {
        return 0.0;
    }
    point_seg(a, c, d)
        .min(point_seg(b, c, d))
        .min(point_seg(c, a, b))
        .min(point_seg(d, a, b))
}

fn inside(p: P, ring: &[P]) -> bool {
    let mut odd = false;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) * (b.0 - a.0) / (b.1 - a.1) {
            odd = !odd;
        }
    }
    odd
}

/// Capsules that stand for the shape; an arc becomes `n` chords.
fn capsules(s: &Shape, n: i32) -> Vec<(P, P, f64)> {
    match s {
        Shape::Capsule(a, b, r) => vec![(*a, *b, *r)],
        Shape::Arc(c, r, start, sweep, half) => {
            let on = |k: i32| {
                let t = start + sweep * f64::from(k) / f64::from(n);
                (c.0 + r * t.cos(), c.1 + r * t.sin())
            };
            (0..n).map(|k| (on(k), on(k + 1), *half)).collect()
        }
        Shape::Polygon(ring) => (0..ring.len())
            .map(|i| (ring[i], ring[(i + 1) % ring.len()], 0.0))
            .collect(),
    }
}

/// How far a point of an arc lies from its 50 chords at most.
fn coarse(s: &Shape) -> f64 {
    match s {
        Shape::Arc(_, r, _, sweep, _) => r * (sweep / 50.0).powi(2) / 8.0,
        _ => 0.0,
    }
}

/// The distance, or some value above `enough` when it is larger.
fn distance(a: &Shape, b: &Shape, enough: f64) -> f64 {
    let arcs = coarse(a) + coarse(b);
    let rough = between(a, b, 50);
    if arcs <= 0.0 || rough > enough + arcs + 1.0 {
        return rough;
    }
    between(a, b, 2000)
}

fn between(a: &Shape, b: &Shape, chords: i32) -> f64 {
    let (ca, cb) = (capsules(a, chords), capsules(b, chords));
    for (s, other) in [(a, &cb), (b, &ca)] {
        if let Shape::Polygon(ring) = s
            && other.iter().any(|(p, _, _)| inside(*p, ring))
        {
            return 0.0;
        }
    }
    let mut best = f64::INFINITY;
    for (p, q, r) in &ca {
        for (s, t, u) in &cb {
            best = best.min(seg_seg(*p, *q, *s, *t) - r - u);
        }
    }
    best
}

fn copper(kind: Kind, net: Option<u32>, key: u64, corners: &[Point2]) -> Copper {
    let xs = || corners.iter().map(|p| p.x.0);
    let ys = || corners.iter().map(|p| p.y.0);
    Copper {
        kind,
        net,
        key,
        min: Point2::new(Nm(xs().min().unwrap()), Nm(ys().min().unwrap())),
        max: Point2::new(Nm(xs().max().unwrap()), Nm(ys().max().unwrap())),
    }
}

fn pieces(world: &World) -> Vec<Piece> {
    let holes = world.layers();
    let mut out = Vec::new();
    for (i, id) in world.line_ids().enumerate() {
        let line = world.line(id).unwrap();
        let half = line.width.0 as f64 / 2.0;
        for w in line.path.windows(2) {
            let shape = match w[0].arc {
                None => Shape::Capsule(f(w[0].at), f(w[1].at), half),
                Some(arc) => {
                    let (from, to) = if arc.clockwise {
                        (w[1].at, w[0].at)
                    } else {
                        (w[0].at, w[1].at)
                    };
                    let c = f(arc.center);
                    let angle = |p: Point2| (f(p).1 - c.1).atan2(f(p).0 - c.0);
                    let sweep = (angle(to) - angle(from)).rem_euclid(std::f64::consts::TAU);
                    let radius = (f(from).0 - c.0).hypot(f(from).1 - c.1);
                    Shape::Arc(c, radius, angle(from), sweep, half)
                }
            };
            out.push(Piece {
                layer: line.layer,
                copper: copper(Kind::Track, line.net, line.key, &[w[0].at, w[1].at]),
                owner: (0, i),
                shape,
            });
        }
    }
    for (i, via) in world.vias().iter().enumerate() {
        let c = copper(Kind::Via, via.net, via.key, &[via.at]);
        let disc = |d: Nm| Shape::Capsule(f(via.at), f(via.at), d.0 as f64 / 2.0);
        for layer in via.from..=via.to {
            out.push(Piece {
                layer,
                copper: c,
                owner: (1, i),
                shape: disc(via.diameter),
            });
        }
        out.push(Piece {
            layer: holes,
            copper: c,
            owner: (1, i),
            shape: disc(via.drill),
        });
    }
    for (i, solid) in world.solids().iter().enumerate() {
        let (shape, corners) = match &solid.shape {
            SolidShape::Segment { a, b, width } => {
                (Shape::Capsule(f(*a), f(*b), width.0 as f64 / 2.0), vec![*a, *b])
            }
            SolidShape::Polygon(ring) => (Shape::Polygon(ring.iter().map(|p| f(*p)).collect()), ring.clone()),
        };
        for &layer in &solid.layers {
            out.push(Piece {
                layer,
                copper: copper(solid.kind, solid.net, solid.key, &corners),
                owner: (2, i),
                shape: shape.clone(),
            });
        }
        if let Some(h) = solid.hole {
            out.push(Piece {
                layer: holes,
                copper: copper(solid.kind, solid.net, solid.key, &[h.a, h.b]),
                owner: (2, i),
                shape: Shape::Capsule(f(h.a), f(h.b), h.width.0 as f64 / 2.0),
            });
        }
    }
    out
}

/// The gap between line `key` and the solid `pad`, whatever their nets.
pub fn nearest_own(world: &World, key: u64, pad: u64) -> f64 {
    let all = pieces(world);
    let of = |kind: Kind, key: u64| {
        all.iter()
            .filter(move |p| p.copper.kind == kind && p.copper.key == key)
    };
    of(Kind::Track, key)
        .flat_map(|a| of(Kind::Pad, pad).map(|b| distance(&a.shape, &b.shape, f64::INFINITY)))
        .fold(f64::INFINITY, f64::min)
}
/// Every pair of pieces nearer than the rules allow, by more than two nanometres of rounding.
pub fn violations(world: &World, rules: &dyn Rules) -> Vec<String> {
    let all = pieces(world);
    let mut out = Vec::new();
    for (i, a) in all.iter().enumerate() {
        for b in &all[i + 1..] {
            let on_holes = a.layer == world.layers();
            let same = a.copper.net.is_some() && a.copper.net == b.copper.net && !on_holes;
            if a.layer != b.layer || a.owner == b.owner || same || (a.owner.0 == 2 && b.owner.0 == 2) {
                continue;
            }
            let need = if on_holes {
                rules.hole_to_hole(&a.copper, &b.copper).0
            } else {
                rules.clearance(&a.copper, &b.copper, a.layer).0
            } as f64;
            let gap = distance(&a.shape, &b.shape, need);
            if gap < need - 2.0 {
                out.push(format!(
                    "{:?} and {:?} on {}: {gap} < {need}",
                    a.copper, b.copper, a.layer
                ));
            }
        }
    }
    out
}
