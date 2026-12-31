use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm, Point2};

use super::explode;
use crate::{Body, Item, Layer, LayerId, LayerRole, Mesh, MeshId, Polygon, Scene, Transform3};

const MM: i64 = 1_000_000;

fn plane(role: LayerRole, elevation: i64) -> Layer {
    let at = |x: i64, y: i64| Point2 {
        x: Nm(x * MM),
        y: Nm(y * MM),
    };
    let mut layer = Layer::new("plane", role, Rgba::BLACK, 0);
    layer.elevation = Nm(elevation);
    layer.items.push(Item::new(Polygon {
        outer: vec![at(0, 0), at(20, 0), at(20, 10), at(0, 10)].into(),
        holes: Vec::new(),
    }));
    layer
}

fn body(mesh: u64, z: i64, turned: i64) -> Body {
    Body {
        mesh: MeshId(mesh),
        transform: Transform3 {
            translation: [Nm::ZERO, Nm::ZERO, Nm(z)],
            rotation: [Angle(turned * MM), Angle::ZERO, Angle::ZERO],
        },
        color: Rgba::BLACK,
        visible: true,
        pick: None,
        source: None,
    }
}

/// A board of 1.6 mm with silkscreen on both sides, and a part of 1 mm on each.
fn board() -> Scene {
    let mut scene = Scene::new(Rgba::BLACK);
    let copper = LayerRole::Copper;
    for (id, role, z) in [
        (0, copper.clone(), 0),
        (1, copper, 1_600_000),
        (2, LayerRole::Silk, 1_620_000),
        (3, LayerRole::Silk, -20_000),
    ] {
        scene.layers.insert(LayerId(id), plane(role, z));
    }
    let column = |height: f32| Mesh {
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, height]],
        indices: vec![0, 1, 2],
        prism: None,
    };
    scene.meshes.insert(MeshId(1), column(1.6).into());
    scene.meshes.insert(MeshId(2), column(1.0).into());
    // The slab, a part on top, and one turned over below.
    scene.bodies = vec![body(1, 0, 0), body(2, 1_600_000, 0), body(2, 0, 180)];
    scene
}

fn heights(scene: &Scene) -> (Vec<i64>, Vec<i64>) {
    let bodies = scene.bodies.iter().map(|b| b.transform.translation[2].0);
    (
        scene.layers.values().map(|l| l.elevation.0).collect(),
        bodies.collect(),
    )
}

#[test]
fn planes_and_parts_leave_the_slab_in_their_order() {
    let mut scene = board();
    explode(&mut scene, 100);
    // A step is a twentieth of the 20 mm the board is long.
    let (layers, bodies) = heights(&scene);
    assert_eq!(
        layers,
        [-MM, 1_600_000 + MM, 1_620_000 + 2 * MM, -20_000 - 2 * MM]
    );
    assert_eq!(bodies, [0, 1_600_000 + 3 * MM, -3 * MM]);
}

#[test]
fn the_heights_reach_from_the_lowest_part_to_the_highest() {
    let mut scene = board();
    let (low, high) = scene.heights().unwrap();
    explode(&mut scene, 100);
    let (lower, higher) = scene.heights().unwrap();
    assert!(lower < low && higher > high);
    assert_eq!(Scene::new(Rgba::BLACK).heights(), None);
}
#[test]
fn nothing_moves_at_zero_percent_or_without_a_board() {
    let mut scene = board();
    explode(&mut scene, 0);
    assert_eq!(scene, board());
    let mut empty = Scene::new(Rgba::BLACK);
    explode(&mut empty, 100);
    assert_eq!(empty, Scene::new(Rgba::BLACK));
}
