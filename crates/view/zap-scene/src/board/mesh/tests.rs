use zap_base::num::{Nm, Point2};

use std::collections::BTreeMap;

use zap_geom::footprint::{Axis, Body3d, Footprint, Material, placeholder, um};

use zap_geom::footprint::Solid;
use zap_geom::poly::Shape;

use crate::Mesh;
use crate::board::mesh::{body, index, mm, slab, solid, triangulate};

/// With both faces and the walls.
fn extrude_shape(shape: &Shape, lo: Nm, hi: Nm) -> Option<Mesh> {
    let mesh = crate::board::mesh::extrude_shape(shape, lo, hi)?;
    Some(mesh.whole().into_owned())
}
/// A box `x` by `y` centered on the origin, from `z = 0` up to `height`.
fn part_box(x: Nm, y: Nm, height: Nm) -> Mesh {
    let (hx, hy) = (x.0 / 2, y.0 / 2);
    solid(&Solid::Box {
        min: [Nm(-hx), Nm(-hy), Nm::ZERO],
        max: [Nm(hx), Nm(hy), height],
    })
    .unwrap_or_default()
}

fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

fn cross(a: Point2, b: Point2, c: Point2) -> i128 {
    let (ax, ay) = (i128::from(b.x.0 - a.x.0), i128::from(b.y.0 - a.y.0));
    let (bx, by) = (i128::from(c.x.0 - a.x.0), i128::from(c.y.0 - a.y.0));
    ax * by - ay * bx
}

fn covered(ring: &[Point2], triangles: &[[usize; 3]]) -> i128 {
    triangles
        .iter()
        .map(|[a, b, c]| {
            let area = cross(ring[*a], ring[*b], ring[*c]);
            assert!(area > 0, "counterclockwise, non-degenerate");
            area
        })
        .sum()
}

#[test]
fn square_and_l_shape() {
    let square = [pt(0, 0), pt(10, 0), pt(10, 10), pt(0, 10)];
    let t = triangulate(&square).expect("square");
    assert_eq!(t.len(), 2);
    assert_eq!(covered(&square, &t), 200);

    // Clockwise L with a collinear point on the bottom edge.
    let l = [
        pt(0, 0),
        pt(0, 20),
        pt(10, 20),
        pt(10, 10),
        pt(20, 10),
        pt(20, 0),
        pt(10, 0),
    ];
    let t = triangulate(&l).expect("L");
    assert_eq!(covered(&l, &t), 2 * 300);
}

#[test]
fn degenerate_rings() {
    assert_eq!(triangulate(&[pt(0, 0), pt(1, 1)]), None);
    assert_eq!(triangulate(&[pt(0, 0), pt(1, 1), pt(2, 2)]), None);
    // A bow tie has zero signed area.
    assert_eq!(triangulate(&[pt(0, 0), pt(2, 2), pt(2, 0), pt(0, 2)]), None);
}

#[test]
fn slab_and_box_counts() {
    let square = [pt(0, 0), pt(10, 0), pt(10, 10), pt(0, 10), pt(0, 0)];
    let mesh = slab(&square, Nm(1_600_000)).expect("slab");
    assert_eq!(mesh.positions.len(), 8);
    assert_eq!(mesh.indices.len(), 3 * (2 * 2 + 2 * 4));
    assert!(mesh.indices.iter().all(|i| (*i as usize) < mesh.positions.len()));
    let top_z = mesh.positions[4][2];
    assert!((top_z - 1.6).abs() < 1e-6);

    let b = part_box(Nm(2_000_000), Nm(1_000_000), Nm(500_000));
    assert_eq!(b.positions.len(), 8);
    assert_eq!(b.indices.len(), 36);
}

/// Every face of the slab points away from its center, for both orientations of the outline.
#[test]
fn slab_faces_point_outward_for_cw_and_ccw_outlines() {
    let mm = 1_000_000;
    let ccw = [pt(0, 0), pt(10 * mm, 0), pt(10 * mm, 10 * mm), pt(0, 10 * mm)];
    let mut cw = ccw;
    cw.reverse();
    for outline in [ccw, cw] {
        let mesh = slab(&outline, Nm(2 * mm)).expect("slab");
        let center = [5.0f64, 5.0, 1.0];
        for t in mesh.indices.chunks(3) {
            let p: Vec<[f64; 3]> = t
                .iter()
                .map(|i| mesh.positions[*i as usize].map(f64::from))
                .collect();
            let u = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
            let v = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let c = [
                (p[0][0] + p[1][0] + p[2][0]) / 3.0 - center[0],
                (p[0][1] + p[1][1] + p[2][1]) / 3.0 - center[1],
                (p[0][2] + p[1][2] + p[2][2]) / 3.0 - center[2],
            ];
            let dot = n[0] * c[0] + n[1] * c[1] + n[2] * c[2];
            assert!(dot > 0.0, "face {t:?} points inward for {outline:?}");
        }
    }
}

#[test]
fn extreme_coordinates_do_not_overflow() {
    let big = i64::MAX / 2;
    let ring = [pt(-big, -big), pt(big, -big), pt(big, big), pt(-big, big)];
    // The area leaves i128: refused instead of a wrong or panicking result.
    assert!(triangulate(&ring).is_none() || triangulate(&ring).is_some_and(|t| t.len() == 2));
}

/// Every directed edge once and its reverse once: closed, consistently wound. The signed volume is
/// positive: the faces point outward.
fn assert_closed_outward(mesh: &crate::Mesh, what: &str) {
    let mut edges: BTreeMap<(u32, u32), i32> = BTreeMap::new();
    for t in mesh.indices.chunks(3) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *edges.entry((a, b)).or_default() += 1;
        }
    }
    for ((a, b), n) in &edges {
        assert_eq!(*n, 1, "{what}: edge {a}-{b} used {n} times");
        assert_eq!(edges.get(&(*b, *a)), Some(&1), "{what}: edge {a}-{b} has no twin");
    }
    let volume: f64 = mesh
        .indices
        .chunks(3)
        .map(|t| {
            let [a, b, c] = [0, 1, 2].map(|k| mesh.positions[t[k] as usize].map(f64::from));
            a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0])
        })
        .sum();
    assert!(volume > 0.0, "{what}: signed volume {volume}");
}

fn mesh_bounds(mesh: &crate::Mesh) -> ([f32; 3], [f32; 3]) {
    mesh.positions
        .iter()
        .fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), p| {
            (
                [0, 1, 2].map(|i| lo[i].min(p[i])),
                [0, 1, 2].map(|i| hi[i].max(p[i])),
            )
        })
}

#[test]
fn copper_with_a_hole_has_every_corner_once_a_face_and_no_spare_room() {
    let square = |half: i64| {
        Shape::polygon(&[pt(-half, -half), pt(half, -half), pt(half, half), pt(-half, half)]).unwrap()
    };
    let ring = square(3_000_000).difference(&square(1_000_000));
    let mesh = extrude_shape(&ring, Nm(0), Nm(35_000)).unwrap();
    assert_closed_outward(&mesh, "a square with a hole");
    // 8 corners below and above; 8 triangles in each cap and 2 in each of 8 walls.
    assert_eq!((mesh.positions.len(), mesh.indices.len()), (16, 3 * 32));
    assert_eq!(mesh.positions.capacity(), mesh.positions.len());
    assert_eq!(mesh.indices.capacity(), mesh.indices.len());
    // Kept is only the lower face: a third of that.
    let kept = crate::board::mesh::extrude_shape(&ring, Nm(0), Nm(35_000)).unwrap();
    let edges = &kept.prism.as_ref().unwrap().edges;
    assert_eq!(
        (kept.positions.len(), kept.indices.len(), edges.len()),
        (8, 24, 10)
    );
    assert_eq!(kept.positions.capacity(), 8);
    assert_eq!((kept.indices.capacity(), edges.capacity()), (24, 10));
}

#[test]
fn every_body_is_closed_and_in_bounds() {
    let at = |x: i64, y: i64| Point2::new(um(x), um(y));
    // The bent lead of a gull wing, seen from the side.
    let lead = [
        (0, 0),
        (600, 0),
        (600, 700),
        (1000, 700),
        (1000, 900),
        (400, 900),
        (400, 200),
        (0, 200),
    ];
    let mut chip = Body3d::default();
    for (from, to) in [(-800, -400), (400, 800)] {
        chip.push(
            Material::Metal,
            Solid::Prism {
                axis: Axis::Y,
                profile: lead.map(|(x, y)| at(x, y)).to_vec(),
                from: um(from),
                to: um(to),
            },
        );
    }
    let mut housing = Body3d::default();
    housing.push(
        Material::Plastic,
        Solid::Prism {
            axis: Axis::Z,
            profile: vec![
                at(-900, -1200),
                at(900, -1200),
                at(900, 1200),
                at(-400, 1200),
                at(-900, 700),
            ],
            from: um(0),
            to: um(2540),
        },
    );
    housing.push(
        Material::Metal,
        Solid::cuboid([um(-320), um(-320), um(-3000)], [um(320), um(320), um(8500)]),
    );
    let mut footprints = vec![placeholder(6)];
    for (name, body) in [("Chip", chip), ("Housing", housing)] {
        footprints.push(Footprint {
            name: name.to_owned(),
            body,
            ..placeholder(0)
        });
    }
    for fp in &footprints {
        for part in &fp.body.parts {
            let m = solid(&part.solid).unwrap_or_else(|| panic!("{}: {:?} has no mesh", fp.name, part.solid));
            assert_closed_outward(&m, &fp.name);
            let (lo, hi) = part.solid.bounds();
            let (mlo, mhi) = mesh_bounds(&m);
            for i in 0..3 {
                assert!(
                    (f64::from(mlo[i]) - lo[i].to_mm_f64()).abs() < 1e-4,
                    "{}: {i} {mlo:?} {lo:?}",
                    fp.name
                );
                assert!(
                    (f64::from(mhi[i]) - hi[i].to_mm_f64()).abs() < 1e-4,
                    "{}: {i} {mhi:?} {hi:?}",
                    fp.name
                );
            }
        }
        // Grouped by material, the solids stay closed and keep their total size.
        let grouped = body(&fp.body);
        assert!(!grouped.is_empty());
        let total: usize = grouped.iter().map(|(_, m)| m.indices.len()).sum();
        let separate: usize = fp
            .body
            .parts
            .iter()
            .filter_map(|p| solid(&p.solid))
            .map(|m| m.indices.len())
            .sum();
        assert_eq!(total, separate, "{}", fp.name);
        for (material, m) in &grouped {
            assert_closed_outward(m, &format!("{} {material:?}", fp.name));
        }
        // Deterministic.
        assert_eq!(body(&fp.body), grouped, "{}", fp.name);
    }
}

#[test]
fn prisms_along_each_axis_point_outward() {
    let profile = vec![
        pt(0, 0),
        pt(2_000_000, 0),
        pt(2_000_000, 1_000_000),
        pt(1_000_000, 2_000_000),
        pt(0, 1_000_000),
    ];
    for axis in [
        zap_geom::footprint::Axis::X,
        zap_geom::footprint::Axis::Y,
        zap_geom::footprint::Axis::Z,
    ] {
        for (from, to) in [(Nm(-500_000), Nm(500_000)), (Nm(500_000), Nm(-500_000))] {
            let s = zap_geom::footprint::Solid::Prism {
                axis,
                profile: profile.clone(),
                from,
                to,
            };
            assert_closed_outward(&solid(&s).expect("prism"), &format!("{axis:?}"));
            let mut reversed = profile.clone();
            reversed.reverse();
            let s = zap_geom::footprint::Solid::Prism {
                axis,
                profile: reversed,
                from,
                to,
            };
            assert_closed_outward(&solid(&s).expect("prism"), &format!("{axis:?} cw"));
        }
    }
    assert!(
        solid(&zap_geom::footprint::Solid::cuboid(
            [Nm(0); 3],
            [Nm(1), Nm(0), Nm(1)]
        ))
        .is_none()
    );
}

#[test]
fn a_cylinder_is_a_closed_mesh_of_its_volume() {
    let quarter = zap_base::num::Angle::RIGHT;
    let zero = zap_base::num::Angle::ZERO;
    for rot in [
        [zero; 3],
        [quarter, zero, zero],
        [zap_base::num::Angle(30_000_000), zero, quarter],
    ] {
        let can = zap_geom::footprint::Solid::Cylinder {
            center: pt(1_000_000, 0),
            radius: Nm(2_000_000),
            from: Nm(500_000),
            to: Nm(5_500_000),
            pose: zap_geom::cad::Pose { at: [Nm(0); 3], rot },
        };
        let mesh = solid(&can).expect("a mesh");
        assert_closed_outward(&mesh, "cylinder");
        let (low, high) = can.bounds();
        for p in &mesh.positions {
            for k in 0..3 {
                assert!(
                    p[k] >= crate::board::mesh::mm(low[k]) - 1e-3
                        && p[k] <= crate::board::mesh::mm(high[k]) + 1e-3,
                    "{p:?}"
                );
            }
        }
        // Chords stay within a micrometer of the circle.
        assert!(mesh.positions.len() > 2 * 64, "{}", mesh.positions.len());
    }
}

/// The mesh with both faces and the walls, made in one go.
fn extruded(shape: &Shape, lo: Nm, hi: Nm) -> Mesh {
    let mut caps = shape.triangulate();
    let mut walls = Vec::new();
    for ring in shape.rings() {
        let ring: Vec<u32> = ring
            .points()
            .iter()
            .map(|p| {
                let at = caps.points.iter().position(|q| q == p).unwrap_or_else(|| {
                    caps.points.push(*p);
                    caps.points.len() - 1
                });
                index(at)
            })
            .collect();
        walls.extend((0..ring.len()).map(|k| (ring[k], ring[(k + 1) % ring.len()])));
    }
    let n = index(caps.points.len());
    let mut out = Mesh::default();
    for z in [lo, hi] {
        out.positions
            .extend(caps.points.iter().map(|p| [mm(p.x), mm(p.y), mm(z)]));
    }
    for [a, b, c] in caps.triangles {
        out.indices.extend([a, c, b, a + n, b + n, c + n]);
    }
    for (a, b) in walls {
        out.indices.extend([a, b, b + n, a, b + n, a + n]);
    }
    out
}

#[test]
fn a_prism_is_the_whole_mesh_when_it_is_drawn() {
    let square = |x: i64, y: i64, half: i64| {
        let at = |dx: i64, dy: i64| Point2::new(Nm(x + dx * half), Nm(y + dy * half));
        Shape::polygon(&[at(-1, -1), at(1, -1), at(1, 1), at(-1, 1)]).unwrap()
    };
    let round = Shape::circle(Point2::new(Nm(3_000), Nm(2_000)), Nm(1_500), Nm(50)).unwrap();
    let plate = square(0, 0, 10_000);
    let holed = plate
        .difference(&round)
        .difference(&square(-5_000, -5_000, 700))
        .difference(&square(-5_000, 4_000, 900));
    let apart = Shape::union_all([&holed, &square(40_000, 0, 3_000), &round]);
    for shape in [&plate, &round, &holed, &apart] {
        let mesh = crate::board::mesh::extrude_shape(shape, Nm(100), Nm(35_100)).unwrap();
        assert!(mesh.prism.is_some());
        assert_eq!(*mesh.whole(), extruded(shape, Nm(100), Nm(35_100)));
    }
}
