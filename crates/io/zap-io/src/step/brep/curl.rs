//! A flat strip rolled about an axis, as a bend of a flexible board is. Where the edges of the strip run along and
//! across the axis its faces are planes and cylinders; any other strip becomes triangles whose corners lie on the
//! rolled one.

use std::collections::BTreeMap;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, math};
use zap_geom::cad::ModelPart;

use super::{Bound, Brep, Builder, Curve, Edge, Face, P3, Surface, cross, dot, newell, reduce};

/// Coordinates that rounding moved apart by less are one.
const SNAP: i64 = 3;
/// A unit vector's length.
const UNIT: f64 = 1e9;
/// How far the chords of a faceted strip may lie from its arc, in nanometres.
const CHORD: f64 = 2_000.0;
/// The least radius of a cylinder that is not taken for an edge.
const LEAST_RADIUS: i64 = 100;

/// A strip and the roll it lies on. The axis of the roll is the x axis; at the start of the strip the material lies at
/// `z = inner..outer`, and it turns towards y.
#[derive(Clone, Debug)]
pub struct Rolled {
    /// The outline of the strip and its openings, either way round: along the axis, and from the start of the strip.
    pub rings: Vec<Vec<[i64; 2]>>,
    /// Of the strip from its start to its end, in nanometres.
    pub length: f64,
    /// What it turns by over that length: more than nothing, at most half a turn.
    pub angle: f64,
    pub inner: i64,
    pub outer: i64,
}

/// The solid of a rolled strip: exact, or the triangles of its faces.
#[derive(Clone, Debug)]
pub enum Roll {
    Exact(Brep),
    Facets(ModelPart),
}

/// `None` for a strip without an area or a thickness.
pub fn roll(strip: &Rolled) -> Option<Roll> {
    if strip.outer <= strip.inner || strip.angle <= 0.0 || strip.length <= 0.0 {
        return None;
    }
    let strip = strip.snapped();
    if strip.rings.is_empty() {
        return None;
    }
    if strip.inner >= LEAST_RADIUS
        && strip.is_square()
        && let Some(brep) = strip.exact()
    {
        return Some(Roll::Exact(brep));
    }
    strip.facets().map(Roll::Facets)
}

/// The first of the values that lie together, for each of them.
fn snap(values: impl Iterator<Item = i64>, fixed: &[i64]) -> BTreeMap<i64, i64> {
    let mut all: Vec<i64> = values.collect();
    all.sort_unstable();
    all.dedup();
    let mut out = BTreeMap::new();
    let mut last: Option<i64> = None;
    for v in all {
        let to = match (fixed.iter().find(|f| (v - **f).abs() <= SNAP), last) {
            (Some(f), _) => *f,
            (None, Some(l)) if v - l <= SNAP => l,
            _ => v,
        };
        last = Some(to);
        out.insert(v, to);
    }
    out
}

fn area(ring: &[[i64; 2]]) -> i128 {
    let lifted: Vec<P3> = ring.iter().map(|p| [p[0], p[1], 0]).collect();
    dot(newell(&lifted), [0, 0, 1])
}

impl Rolled {
    /// Without what rounding did to straight lines, the outer ring counterclockwise and the openings clockwise.
    fn snapped(&self) -> Rolled {
        let points = || self.rings.iter().flatten();
        let end = round_f64_to_i64(self.length).unwrap_or(0);
        let along = snap(points().map(|p| p[0]), &[]);
        let into = snap(points().map(|p| p[1].clamp(0, end)), &[0, end]);
        let mut rings: Vec<Vec<[i64; 2]>> = Vec::new();
        for ring in &self.rings {
            let mut out: Vec<[i64; 2]> = Vec::new();
            for p in ring {
                let p = [along[&p[0]], into[&p[1].clamp(0, end)]];
                if out.last() != Some(&p) {
                    out.push(p);
                }
            }
            while out.len() > 1 && out.first() == out.last() {
                out.pop();
            }
            // Corners on a straight line.
            let n = out.len();
            let kept: Vec<[i64; 2]> = (0..n)
                .filter(|i| {
                    let [a, b, c] = [out[(i + n - 1) % n], out[*i], out[(i + 1) % n]];
                    (0..2).all(|k| a[k] != b[k] || b[k] != c[k])
                })
                .map(|i| out[i])
                .collect();
            let turned = area(&kept);
            if kept.len() < 3 || turned == 0 {
                if rings.is_empty() {
                    break;
                }
                continue;
            }
            let mut kept = kept;
            if (turned < 0) != !rings.is_empty() {
                kept.reverse();
            }
            rings.push(kept);
        }
        Rolled { rings, ..*self }
    }

    fn is_square(&self) -> bool {
        self.rings.iter().all(|ring| {
            let next = |i: usize| ring[(i + 1) % ring.len()];
            (0..ring.len()).all(|i| ring[i][0] == next(i)[0] || ring[i][1] == next(i)[1])
        })
    }

    /// Sine and cosine of the turn at a place of the strip.
    fn turn(&self, into: i64) -> (f64, f64) {
        let angle = self.angle * (into as f64 / self.length).clamp(0.0, 1.0);
        let (sin, cos) = math::sin_cos(angle);
        // Exact at quarter and half turns.
        let clean = |v: f64| if v.abs() < 1e-12 { 0.0 } else { v };
        (clean(sin), clean(cos))
    }

    fn point(&self, p: [i64; 2], radius: i64) -> P3 {
        let (sin, cos) = self.turn(p[1]);
        let r = radius as f64;
        [
            p[0],
            round_f64_to_i64(r * sin).unwrap_or(0),
            round_f64_to_i64(r * cos).unwrap_or(0),
        ]
    }

    fn exact(&self) -> Option<Brep> {
        let mut b = Builder::default();
        let mut arcs: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let away = |from: i64, to: i64| {
            let (sin, cos) = self.turn(from.midpoint(to));
            let part = |v: f64| round_f64_to_i64(-v * UNIT).unwrap_or(0);
            [0, part(sin), part(cos)]
        };
        let mut edge = |b: &mut Builder, p: [i64; 2], q: [i64; 2], radius: i64| {
            let (from, to) = (self.point(p, radius), self.point(q, radius));
            if p[1] == q[1] {
                return b.line(from, to);
            }
            let (from, to) = (b.vertex(from), b.vertex(to));
            let forward = p[1] < q[1];
            let (start, end) = if forward { (from, to) } else { (to, from) };
            let made = *arcs.entry((start, end)).or_insert_with(|| {
                b.brep.edges.push(Edge {
                    start,
                    end,
                    curve: Curve::Circle {
                        center: [p[0], 0, 0],
                        axis: [-1, 0, 0],
                        x: away(p[1], q[1]),
                        radius,
                    },
                });
                b.brep.edges.len() - 1
            });
            (made, forward)
        };
        let cylinder = |radius: i64, bounds: Vec<Bound>| {
            let ends = self.rings.iter().flatten().map(|p| p[1]);
            let (low, high) = (ends.clone().min()?, ends.max()?);
            Some(Face {
                surface: Surface::Cylinder {
                    origin: [0; 3],
                    axis: [1, 0, 0],
                    x: away(low, high),
                    radius,
                },
                same_sense: radius == self.outer,
                bounds,
            })
        };
        for radius in [self.outer, self.inner] {
            let mut bounds = Vec::new();
            for (i, ring) in self.rings.iter().enumerate() {
                let n = ring.len();
                let mut edges: Vec<(usize, bool)> = (0..n)
                    .map(|k| edge(&mut b, ring[k], ring[(k + 1) % n], radius))
                    .collect();
                if radius == self.inner {
                    edges.reverse();
                    edges.iter_mut().for_each(|(_, forward)| *forward = !*forward);
                }
                bounds.push(Bound { outer: i == 0, edges });
            }
            b.brep.faces.push(cylinder(radius, bounds)?);
        }
        for ring in &self.rings {
            for (k, &p) in ring.iter().enumerate() {
                let q = ring[(k + 1) % ring.len()];
                let low = edge(&mut b, p, q, self.inner);
                let high = edge(&mut b, p, q, self.outer);
                let rise = b.line(self.point(q, self.inner), self.point(q, self.outer));
                let fall = b.line(self.point(p, self.outer), self.point(p, self.inner));
                let (sin, cos) = self.turn(p[1]);
                let up = [0.0, sin, cos].map(|v| round_f64_to_i64(v * UNIT).unwrap_or(0));
                let normal = if p[1] == q[1] {
                    cross([(q[0] - p[0]).signum(), 0, 0], up)
                } else {
                    [i128::from((q[1] - p[1]).signum()), 0, 0]
                };
                b.brep.faces.push(Face {
                    surface: Surface::Plane {
                        origin: self.point(p, self.inner),
                        normal: reduce(normal)?,
                        x: reduce(up.map(i128::from))?,
                    },
                    same_sense: true,
                    bounds: vec![Bound {
                        outer: true,
                        edges: vec![low, rise, (high.0, !high.1), fall],
                    }],
                });
            }
        }
        Some(b.brep)
    }

    /// The strip cut across at every corner and where the roll has turned on by a step. Neighbouring cuts share every
    /// corner on their common line, so the faces close.
    fn facets(&self) -> Option<ModelPart> {
        let mut sides: Vec<([i64; 2], [i64; 2])> = Vec::new();
        let mut cuts: Vec<i64> = self.steps();
        for ring in &self.rings {
            for (i, &p) in ring.iter().enumerate() {
                let q = ring[(i + 1) % ring.len()];
                cuts.push(p[1]);
                if p[1] != q[1] {
                    sides.push(if p[1] < q[1] { (p, q) } else { (q, p) });
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        let across = |(p, q): &([i64; 2], [i64; 2]), at: i64| {
            let part = (at - p[1]) as f64 / (q[1] - p[1]) as f64;
            match at {
                _ if at == p[1] => p[0],
                _ if at == q[1] => q[0],
                _ => p[0] + round_f64_to_i64((q[0] - p[0]) as f64 * part).unwrap_or(0),
            }
        };
        // Between two cuts: the left and the right end at the lower and at the upper one.
        type Tile = [[i64; 2]; 2];
        let mut rows: Vec<Vec<Tile>> = Vec::new();
        let mut on: Vec<Vec<i64>> = vec![Vec::new(); cuts.len()];
        for (j, pair) in cuts.windows(2).enumerate() {
            let (low, high) = (pair[0], pair[1]);
            let mut row: Vec<[i64; 2]> = sides
                .iter()
                .filter(|(p, q)| p[1] <= low && q[1] >= high)
                .map(|side| [across(side, low), across(side, high)])
                .collect();
            row.sort_unstable_by_key(|[a, b]| (a.saturating_add(*b), *a));
            let tiles: Vec<Tile> = row
                .as_chunks::<2>()
                .0
                .iter()
                .map(|t| [[t[0][0], t[1][0]], [t[0][1], t[1][1]]])
                .collect();
            for tile in &tiles {
                on[j].extend(tile[0]);
                on[j + 1].extend(tile[1]);
            }
            rows.push(tiles);
        }
        for line in &mut on {
            line.sort_unstable();
            line.dedup();
        }
        let mut part = ModelPart {
            name: String::new(),
            color: None,
            positions: Vec::new(),
            indices: Vec::new(),
        };
        let mut triangle = |corners: [([i64; 2], i64); 3]| {
            for (p, radius) in corners {
                part.indices
                    .push(u32::try_from(part.positions.len()).unwrap_or(u32::MAX));
                part.positions.push(self.point(p, radius).map(Nm));
            }
        };
        let (inner, outer) = (self.inner, self.outer);
        let wall = |triangle: &mut dyn FnMut([([i64; 2], i64); 3]), p: [i64; 2], q: [i64; 2]| {
            triangle([(p, inner), (q, inner), (q, outer)]);
            triangle([(p, inner), (q, outer), (p, outer)]);
        };
        for (j, row) in rows.iter().enumerate() {
            for [[l0, r0], [l1, r1]] in row {
                let chain = |j: usize, from: i64, to: i64| -> Vec<[i64; 2]> {
                    let inside = on[j].iter().filter(|v| (from..=to).contains(*v));
                    inside.map(|v| [*v, cuts[j]]).collect()
                };
                let (below, above) = (chain(j, *l0, *r0), chain(j + 1, *l1, *r1));
                let (mut a, mut b) = (0, 0);
                while a + 1 < below.len() || b + 1 < above.len() {
                    let go = b + 1 == above.len()
                        || (a + 1 < below.len()
                            && below[a + 1][0].saturating_sub(*l0) <= above[b + 1][0].saturating_sub(*l1));
                    let next = if go { below[a + 1] } else { above[b + 1] };
                    let face = [below[a], next, above[b]];
                    triangle(face.map(|p| (p, outer)));
                    let [x, y, z] = face.map(|p| (p, inner));
                    triangle([z, y, x]);
                    if go { a += 1 } else { b += 1 }
                }
                wall(&mut triangle, [*r0, cuts[j]], [*r1, cuts[j + 1]]);
                wall(&mut triangle, [*l1, cuts[j + 1]], [*l0, cuts[j]]);
            }
        }
        for (j, line) in on.iter().enumerate() {
            for pair in line.windows(2) {
                let covers = |ends: &[i64; 2]| ends[0] <= pair[0] && pair[1] <= ends[1];
                let below = j > 0 && rows[j - 1].iter().any(|t| covers(&t[1]));
                let above = rows.get(j).is_some_and(|row| row.iter().any(|t| covers(&t[0])));
                let (p, q) = ([pair[0], cuts[j]], [pair[1], cuts[j]]);
                match (below, above) {
                    (false, true) => wall(&mut triangle, p, q),
                    (true, false) => wall(&mut triangle, q, p),
                    _ => {}
                }
            }
        }
        (!part.indices.is_empty()).then_some(part)
    }

    /// Cuts so close that the chords between them keep to the arc.
    fn steps(&self) -> Vec<i64> {
        let flat = (1.0 - CHORD / self.outer.max(1) as f64).clamp(0.9, 1.0);
        let step = 2.0 * math::acos(flat);
        let count = round_f64_to_i64((self.angle / step.max(1e-3)).ceil())
            .unwrap_or(1)
            .max(1);
        let at = |i: i64| round_f64_to_i64(self.length * i as f64 / count as f64).unwrap_or(0);
        let ends = self.rings.iter().flatten().map(|p| p[1]);
        let (low, high) = (ends.clone().min().unwrap_or(0), ends.max().unwrap_or(0));
        (1..count).map(at).filter(|v| (low..=high).contains(v)).collect()
    }
}

#[cfg(test)]
mod tests;
