// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
// A measurement prints what it measured.
#![allow(clippy::print_stderr)]
//! What the renderer does for every move of a drag on a board of 5,000 parts and 50,000 track segments (ignored: a
//! measurement that needs an adapter, a software one too; run by hand with
//! `cargo nextest run -p zap-scene --release --features standalone --run-ignored only drag_perf --no-capture`).

use std::sync::Arc;
use std::time::Instant;

use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};
use zap_scene::drag::{Lifted, Moving};
use zap_scene::render::Renderer;
use zap_scene::{
    Body, Cap, Item, Layer, LayerId, LayerRole, Mesh, MeshId, PickId, Polygon, Polyline, Scene, Transform3,
};

const PARTS: i64 = 5_000;
const ACROSS: i64 = 100;
const SEGMENTS: i64 = 10;

fn p(x_um: i64, y_um: i64) -> Point2 {
    Point2::new(Nm(x_um * 1_000), Nm(y_um * 1_000))
}

fn pick(tag: u64, part: i64) -> PickId {
    PickId(tag * 1_000_000 + u64::try_from(part).unwrap())
}

fn boxed(x: i64, y: i64, w: i64, h: i64) -> Polygon {
    Polygon {
        outer: vec![p(x - w, y - h), p(x + w, y - h), p(x + w, y + h), p(x - w, y + h)].into(),
        holes: Vec::new(),
    }
}

fn line(points: Vec<Point2>) -> Polyline {
    Polyline {
        points,
        width: Nm(150_000),
        cap: Cap::Round,
        closed: false,
    }
}

/// Every part has two pads, a track and a ratsnest line to the next one, an outline, a text of strokes and a body.
fn board() -> Scene {
    let mut scene = Scene::new(Rgba::BLACK);
    let layer = |name: &str, role, z| Layer::new(name, role, Rgba::opaque(200, 60, 60), z);
    let mut layers = [
        layer("copper", LayerRole::Copper, 0),
        layer("mask", LayerRole::Mask, 1),
        layer("paste", LayerRole::Paste, 2),
        layer("silk", LayerRole::Silk, 3),
        layer("fab", LayerRole::Fab, 4),
        layer("ratsnest", LayerRole::Custom("Ratsnest".into()), 5),
    ];
    let mesh = Mesh {
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 1.0]],
        indices: vec![0, 1, 2],
        prism: None,
    };
    scene.meshes.insert(MeshId(1), Arc::new(mesh));
    for part in 0..PARTS {
        let (x, y) = (part % ACROSS * 4_000, part / ACROSS * 4_000);
        for (k, dx) in [(0, -800), (1, 800)] {
            for layer in &mut layers[..3] {
                layer
                    .items
                    .push(Item::new(boxed(x + dx, y, 300, 400)).with_pick(pick(1 + k, part)));
            }
        }
        let way = (0..=SEGMENTS).map(|k| p(x + 800 + k * 160, y + k % 2 * 1_500));
        layers[0]
            .items
            .push(Item::new(line(way.collect())).with_pick(pick(3, part)));
        for k in 0..8 {
            let stroke = line(vec![p(x + k * 200, y + 900), p(x + k * 200 + 150, y + 1_500)]);
            layers[3].items.push(Item::new(stroke).with_pick(pick(4, part)));
        }
        layers[4]
            .items
            .push(Item::new(boxed(x, y, 1_500, 700)).with_pick(pick(4, part)));
        layers[5]
            .items
            .push(Item::new(line(vec![p(x + 800, y), p(x + 3_200, y)])).with_pick(pick(3, part)));
        scene.bodies.push(Body {
            mesh: MeshId(1),
            transform: Transform3 {
                translation: [p(x, y).x, p(x, y).y, Nm(0)],
                ..Transform3::default()
            },
            color: Rgba::WHITE,
            visible: true,
            pick: Some(pick(4, part)),
            source: None,
        });
    }
    scene.layers.extend((1..).map(LayerId).zip(layers));
    scene
}

#[test]
#[ignore = "measurement"]
fn drag_perf_of_the_renderer() {
    let mut renderer = pollster::block_on(Renderer::headless()).unwrap();
    let mut scene = board();
    let timed = |what: &str, renderer: &mut Renderer, scene: &Scene| {
        let clock = Instant::now();
        let made = renderer.prepare(scene).unwrap().made;
        let took = clock.elapsed().as_micros();
        if !what.is_empty() {
            eprintln!("{what:<28} {took:>8} us, {made} layers made");
        }
        (took, made)
    };
    timed("prepare the board", &mut renderer, &scene);
    let part = PARTS / 2;
    let moving = Moving {
        rigid: [pick(1, part), pick(2, part), pick(4, part)].into(),
        ends: [(pick(3, part), [pick(2, part)].into())].into(),
    };
    let lifted = Lifted::new(&mut scene, &moving);
    timed("prepare the drag start", &mut renderer, &scene);
    let mut took: Vec<u128> = (1..=100)
        .map(|n| {
            lifted.move_to(&mut scene, (Nm(n * 250_000), Nm(n * 50_000)));
            let (took, made) = timed("", &mut renderer, &scene);
            assert_eq!(made, lifted.layers().count());
            took
        })
        .collect();
    took.sort_unstable();
    eprintln!(
        "prepare a drag move          {:>8} us in the middle, {} us at most",
        took[50], took[99]
    );
}
