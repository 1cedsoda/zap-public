// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Draws through a real GPU adapter. Ignored by default: CI machines may have none. Run with
//! `cargo gc nextest run -p zap_scene::render --run-ignored all`.

use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm, Point2};
use zap_scene::drag::{Lifted, Moving};
use zap_scene::render::{Renderer, Viewport};
use zap_scene::{
    Body, Camera, HAlign, Item, Layer, LayerId, LayerRole, Mesh, MeshId, OrbitCamera, PickId, PlanCamera,
    Polygon, Projection, Scene, Section, Text, Transform3, VAlign,
};

const MM: i64 = 1_000_000;
const VIEWPORT: Viewport = Viewport::new(64, 64);

fn p(x_um: i64, y_um: i64) -> Point2 {
    Point2 {
        x: Nm(x_um * 1000),
        y: Nm(y_um * 1000),
    }
}

fn square(x0: i64, y0: i64, x1: i64, y1: i64) -> Polygon {
    Polygon {
        outer: vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)].into(),
        holes: vec![],
    }
}

fn scene() -> Scene {
    let mut scene = Scene::new(Rgba::BLACK);
    let mut copper = Layer::new("top copper", LayerRole::Copper, Rgba::opaque(255, 0, 0), 0);
    copper
        .items
        .push(Item::new(square(-1000, -1000, 1000, 1000)).with_pick(PickId(1)));
    let mut silk = Layer::new("top silk", LayerRole::Silk, Rgba::new(0, 0, 255, 128), 1);
    silk.items
        .push(Item::new(square(0, 0, 1000, 1000)).with_pick(PickId(2)));
    // Inserted in the opposite order of z: drawing must follow z, not ids.
    scene.layers.insert(LayerId(1), silk);
    scene.layers.insert(LayerId(2), copper);
    scene
}

fn plan() -> Camera {
    // 64 px show 4 mm.
    Camera::Plan(PlanCamera::new(p(0, 0), Nm(62_500)))
}

fn renderer() -> Renderer {
    match pollster::block_on(Renderer::headless()) {
        Ok(renderer) => renderer,
        Err(error) => panic!("no headless GPU: {error:?}"),
    }
}

#[test]
#[ignore = "needs a GPU adapter"]
fn plan_view_draws_layers_by_z_with_alpha_and_picks_the_top_item() {
    let mut renderer = renderer();
    renderer.prepare(&scene()).unwrap();
    let image = pollster::block_on(renderer.render_image(&plan(), VIEWPORT)).unwrap();
    assert_eq!(image.rgba.len(), 64 * 64 * 4);

    assert_eq!(image.pixel(2, 2), Some([0, 0, 0, 255]), "background");
    let red = image.pixel(24, 40).unwrap();
    assert!(
        red[0] >= 250 && red[1] <= 5 && red[2] <= 5,
        "copper only: {red:?}"
    );
    let blended = image.pixel(40, 24).unwrap();
    assert!(
        blended[0] > 50 && blended[2] > 50,
        "silk over copper: {blended:?}"
    );

    let mut pick = |x, y| pollster::block_on(renderer.pick(&plan(), VIEWPORT, x, y)).unwrap();
    assert_eq!(pick(40, 24), Some(PickId(2)));
    assert_eq!(pick(24, 40), Some(PickId(1)));
    assert_eq!(pick(2, 2), None);
}

/// Text is drawn by the GPU without a host font system: ink where the glyphs are, rotated with the item,
/// and two renders of the same scene are the same bytes.
#[test]
#[ignore = "needs a GPU adapter"]
fn text_is_drawn_rotated_and_deterministically() {
    let mut scene = Scene::new(Rgba::BLACK);
    let mut silk = Layer::new("silk", LayerRole::Silk, Rgba::WHITE, 0);
    for (rotation, x) in [(0, -1800), (90, 1500)] {
        silk.items.push(
            Item::new(Text {
                anchor: p(x, 0),
                text: "IIII".to_owned(),
                height: Nm(MM),
                rotation: Angle(rotation * 1_000_000),
                h_align: HAlign::Left,
                v_align: VAlign::Middle,
                mirrored: false,
                italic: false,
            })
            .with_pick(PickId(9)),
        );
    }
    scene.layers.insert(LayerId(1), silk);
    let mut renderer = renderer();
    renderer.prepare(&scene).unwrap();
    let a = pollster::block_on(renderer.render_image(&plan(), VIEWPORT)).unwrap();
    let b = pollster::block_on(renderer.render_image(&plan(), VIEWPORT)).unwrap();
    assert_eq!(a.rgba, b.rgba);
    let ink = |x0: u32, x1: u32, y0: u32, y1: u32| {
        (x0..x1)
            .flat_map(|x| (y0..y1).map(move |y| (x, y)))
            .filter(|&(x, y)| a.pixel(x, y).is_some_and(|p| p[0] > 128))
            .count()
    };
    // 16 px per mm, origin at the centre, y up: the flat text lies on row 32 to the right of x = 3, the
    // turned one in a column left of x = 56 going up from row 32.
    assert!(ink(4, 30, 24, 40) > 20, "flat text");
    assert_eq!(ink(4, 30, 0, 20), 0, "nothing above the flat text");
    assert!(ink(48, 60, 4, 32) > 20, "turned text");
    assert_eq!(ink(48, 60, 34, 64), 0, "the turned text runs up, not down");
    let mut pick = |x, y| pollster::block_on(renderer.pick(&plan(), VIEWPORT, x, y)).unwrap();
    let inked = (4..30)
        .find(|&x| a.pixel(x, 32).is_some_and(|p| p[0] > 128))
        .unwrap();
    assert_eq!(pick(inked, 32), Some(PickId(9)));
}

#[test]
#[ignore = "needs a GPU adapter"]
fn orbit_view_draws_bodies_and_picks_them() {
    let mut scene = Scene::new(Rgba::BLACK);
    scene.meshes.insert(MeshId(1), cube().into());
    scene.bodies.push(Body {
        mesh: MeshId(1),
        transform: Transform3::translation(Nm(0), Nm(0), Nm(0)),
        color: Rgba::opaque(0, 200, 0),
        visible: true,
        pick: Some(PickId(77)),
        source: None,
    });
    let camera = Camera::Orbit(OrbitCamera {
        target: [Nm(0); 3],
        distance: Nm(10 * MM),
        azimuth: Angle(-60_000_000),
        elevation: Angle(50_000_000),
        projection: Projection::Perspective {
            fov_y: Angle(45_000_000),
        },
    });
    let mut renderer = renderer();
    renderer.prepare(&scene).unwrap();
    let image = pollster::block_on(renderer.render_image(&camera, VIEWPORT)).unwrap();
    let center = image.pixel(32, 32).unwrap();
    assert!(center[1] > 40 && center[0] < 10, "lit body: {center:?}");
    assert_eq!(image.pixel(0, 0), Some([0, 0, 0, 255]));
    assert_eq!(
        pollster::block_on(renderer.pick(&camera, VIEWPORT, 32, 32)).unwrap(),
        Some(PickId(77))
    );
    assert_eq!(
        pollster::block_on(renderer.pick(&camera, VIEWPORT, 0, 0)).unwrap(),
        None
    );
    // A cut in front of the cube's far side leaves nothing of it, one behind its near side all of it.
    for (at, shown) in [(-2 * MM, false), (2 * MM, true)] {
        renderer.set_section(Some(Section { axis: 2, at: Nm(at) }));
        let image = pollster::block_on(renderer.render_image(&camera, VIEWPORT)).unwrap();
        assert_eq!(image.pixel(32, 32).unwrap()[1] > 40, shown, "cut at {at}");
        let pick = pollster::block_on(renderer.pick(&camera, VIEWPORT, 32, 32)).unwrap();
        assert_eq!(pick.is_some(), shown, "pick with a cut at {at}");
    }
    // The plan view does not draw bodies.
    let plan_image = pollster::block_on(renderer.render_image(&plan(), VIEWPORT)).unwrap();
    assert_eq!(plan_image.pixel(32, 32), Some([0, 0, 0, 255]));
}

/// The holes of a board are cut into its solids; what marks them in a plan would lie in them as a disc.
#[test]
#[ignore = "needs a GPU adapter"]
fn marks_of_drills_are_drawn_in_3d_only_without_bodies() {
    let mut scene = Scene::new(Rgba::BLACK);
    let mut drills = Layer::new("drills", LayerRole::DrillPlated, Rgba::opaque(227, 183, 46), 0);
    drills
        .items
        .push(Item::new(square(-1000, -1000, 1000, 1000)).with_pick(PickId(5)));
    scene.layers.insert(LayerId(1), drills);
    let camera = Camera::Orbit(OrbitCamera {
        target: [Nm(0); 3],
        distance: Nm(10 * MM),
        azimuth: Angle::RIGHT,
        elevation: Angle::RIGHT,
        projection: Projection::Orthographic,
    });
    let mut renderer = renderer();
    let mut seen = |scene: &Scene, camera: &Camera| {
        renderer.prepare(scene).unwrap();
        let image = pollster::block_on(renderer.render_image(camera, VIEWPORT)).unwrap();
        let pick = pollster::block_on(renderer.pick(camera, VIEWPORT, 32, 32)).unwrap();
        (image.pixel(32, 32) != Some([0, 0, 0, 255]), pick)
    };
    assert_eq!(seen(&scene, &camera), (true, Some(PickId(5))));
    scene.meshes.insert(MeshId(1), cube().into());
    scene.bodies.push(Body {
        mesh: MeshId(1),
        transform: Transform3::translation(Nm(20 * MM), Nm(0), Nm(0)),
        color: Rgba::opaque(0, 200, 0),
        visible: true,
        pick: None,
        source: None,
    });
    assert_eq!(seen(&scene, &camera), (false, None));
    assert_eq!(seen(&scene, &plan()), (true, Some(PickId(5))));
}
/// A 2 mm cube centered on the origin.
fn cube() -> Mesh {
    let positions = (0..8)
        .map(|i| {
            let c = |bit: u32| if i & (1 << bit) == 0 { -1.0 } else { 1.0 };
            [c(0), c(1), c(2)]
        })
        .collect();
    let faces = [
        [0, 1, 3, 2],
        [4, 6, 7, 5],
        [0, 4, 5, 1],
        [2, 3, 7, 6],
        [0, 2, 6, 4],
        [1, 5, 7, 3],
    ];
    let indices = faces
        .iter()
        .flat_map(|[a, b, c, d]| [*a, *b, *c, *a, *c, *d])
        .collect();
    Mesh {
        positions,
        indices,
        prism: None,
    }
}

/// The frame-polled readback that WebGL2 needs: only non-blocking polls, repeated until the result is in.
#[test]
#[ignore = "needs a GPU adapter"]
fn polled_requests_deliver_picks_and_images_without_waiting() {
    let mut renderer = renderer();
    renderer.prepare(&scene()).unwrap();
    let mut request = renderer.request_pick(&plan(), VIEWPORT, 40, 24).unwrap();
    let pick = loop {
        if let Some(result) = request.poll(&renderer) {
            break result.unwrap();
        }
        std::thread::yield_now();
    };
    assert_eq!(pick.map(|hit| hit.pick), Some(PickId(2)));
    let mut request = renderer.request_image(&plan(), VIEWPORT).unwrap();
    let image = loop {
        if let Some(result) = request.poll(&renderer) {
            break result.unwrap();
        }
        std::thread::yield_now();
    };
    let waited = pollster::block_on(renderer.render_image(&plan(), VIEWPORT)).unwrap();
    assert_eq!(image, waited);
}

/// A scene that fails to upload leaves the previous one drawn: here the second prepare succeeds, and
/// preparing the first scene again restores its picture exactly.
#[test]
#[ignore = "needs a GPU adapter"]
fn preparing_again_restores_the_same_picture() {
    let mut renderer = renderer();
    let first = renderer.prepare(&scene()).unwrap();
    assert!(first.skipped.is_empty());
    let before = pollster::block_on(renderer.render_image(&plan(), VIEWPORT)).unwrap();
    renderer.prepare(&Scene::new(Rgba::WHITE)).unwrap();
    renderer.prepare(&scene()).unwrap();
    let after = pollster::block_on(renderer.render_image(&plan(), VIEWPORT)).unwrap();
    assert_eq!(before, after);
}

/// A device that takes little in one buffer draws and picks a large mesh as any other: it gets the mesh in pieces.
#[test]
#[ignore = "needs a GPU adapter"]
fn a_mesh_beyond_the_limit_of_a_buffer_is_drawn_whole() {
    const MOST: u64 = 1 << 16;
    let small = pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        let mut limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
        limits.max_buffer_size = MOST;
        limits.max_uniform_buffer_binding_size = limits.max_uniform_buffer_binding_size.min(MOST);
        let descriptor = wgpu::DeviceDescriptor {
            required_limits: limits,
            ..wgpu::DeviceDescriptor::default()
        };
        let (device, queue) = adapter.request_device(&descriptor).await.unwrap();
        Renderer::new(device, queue, wgpu::TextureFormat::Rgba8UnormSrgb)
    });
    assert_eq!(small.device().limits().max_buffer_size, MOST);
    // 40 by 40 squares about the origin, 3 mm wide: 230 kB.
    let mut mesh = Mesh::default();
    for i in 0..1600_u16 {
        let (x, y) = (f32::from(i % 40) * 0.075 - 1.5, f32::from(i / 40) * 0.075 - 1.5);
        let first = u32::try_from(mesh.positions.len()).unwrap();
        for (dx, dy) in [(0.0, 0.0), (0.075, 0.0), (0.075, 0.075), (0.0, 0.075)] {
            mesh.positions.push([x + dx, y + dy, 0.0]);
        }
        mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
    }
    assert!(mesh.indices.len() as u64 * 24 > 3 * MOST);
    let mut scene = Scene::new(Rgba::BLACK);
    scene.meshes.insert(MeshId(1), mesh.into());
    scene.bodies.push(Body {
        mesh: MeshId(1),
        transform: Transform3::default(),
        color: Rgba::opaque(0, 200, 0),
        visible: true,
        pick: Some(PickId(7)),
        source: None,
    });
    let camera = Camera::Orbit(OrbitCamera {
        target: [Nm(0); 3],
        distance: Nm(8_000_000),
        azimuth: Angle::RIGHT,
        elevation: Angle::RIGHT,
        projection: Projection::Orthographic,
    });
    let mut seen = Vec::new();
    for mut renderer in [small, renderer()] {
        renderer.prepare(&scene).unwrap();
        let image = pollster::block_on(renderer.render_image(&camera, VIEWPORT)).unwrap();
        let picks = [(32, 32), (24, 40), (40, 24), (1, 1)]
            .map(|(x, y)| pollster::block_on(renderer.pick(&camera, VIEWPORT, x, y)).unwrap());
        seen.push((image, picks));
    }
    assert_eq!(
        seen[0].1,
        [Some(PickId(7)), Some(PickId(7)), Some(PickId(7)), None]
    );
    assert!(seen[0] == seen[1], "the pieces show another picture");
}
/// While a part is dragged only the layers with what moves are made anew, and the picture and its picks are those of a
/// renderer that never saw the drag.
#[test]
#[ignore = "needs a GPU adapter"]
fn a_drag_makes_only_the_layers_that_move() {
    let mut dragging = renderer();
    let mut shown = scene();
    let moving = Moving {
        rigid: [PickId(2)].into(),
        ..Moving::default()
    };
    let lifted = Lifted::new(&mut shown, &moving);
    dragging.prepare(&shown).unwrap();
    for step in 1..4 {
        lifted.move_to(&mut shown, (Nm(-step * 250_000), Nm(-step * 125_000)));
        let prepared = dragging.prepare(&shown).unwrap();
        assert_eq!((prepared.made, prepared.is_numbered_anew), (1, false));
    }
    let mut fresh = renderer();
    fresh.prepare(&shown).unwrap();
    let image = |r: &mut Renderer| pollster::block_on(r.render_image(&plan(), VIEWPORT)).unwrap();
    assert_eq!(image(&mut dragging), image(&mut fresh));
    for at in [(24, 40), (30, 30), (45, 45), (2, 2)] {
        let pick = |r: &mut Renderer| pollster::block_on(r.pick(&plan(), VIEWPORT, at.0, at.1)).unwrap();
        assert_eq!(pick(&mut dragging), pick(&mut fresh), "{at:?}");
    }
}

/// Lifting one of 2,500 parts makes its neighbours in the layer anew, not the layer, and so does putting it back.
#[test]
#[ignore = "needs a GPU adapter"]
fn a_drag_starts_with_the_items_around_the_part() {
    let mut shown = Scene::new(Rgba::BLACK);
    let mut copper = Layer::new("top copper", LayerRole::Copper, Rgba::opaque(255, 0, 0), 0);
    for i in 0..2_500 {
        let (x, y) = (i % 50 * 80 - 2000, i / 50 * 80 - 2000);
        let pick = PickId(u64::try_from(i).unwrap() + 1);
        copper
            .items
            .push(Item::new(square(x, y, x + 60, y + 60)).with_pick(pick));
    }
    shown.layers.insert(LayerId(1), copper);
    let mut dragging = renderer();
    assert_eq!(dragging.prepare(&shown).unwrap().items, 2_500);
    let same = |dragging: &mut Renderer, shown: &Scene| {
        let mut fresh = renderer();
        fresh.prepare(shown).unwrap();
        let image = |r: &mut Renderer| pollster::block_on(r.render_image(&plan(), VIEWPORT)).unwrap();
        assert_eq!(image(dragging), image(&mut fresh));
        for at in [(32, 32), (33, 31), (40, 24), (5, 60)] {
            let pick = |r: &mut Renderer| pollster::block_on(r.pick(&plan(), VIEWPORT, at.0, at.1)).unwrap();
            assert_eq!(pick(dragging), pick(&mut fresh), "{at:?}");
        }
    };
    let moving = Moving {
        rigid: [PickId(1_276)].into(),
        ..Moving::default()
    };
    let lifted = Lifted::new(&mut shown, &moving);
    let start = dragging.prepare(&shown).unwrap();
    assert!((1..400).contains(&start.items), "{} items", start.items);
    lifted.move_to(&mut shown, (Nm(500_000), Nm(500_000)));
    assert_eq!(dragging.prepare(&shown).unwrap().items, 1);
    same(&mut dragging, &shown);
    lifted.settle(&mut shown);
    let end = dragging.prepare(&shown).unwrap();
    assert!((1..400).contains(&end.items), "{} items", end.items);
    same(&mut dragging, &shown);
}
/// A dimmed layer fades into the background without new geometry, and picks as before.
#[test]
#[ignore = "needs a GPU adapter"]
fn a_dimmed_layer_fades_into_the_background() {
    let mut renderer = renderer();
    let mut scene = scene();
    scene.background = Rgba::opaque(0, 0, 100);
    scene.layers.get_mut(&LayerId(1)).unwrap().visible = false;
    let copper = |scene: &Scene, renderer: &mut Renderer| {
        renderer.prepare(scene).unwrap();
        let image = pollster::block_on(renderer.render_image(&plan(), VIEWPORT)).unwrap();
        image.pixel(24, 40).unwrap()
    };
    assert_eq!(copper(&scene, &mut renderer), [255, 0, 0, 255]);
    scene.layers.get_mut(&LayerId(2)).unwrap().dim = 204;
    let [r, g, b, _] = copper(&scene, &mut renderer);
    // A fifth of the red, four fifths of the blue, in sRGB.
    assert!(
        r.abs_diff(51) <= 2 && g == 0 && b.abs_diff(80) <= 2,
        "{r} {g} {b}"
    );
    let pick = pollster::block_on(renderer.pick(&plan(), VIEWPORT, 24, 40)).unwrap();
    assert_eq!(pick, Some(PickId(1)));
}
