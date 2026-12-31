//! An imported model as shells of planar faces. The exact surfaces stay in the file the model came from: a curved
//! face is written as the triangles of its tessellation. Neighbouring triangles in one plane and of one color become
//! one face, so a housing made of planes is as small as it was.

use std::collections::BTreeMap;

use zap_geom::cad::{Model, ModelPart};

use crate::step::brep::{Bound, Brep, Builder, Face, P3, Surface, cross, dot, newell, reduce, sub};

#[cfg(test)]
mod tests;

/// The faces of a solid that hang together.
pub struct Shell {
    pub name: String,
    pub brep: Brep,
    /// It bounds a volume from outside; else it is written as a surface.
    pub closed: bool,
    /// The color of each face.
    pub colors: Vec<Option<[u8; 4]>>,
}

struct Triangle {
    corners: [usize; 3],
    normal: P3,
    color: Option<[u8; 4]>,
}

impl Triangle {
    fn edges(&self) -> [(usize, usize); 3] {
        let [a, b, c] = self.corners;
        [(a, b), (b, c), (c, a)]
    }
}

/// The shells of a model, in the order of its parts. A triangle without an area is left out.
pub fn shells(model: &Model) -> Vec<Shell> {
    let mut out = Vec::new();
    // The kernel splits a solid by color; the pieces follow each other under its name.
    for solid in model
        .parts
        .chunk_by(|a, b| !a.name.is_empty() && a.name == b.name)
    {
        out.extend(of_solid(solid));
    }
    out
}

/// Sets that grow together.
struct Groups(Vec<usize>);

impl Groups {
    fn new(n: usize) -> Groups {
        Groups((0..n).collect())
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }

    /// The members of each group, in the order of their first ones.
    fn split(mut self) -> Vec<Vec<usize>> {
        let mut by_root: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..self.0.len() {
            let root = self.root(i);
            by_root.entry(root).or_default().push(i);
        }
        by_root.into_values().collect()
    }
}

/// The two triangles at an edge, by its ends; `None` where it has not exactly one in each direction.
fn neighbours(triangles: &[Triangle], among: &[usize]) -> BTreeMap<(usize, usize), Option<(usize, usize)>> {
    let mut uses: BTreeMap<(usize, usize), (Vec<usize>, Vec<usize>)> = BTreeMap::new();
    for t in among {
        for (a, b) in triangles[*t].edges() {
            let uses = uses.entry((a.min(b), a.max(b))).or_default();
            if a < b { &mut uses.0 } else { &mut uses.1 }.push(*t);
        }
    }
    let pair = |(there, back): (Vec<usize>, Vec<usize>)| match (&there[..], &back[..]) {
        ([a], [b]) => Some((*a, *b)),
        _ => None,
    };
    uses.into_iter().map(|(edge, uses)| (edge, pair(uses))).collect()
}

pub(super) fn of_solid(parts: &[ModelPart]) -> Vec<Shell> {
    let mut points: Vec<P3> = Vec::new();
    let mut known: BTreeMap<P3, usize> = BTreeMap::new();
    let mut triangles = Vec::new();
    for part in parts {
        let welded: Vec<usize> = part
            .positions
            .iter()
            .map(|p| {
                let p = p.map(|v| v.0);
                *known.entry(p).or_insert_with(|| {
                    points.push(p);
                    points.len() - 1
                })
            })
            .collect();
        for t in part.indices.as_chunks::<3>().0 {
            let corners = t.map(|i| welded[i as usize]);
            let [a, b, c] = corners.map(|i| points[i]);
            if let Some(normal) = direction(cross(sub(b, a), sub(c, a))) {
                triangles.push(Triangle {
                    corners,
                    normal,
                    color: part.color,
                });
            }
        }
    }
    let all: Vec<usize> = (0..triangles.len()).collect();
    let edges = neighbours(&triangles, &all);
    let mut groups = Groups::new(triangles.len());
    for (a, b) in edges.values().flatten() {
        groups.join(*a, *b);
    }
    let name = parts.first().map_or("", |p| p.name.as_str());
    let pieces = groups.split();
    pieces
        .iter()
        .map(|piece| shell(name, &points, &triangles, piece))
        .collect()
}

/// A normal with components that fit; the plane of a triangle several metres wide loses its last digits.
fn direction(mut v: [i128; 3]) -> Option<P3> {
    loop {
        if v == [0; 3] {
            return None;
        }
        if let Some(d) = reduce(v) {
            return Some(d);
        }
        v = v.map(|c| c / 2);
    }
}

fn shell(name: &str, points: &[P3], triangles: &[Triangle], piece: &[usize]) -> Shell {
    let edges = neighbours(triangles, piece);
    let closed = edges.values().all(Option::is_some) && volume(points, triangles, piece) > 0.0;

    let place: BTreeMap<usize, usize> = piece.iter().enumerate().map(|(i, t)| (*t, i)).collect();
    let mut flat = Groups::new(piece.len());
    for (a, b) in edges.values().flatten() {
        let (x, y) = (&triangles[*a], &triangles[*b]);
        if x.normal == y.normal && x.color == y.color {
            flat.join(place[a], place[b]);
        }
    }
    let mut builder = Builder::default();
    let mut colors = Vec::new();
    for group in flat.split() {
        let group: Vec<&Triangle> = group.into_iter().map(|i| &triangles[piece[i]]).collect();
        let faces = match outline(points, &group) {
            Some(loops) => vec![loops],
            None => group.iter().map(|t| vec![t.corners.to_vec()]).collect(),
        };
        for loops in faces {
            face(&mut builder, points, group[0].normal, &loops);
            colors.push(group[0].color);
        }
    }
    Shell {
        name: name.to_owned(),
        brep: builder.brep,
        closed,
        colors,
    }
}

/// Six times the enclosed volume; negative for the wall of a cavity. Only its sign counts.
fn volume(points: &[P3], triangles: &[Triangle], piece: &[usize]) -> f64 {
    let Some(first) = piece.first() else { return 0.0 };
    let origin = points[triangles[*first].corners[0]];
    let of = |t: &usize| {
        let [a, b, c] = triangles[*t]
            .corners
            .map(|i| sub(points[i], origin).map(|v| v as f64));
        a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0])
    };
    piece.iter().map(of).sum()
}

/// The loops around triangles in one plane, the outer one first; `None` where the outline touches itself.
fn outline(points: &[P3], group: &[&Triangle]) -> Option<Vec<Vec<usize>>> {
    let mut next: BTreeMap<usize, usize> = BTreeMap::new();
    let mut inside: BTreeMap<(usize, usize), ()> = BTreeMap::new();
    for t in group {
        inside.extend(t.edges().map(|e| (e, ())));
    }
    for (a, b) in inside.keys().filter(|(a, b)| !inside.contains_key(&(*b, *a))) {
        if next.insert(*a, *b).is_some() {
            return None;
        }
    }
    let normal = group.first()?.normal;
    let (mut outer, mut holes) = (Vec::new(), Vec::new());
    while let Some((start, mut at)) = next.pop_first() {
        let mut ring = vec![start];
        while at != start {
            ring.push(at);
            at = next.remove(&at)?;
        }
        let corners: Vec<P3> = ring.iter().map(|i| points[*i]).collect();
        let sides = if dot(newell(&corners), normal) > 0 {
            &mut outer
        } else {
            &mut holes
        };
        sides.push(ring);
    }
    if outer.len() != 1 {
        return None;
    }
    outer.append(&mut holes);
    Some(outer)
}

fn face(builder: &mut Builder, points: &[P3], normal: P3, loops: &[Vec<usize>]) {
    let bounds = loops.iter().enumerate().map(|(i, ring)| {
        let corners: Vec<P3> = ring.iter().map(|i| points[*i]).collect();
        Bound {
            outer: i == 0,
            edges: builder.ring(&corners),
        }
    });
    let bounds = bounds.collect();
    let (origin, second) = (points[loops[0][0]], points[loops[0][1]]);
    builder.brep.faces.push(Face {
        surface: Surface::Plane {
            origin,
            normal,
            x: sub(second, origin),
        },
        same_sense: true,
        bounds,
    });
}
