use std::collections::BTreeMap;

use super::*;

const MM: i64 = 1_000_000;

fn at(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

/// A sequence of numbers that looks random and is the same in every run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, n: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        i64::try_from(self.0 % u64::try_from(n).unwrap()).unwrap()
    }

    fn near(&mut self, size: i64) -> Point2 {
        at(self.below(size), self.below(size))
    }
}

const SIZE: i64 = 110 * MM;

/// A slanted plane around tracks in any direction.
fn plane(holes: usize, seed: u64) -> Shape {
    let mut n = Numbers(seed);
    let outline = Shape::polygon(&[
        at(-3 * MM, 2 * MM),
        at(SIZE, 5 * MM),
        at(SIZE - 7 * MM, 90 * MM),
        at(MM, SIZE),
    ])
    .unwrap();
    let tracks: Vec<Shape> = (0..holes)
        .map(|_| {
            let from = n.near(SIZE);
            let to = at(
                from.x.0 + n.below(9 * MM) - 4 * MM,
                from.y.0 + n.below(9 * MM) - 4 * MM,
            );
            zap_geom::poly::stroke_track(&[from, to], Nm(300_000), Nm(5_000)).unwrap()
        })
        .collect();
    outline.difference(&Shape::union_all(&tracks))
}

fn drills(seed: u64) -> Vec<Shape> {
    let mut n = Numbers(seed);
    let mut out: Vec<Shape> = (0..300)
        .map(|_| Shape::circle(n.near(SIZE), Nm(200_000), Nm(5_000)).unwrap())
        .collect();
    // On a line and on a corner of the grid.
    let on = area((2, 2));
    out.push(Shape::circle(at(on.0, on.1 + 7 * MM), Nm(400_000), Nm(5_000)).unwrap());
    out.push(Shape::circle(at(on.0, on.1), Nm(400_000), Nm(5_000)).unwrap());
    out
}

fn meshes(cut: &Cut<'_>, drills: &[Shape]) -> Vec<Mesh> {
    let near = Near::of(drills.iter().map(|d| area_of(d.rings().flat_map(|r| r.points()))));
    let tiles = cut.keys().into_iter().filter_map(|(tile, around, _)| {
        let drills: Vec<&Shape> = near.all(around).into_iter().map(|i| &drills[i]).collect();
        cut.mesh(tile, &drills, Nm(0), Nm(MM))
    });
    tiles.collect()
}

/// The area of the lower faces and of the walls, in mm².
fn areas(meshes: &[Mesh]) -> (f64, f64) {
    let (mut caps, mut walls) = (0.0, 0.0);
    for mesh in meshes {
        let whole = mesh.whole();
        for t in whole.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| whole.positions[i as usize].map(f64::from));
            let (u, v) = (
                [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
            );
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let size = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() / 2.0;
            if n[2].abs() > size / 100.0 {
                caps += size / 2.0;
            } else {
                walls += size;
            }
        }
    }
    (caps, walls)
}

/// Each edge of the triangles by the bits of its ends, with how many triangles have it.
fn edges(meshes: &[Mesh]) -> BTreeMap<[[u32; 3]; 2], usize> {
    let mut out = BTreeMap::new();
    for mesh in meshes {
        let whole = mesh.whole();
        for [a, b, c] in whole.indices.as_chunks::<3>().0 {
            for (p, q) in [(a, b), (b, c), (c, a)] {
                let [p, q] = [p, q].map(|i| whole.positions[*i as usize].map(f32::to_bits));
                *out.entry([p.min(q), p.max(q)]).or_default() += 1;
            }
        }
    }
    out
}

#[test]
fn tiles_are_the_whole_solid_without_seams() {
    for seed in [3, 17, 99] {
        let (plane, drills) = (plane(1_500, seed), drills(seed));
        let cut = Cut::of(vec![&plane], 0).expect("large");
        let tiles = meshes(&cut, &drills);
        assert!(tiles.len() > 15, "{}", tiles.len());
        let whole = plane.difference(&Shape::union_all(&drills));
        let whole = [mesh::extrude_shape(&whole, Nm(0), Nm(MM)).unwrap()];
        let ((caps, walls), (of_caps, of_walls)) = (areas(&tiles), areas(&whole));
        assert!((caps - of_caps).abs() < 1e-2, "{caps} {of_caps}");
        assert!((walls - of_walls).abs() < 1e-1, "{walls} {of_walls}");
        // Together they are closed to the bit: at a cut the corners of one side are those of the other.
        let open = edges(&tiles).into_iter().filter(|(_, n)| n % 2 == 1);
        assert_eq!(open.count(), 0);
    }
}

#[test]
fn shapes_that_overlap_are_one_in_a_tile() {
    let (a, b) = (plane(1_500, 5), plane(1_500, 6));
    let cut = Cut::of(vec![&a, &b], 0).expect("large");
    let whole = [mesh::extrude_shape(&a.union(&b), Nm(0), Nm(MM)).unwrap()];
    let (caps, of_caps) = (areas(&meshes(&cut, &[])).0, areas(&whole).0);
    assert!((caps - of_caps).abs() < 1e-2, "{caps} {of_caps}");
}

#[test]
fn a_change_changes_the_keys_of_its_tiles_alone() {
    let before = plane(1_500, 3);
    let middle = area((2, 1));
    let hole = at(middle.0 + 9 * MM, middle.1 + 9 * MM);
    let after = before.difference(&Shape::circle(hole, Nm(2 * MM), Nm(5_000)).unwrap());
    let keys = |shape: &Shape| Cut::of(vec![shape], 0).expect("large").keys();
    let (before, after) = (keys(&before), keys(&after));
    assert_eq!(before.len(), after.len());
    let changed: Vec<Tile> = before
        .iter()
        .zip(&after)
        .filter(|(a, b)| a != b)
        .map(|(a, _)| a.0)
        .collect();
    assert_eq!(changed, [(2, 1)]);
}

#[test]
fn a_tile_that_is_covered_differs_from_one_that_is_not() {
    let ring = |size: i64| {
        let mut points: Vec<Point2> = (0..1_100).map(|i| at(i * 90_000, i % 2)).collect();
        points.extend((0..1_100).rev().map(|i| at(i * 90_000, size - i % 2)));
        points
    };
    let (full, hole) = (Shape::polygon(&ring(99 * MM)).unwrap(), area((1, 1)));
    let hole = (hole.0 - MM, hole.1 - MM, hole.2 + MM, hole.3 + MM);
    let hole = Shape::rect(at(hole.0, hole.1), at(hole.2, hole.3)).unwrap();
    let open = full.difference(&hole);
    let more = FEW;
    let tiles = |shape: &Shape| Cut::of(vec![shape], more).expect("large").keys().len();
    assert_eq!(tiles(&full), tiles(&open) + 1);
    let cut = Cut::of(vec![&open], more).expect("large");
    let caps = areas(&meshes(&cut, &[])).0;
    let all = open.area() as f64 / 1e12;
    assert!((caps - all).abs() < 1e-2, "{caps} {all}");
}

#[test]
fn a_small_shape_stays_whole() {
    let many = plane(1_500, 3);
    assert!(Cut::of(vec![&many], 0).is_some());
    let small = Shape::rect(at(0, 0), at(2 * TILE, 2 * TILE)).unwrap();
    assert!(Cut::of(vec![&small], FEW).is_none());
    let plain = Shape::rect(at(0, 0), at(9 * TILE, 9 * TILE)).unwrap();
    assert!(Cut::of(vec![&plain], 0).is_none());
}

#[test]
fn an_outline_on_a_line_of_the_grid_has_its_wall() {
    let around = area((1, 1));
    let outline = Shape::polygon(&[
        at(-3 * MM, 2 * MM),
        at(around.0, -MM),
        at(around.0, 4 * MM),
        at(SIZE, 5 * MM),
        at(SIZE - 7 * MM, around.3),
        at(40 * MM, around.3),
        at(MM, SIZE),
    ])
    .unwrap();
    let shape = outline.intersection(&plane(1_500, 3));
    let tiles = meshes(&Cut::of(vec![&shape], 0).expect("large"), &[]);
    let whole = [mesh::extrude_shape(&shape, Nm(0), Nm(MM)).unwrap()];
    let ((caps, walls), (of_caps, of_walls)) = (areas(&tiles), areas(&whole));
    assert!((caps - of_caps).abs() < 1e-2, "{caps} {of_caps}");
    assert!((walls - of_walls).abs() < 1e-1, "{walls} {of_walls}");
}

/// Pictures of a plane in tiles and as a whole, from above, along the board and close to a corner of the grid.
#[cfg(feature = "render")]
#[test]
#[ignore = "needs a GPU adapter"]
fn no_seam_is_seen_between_tiles() {
    use zap_base::color::Rgba;
    use zap_base::num::Angle;

    use crate::render::{Image, Renderer, Viewport};
    use crate::{Body, Camera, MeshId, OrbitCamera, Projection, Scene, Transform3};

    let (plane, drills) = (plane(1_500, 3), drills(3));
    let height = Nm(35_000);
    let cut = Cut::of(vec![&plane], 0).expect("large");
    let near = Near::of(drills.iter().map(|d| area_of(d.rings().flat_map(|r| r.points()))));
    let tiles = cut.keys().into_iter().filter_map(|(tile, around, _)| {
        let drills: Vec<&Shape> = near.all(around).into_iter().map(|i| &drills[i]).collect();
        cut.mesh(tile, &drills, Nm(0), height)
    });
    let tiles: Vec<Mesh> = tiles.collect();
    let whole = plane.difference(&Shape::union_all(&drills));
    let whole = vec![mesh::extrude_shape(&whole, Nm(0), height).unwrap()];

    // A mesh is known by its id: other meshes have other ids.
    let scene = |first: u64, meshes: Vec<Mesh>, apart: Nm| {
        let mut scene = Scene::new(Rgba::BLACK);
        for (id, mesh) in (first..).map(MeshId).zip(meshes) {
            scene.meshes.insert(id, mesh.into());
            scene.bodies.push(Body {
                mesh: id,
                transform: Transform3::translation(
                    Nm(apart.0 * i64::try_from(id.0 % 2).unwrap()),
                    Nm(0),
                    Nm(0),
                ),
                color: Rgba::opaque(200, 120, 50),
                visible: true,
                pick: None,
                source: None,
            });
        }
        scene
    };
    let corner = area((2, 2));
    let camera = |at: (i64, i64), distance: i64, azimuth: i64, elevation: i64| {
        Camera::Orbit(OrbitCamera {
            target: [Nm(at.0), Nm(at.1), height],
            distance: Nm(distance),
            azimuth: Angle(azimuth * 1_000_000),
            elevation: Angle(elevation * 1_000_000),
            projection: Projection::Perspective {
                fov_y: Angle(45_000_000),
            },
        })
    };
    let middle = (SIZE / 2, SIZE / 2);
    let on_a_cut = (corner.0, corner.1 + 11 * MM);
    let cameras = [
        ("above", camera(middle, 150 * MM, -90, 90)),
        ("slanted", camera(middle, 150 * MM, -60, 40)),
        ("flat", camera(middle, 120 * MM, -35, 4)),
        ("corner", camera((corner.0, corner.1), 12 * MM, -75, 50)),
        ("cut", camera(on_a_cut, 5 * MM, 20, 12)),
        ("below", camera(on_a_cut, 20 * MM, -90, -60)),
    ];
    let viewport = Viewport::new(1_000, 800);
    let mut renderer = pollster::block_on(Renderer::headless()).expect("a GPU adapter");
    let mut draw = |scene: &Scene| -> Vec<Image> {
        renderer.prepare(scene).unwrap();
        let images = cameras
            .iter()
            .map(|(_, c)| pollster::block_on(renderer.render_image(c, viewport)));
        images.map(Result::unwrap).collect()
    };
    let gaps = draw(&scene(1_000, tiles.clone(), Nm(10_000)));
    let (tiled, whole) = (draw(&scene(1, tiles, Nm(0))), draw(&scene(2_000, whole, Nm(0))));
    // Inside the copper, where a pixel and those around it are of one color. At its edges a triangle that is cut in
    // another way covers other samples of a pixel now and then.
    let differ = |image: &Image, whole: &Image| {
        let (mut inside, mut seams, mut edges) = (0, 0, 0);
        for (x, y) in (1..viewport.width - 1).flat_map(|x| (1..viewport.height - 1).map(move |y| (x, y))) {
            let (is, was) = (image.pixel(x, y).unwrap(), whole.pixel(x, y).unwrap());
            let around = (x - 1..=x + 1).flat_map(|x| (y - 1..=y + 1).map(move |y| (x, y)));
            let even = was[0] > 100 && around.into_iter().all(|(x, y)| whole.pixel(x, y) == Some(was));
            let differs = is.iter().zip(was).any(|(a, b)| a.abs_diff(b) > 2);
            inside += usize::from(even);
            seams += usize::from(even && differs);
            edges += usize::from(!even && differs);
        }
        (inside, seams, edges)
    };
    let mut found = 0;
    for (i, (name, _)) in cameras.iter().enumerate() {
        let (inside, seams, edges) = differ(&tiled[i], &whole[i]);
        assert!(inside > 10_000, "{name} shows {inside}");
        assert_eq!(seams, 0, "{name}");
        assert!(edges < 1_000, "{name}: {edges}");
        found += usize::from(differ(&gaps[i], &whole[i]).1 > 50);
    }
    assert!(found >= 3, "a gap of 10 µm is seen in {found} pictures");
}
