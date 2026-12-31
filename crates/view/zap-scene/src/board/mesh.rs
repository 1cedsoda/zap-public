//! 3D-ready meshes: the board slab (outline extruded by the stackup thickness) and the generated part bodies
//! of the footprints (boxes, prisms and cylinders, `zap_geom::footprint::Solid`). Integer geometry until the last step;
//! positions become `f32` millimeters only when a vertex is written. Every solid is a closed mesh whose
//! faces wind counterclockwise seen from outside.

use std::cmp::Ordering;

use std::collections::BTreeMap;
use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};

use crate::{Mesh, Prism};
use zap_geom::cad::{PlacedModel, Pose};
use zap_geom::footprint::{Axis, Body3d, Material, Solid};
use zap_geom::poly::Shape;
use zap_geom::value::Region;
use zap_model::fast::FastMap;

#[cfg(test)]
mod tests;

fn mm(v: Nm) -> f32 {
    v.to_mm_f64() as f32
}

/// `i` as a mesh index; callers check up front that every index fits (`slab` refuses larger rings).
fn index(i: usize) -> u32 {
    u32::try_from(i).unwrap_or(u32::MAX)
}

/// The outline extruded from `z = 0` to `z = thickness`: top and bottom caps from an ear-clipping
/// triangulation plus side walls, every face wound counterclockwise seen from outside whatever the
/// outline's orientation. `None` if no ear is found (see [`triangulate`]), the outline has no area or
/// its area overflows, or the ring has more points than a `u32` index can address.
pub fn slab(outline: &[Point2], thickness: Nm) -> Option<Mesh> {
    prism(outline, Nm::ZERO, thickness)
}

/// The outline extruded from `z = lo` to `z = hi`, as [`slab`].
pub fn prism(outline: &[Point2], lo: Nm, hi: Nm) -> Option<Mesh> {
    extrude(outline, lo, hi, |u, v, w| [u, v, w], false)
}

/// A polygon-kernel shape (pieces with holes) extruded from `z = lo` to `z = hi`: caps from
/// [`Shape::triangulate`] and a wall along every ring, wound outward (outer rings counter-clockwise and
/// holes clockwise, as a canonical shape has them). It is given as a [`Prism`], with lists as long as they have to be:
/// the meshes of the copper are a large part of what an open board holds in memory. `None` for an
/// empty shape, `lo >= hi`, or more vertices than a `u32` index can address.
pub fn extrude_shape(shape: &zap_geom::poly::Shape, lo: Nm, hi: Nm) -> Option<Mesh> {
    extrude_with(shape, lo, hi, |_, _| None)
}

/// [`extrude_shape`] where an edge that `walls` knows has walls only from and to the points it gives.
pub(crate) fn extrude_with(
    shape: &zap_geom::poly::Shape,
    lo: Nm,
    hi: Nm,
    walls: impl Fn(Point2, Point2) -> Option<Vec<(Point2, Point2)>>,
) -> Option<Mesh> {
    if lo >= hi {
        return None;
    }
    let mut caps = shape.triangulate();
    if caps.triangles.is_empty() {
        return None;
    }
    let mut at: FastMap<Point2, usize> = caps.points.iter().enumerate().map(|(i, p)| (*p, i)).collect();
    let mut edges = Vec::new();
    for ring in shape.rings() {
        let ring = ring.points();
        let mut corner = |p: Point2| {
            index(*at.entry(p).or_insert_with(|| {
                caps.points.push(p);
                caps.points.len() - 1
            }))
        };
        let next = |i: usize| if i + 1 == ring.len() { 0 } else { i + 1 };
        let parts: Vec<Option<Vec<(Point2, Point2)>>> =
            (0..ring.len()).map(|i| walls(ring[i], ring[next(i)])).collect();
        let Some(gap) = parts.iter().position(Option::is_some) else {
            edges.extend(ring.iter().map(|p| corner(*p)));
            edges.push(Prism::END);
            continue;
        };
        // Once around from behind the gap, which is the last edge then.
        let mut is_open = false;
        for i in (gap + 1..ring.len()).chain(0..=gap) {
            let goes_on = parts[i].is_none();
            if goes_on || is_open {
                edges.push(corner(ring[i]));
            }
            if is_open && !goes_on {
                edges.push(Prism::OPEN);
            }
            is_open = goes_on;
        }
        for (a, b) in parts.into_iter().flatten().flatten() {
            edges.extend([corner(a), corner(b), Prism::OPEN]);
        }
    }
    // The upper face has as many corners again.
    u32::try_from(caps.points.len().checked_mul(2)?).ok()?;
    let mut indices = Vec::with_capacity(3 * caps.triangles.len());
    for [a, b, c] in &caps.triangles {
        // Seen from below.
        indices.extend([*a, *c, *b]);
    }
    edges.shrink_to_fit();
    Some(Mesh {
        positions: caps.points.iter().map(|p| [mm(p.x), mm(p.y), mm(lo)]).collect(),
        indices,
        prism: Some(Prism {
            top: mm(hi).to_bits(),
            edges,
        }),
    })
}

/// A mesh id from the mesh's content (64-bit FNV-1a of `tag`, the position bits and the indices): equal
/// meshes get equal ids, a changed mesh a new one, as `crate::MeshId` asks.
pub fn content_id(tag: u8, mesh: &Mesh) -> crate::MeshId {
    let mut h = zap_base::num::hash::Fnv1a64::new();
    h.byte(tag);
    for p in &mesh.positions {
        for v in p {
            h.write(&v.to_bits().to_le_bytes());
        }
    }
    h.byte(0xff);
    for i in &mesh.indices {
        h.write(&i.to_le_bytes());
    }
    if let Some(prism) = &mesh.prism {
        h.byte(0xfe).write(&prism.top.to_le_bytes());
        for i in &prism.edges {
            h.write(&i.to_le_bytes());
        }
    }
    crate::MeshId(h.finish())
}

/// `ring` (in local `u, v`) extruded along local `w` from `from` to `to` (in either order), each local
/// point written through `place`. `mirrored` says that `place` swaps handedness (an odd permutation of
/// the axes), so every triangle is reversed to keep the faces wound outward. `None` as for [`slab`].
fn extrude(
    ring: &[Point2],
    from: Nm,
    to: Nm,
    place: impl Fn(Nm, Nm, Nm) -> [Nm; 3],
    mirrored: bool,
) -> Option<Mesh> {
    let ring = clean_ring(ring);
    let n = ring.len();
    u32::try_from(n.checked_mul(2)?).ok()?;
    let triangles = triangulate(&ring)?;
    let ccw = Point2::ring_area2(&ring)? > 0;
    let (lo, hi) = (from.min(to), from.max(to));
    let mut mesh = Mesh::default();
    for w in [lo, hi] {
        for p in &ring {
            mesh.positions.push(place(p.x, p.y, w).map(mm));
        }
    }
    let mut faces: Vec<[usize; 3]> = Vec::with_capacity(2 * triangles.len() + 2 * n);
    for [a, b, c] in &triangles {
        faces.push([*a, *c, *b]);
        faces.push([a + n, b + n, c + n]);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        // A wall's outward normal is `edge × up` only for a counterclockwise ring; flip the edge otherwise.
        let (a, b) = if ccw { (i, j) } else { (j, i) };
        faces.push([a, b, b + n]);
        faces.push([a, b + n, a + n]);
    }
    for [a, b, c] in faces {
        if mirrored {
            mesh.indices.extend([index(a), index(c), index(b)]);
        } else {
            mesh.indices.extend([index(a), index(b), index(c)]);
        }
    }
    Some(mesh)
}

/// A shape extruded along z, then turned and moved.
fn posed(shape: &Shape, from: Nm, to: Nm, pose: &Pose) -> Option<Mesh> {
    let mut mesh = extrude_shape(shape, from, to)?.whole().into_owned();
    let m = pose.matrix();
    let at = pose.at.map(|v| v.to_mm_f64());
    for p in &mut mesh.positions {
        let v = p.map(f64::from);
        *p = core::array::from_fn(|r| (at[r] + m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2]) as f32);
    }
    Some(mesh)
}

/// The mesh of one solid; `None` for an empty box or a profile [`slab`] would refuse.
pub fn solid(solid: &Solid) -> Option<Mesh> {
    match solid {
        Solid::Box { min, max } => {
            if (0..3).any(|i| max[i] <= min[i]) {
                return None;
            }
            let mut mesh = Mesh::default();
            for z in [min[2], max[2]] {
                for (x, y) in [
                    (min[0], min[1]),
                    (max[0], min[1]),
                    (max[0], max[1]),
                    (min[0], max[1]),
                ] {
                    mesh.positions.push([mm(x), mm(y), mm(z)]);
                }
            }
            mesh.indices.extend(BOX_INDICES);
            Some(mesh)
        }
        Solid::Swept {
            outer,
            holes,
            from,
            to,
            pose,
        } => {
            let rings: Vec<Vec<Point2>> = core::iter::once(outer).chain(holes).cloned().collect();
            posed(&Shape::from_contours(&rings).ok()?, *from, *to, pose)
        }
        Solid::Cylinder {
            center,
            radius,
            from,
            to,
            pose,
        } => {
            let disc = Region::circle(*center, *radius).ok()?;
            posed(&disc.shape().ok()?, *from, *to, pose)
        }
        Solid::Prism {
            axis,
            profile,
            from,
            to,
        } => match axis {
            Axis::Z => extrude(profile, *from, *to, |u, v, w| [u, v, w], false),
            // (u, v, w) -> (u, w, v) swaps two axes: mirrored.
            Axis::Y => extrude(profile, *from, *to, |u, v, w| [u, w, v], true),
            // (u, v, w) -> (w, u, v) is a rotation.
            Axis::X => extrude(profile, *from, *to, |u, v, w| [w, u, v], false),
        },
    }
}

/// The meshes of a body, one per material (its solids side by side in one vertex list), in material
/// order. Solids without a mesh are left out.
pub fn body(body: &Body3d) -> Vec<(Material, Mesh)> {
    let mut by_material: BTreeMap<Material, Mesh> = BTreeMap::new();
    for part in &body.parts {
        let Some(m) = solid(&part.solid) else { continue };
        let target = by_material.entry(part.material).or_default();
        let base = index(target.positions.len());
        target.positions.extend(m.positions);
        target
            .indices
            .extend(m.indices.into_iter().map(|i| i.saturating_add(base)));
    }
    by_material.into_iter().collect()
}

/// The meshes of an imported model, one per part with its color, in the footprint frame.
pub fn model(placed: &PlacedModel) -> impl Iterator<Item = (Option<Rgba>, Mesh)> + '_ {
    placed.model.parts.iter().map(|part| {
        let mesh = Mesh {
            positions: part
                .positions
                .iter()
                .map(|p| placed.pose.apply(*p).map(mm))
                .collect(),
            indices: part.indices.clone(),
            prism: None,
        };
        (part.color.map(|[r, g, b, a]| Rgba::new(r, g, b, a)), mesh)
    })
}

/// Bottom, top, then the four sides of a box whose eight corners are the bottom ring then the top ring,
/// each counterclockwise from the lower left.
const BOX_INDICES: [u32; 36] = [
    0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6, 3, 0, 4, 3, 4,
    7,
];

/// Drops repeated consecutive points and a closing point equal to the first.
fn clean_ring(points: &[Point2]) -> Vec<Point2> {
    let mut ring: Vec<Point2> = Vec::with_capacity(points.len());
    for p in points {
        if ring.last() != Some(p) {
            ring.push(*p);
        }
    }
    while ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    ring
}

/// Ear clipping with exact integer orientation tests, deterministic (always the first ear in ring order).
/// Triangles index into `ring` and are counterclockwise. `None` for fewer than three points, no area (or
/// an area outside `i128`), or when no ear is left. Self-intersecting rings are not detected: many still
/// triangulate (into overlapping triangles); validate simplicity before if it matters.
pub fn triangulate(ring: &[Point2]) -> Option<Vec<[usize; 3]>> {
    if ring.len() < 3 {
        return None;
    }
    let area = Point2::ring_area2(ring)?;
    if area == 0 {
        return None;
    }
    let mut remaining: Vec<usize> = (0..ring.len()).collect();
    if area < 0 {
        remaining.reverse();
    }
    let mut triangles = Vec::with_capacity(ring.len() - 2);
    while remaining.len() > 3 {
        let m = remaining.len();
        let mut clipped = false;
        for k in 0..m {
            let (ia, ib, ic) = (remaining[(k + m - 1) % m], remaining[k], remaining[(k + 1) % m]);
            let (a, b, c) = (ring[ia], ring[ib], ring[ic]);
            let turn = Point2::orientation(a, b, c);
            if turn == Ordering::Equal {
                // A collinear (or spike) vertex adds no area: drop it without a triangle.
                remaining.remove(k);
                clipped = true;
                break;
            }
            if turn == Ordering::Less {
                continue;
            }
            let blocked = remaining.iter().any(|&j| {
                if j == ia || j == ib || j == ic {
                    return false;
                }
                let p = ring[j];
                if p == a || p == b || p == c {
                    return false;
                }
                [(a, b), (b, c), (c, a)]
                    .iter()
                    .all(|(u, v)| Point2::orientation(*u, *v, p) != Ordering::Less)
            });
            if !blocked {
                triangles.push([ia, ib, ic]);
                remaining.remove(k);
                clipped = true;
                break;
            }
        }
        if !clipped {
            return None;
        }
    }
    if let [a, b, c] = remaining[..]
        && Point2::orientation(ring[a], ring[b], ring[c]) == Ordering::Greater
    {
        triangles.push([a, b, c]);
    }
    if triangles.is_empty() {
        None
    } else {
        Some(triangles)
    }
}
