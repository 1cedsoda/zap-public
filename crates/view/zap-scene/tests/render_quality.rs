// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What makes a canvas look smooth, measured in pixels: strokes cover as much as their width says at every
//! angle and zoom, hairlines have no gaps, translucent strokes hide their joints, small text keeps its ink
//! and fades out, and the grid sits on its points. Needs a GPU adapter (a software one is enough), so ignored
//! by default: `cargo gc nextest run -p zap-scene --features standalone --run-ignored all render_quality`.

use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm, Point2};
use zap_scene::render::{Image, Renderer, Viewport};
use zap_scene::{
    Arc, Camera, Cap, Circle, Fill, Grid, HAlign, Item, Layer, LayerId, LayerRole, PlanCamera, Polyline,
    Scene, Shape, Style, Text, VAlign,
};

const VIEWPORT: Viewport = Viewport::new(128, 128);
/// 10 µm per pixel: 128 pixels show 1.28 mm.
const PIXEL: i64 = 10_000;

/// A point in pixels from the view's center, y up.
fn px(x: f64, y: f64) -> Point2 {
    Point2 {
        x: Nm((x * PIXEL as f64).round() as i64),
        y: Nm((y * PIXEL as f64).round() as i64),
    }
}

fn length(pixels: f64) -> Nm {
    Nm((pixels * PIXEL as f64).round() as i64)
}

fn line(points: Vec<Point2>, width: f64) -> Shape {
    Shape::Polyline(Polyline {
        points,
        width: length(width),
        cap: Cap::Round,
        closed: false,
    })
}

fn scene(shapes: Vec<Shape>, color: Rgba) -> Scene {
    let mut scene = Scene::new(Rgba::BLACK);
    let mut layer = Layer::new("test", LayerRole::Drawing, color, 0);
    layer.items = shapes.into_iter().map(Item::new).collect();
    scene.layers.insert(LayerId(1), layer);
    scene
}

fn renderer() -> Renderer {
    match pollster::block_on(Renderer::headless()) {
        Ok(renderer) => renderer,
        Err(error) => panic!("no headless GPU: {error:?}"),
    }
}

fn draw(renderer: &mut Renderer, scene: &Scene, nm_per_pixel: i64) -> Image {
    renderer.prepare(scene).unwrap();
    let camera = Camera::Plan(PlanCamera::new(Point2::ORIGIN, Nm(nm_per_pixel)));
    pollster::block_on(renderer.render_image(&camera, VIEWPORT)).unwrap()
}

/// The share of the pixel that is white: images hold sRGB, blending is linear.
fn coverage(image: &Image, x: u32, y: u32) -> f64 {
    let c = f64::from(image.pixel(x, y).unwrap()[1]) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn ink(image: &Image) -> f64 {
    (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .map(|(x, y)| coverage(image, x, y))
        .sum()
}

#[test]
#[ignore = "needs a GPU adapter"]
fn a_thin_line_covers_its_width_in_every_column_at_every_slope() {
    let mut renderer = renderer();
    for width in [1.0, 1.6, 2.5, 7.0] {
        for slope in [0.0, 0.07, 0.31, 0.5, 0.93] {
            let ends = vec![px(-80.0, -80.0 * slope + 0.3), px(80.0, 80.0 * slope + 0.3)];
            let image = draw(&mut renderer, &scene(vec![line(ends, width)], Rgba::WHITE), PIXEL);
            let expected = width * f64::hypot(1.0, slope);
            for x in 8..120 {
                let column: f64 = (0..128).map(|y| coverage(&image, x, y)).sum();
                // Four samples a pixel alone would step by a quarter.
                assert!(
                    (column - expected).abs() < 0.03 * expected.max(1.0),
                    "width {width} slope {slope} column {x}: {column} instead of {expected}"
                );
            }
        }
    }
}

#[test]
#[ignore = "needs a GPU adapter"]
fn a_hairline_has_no_gaps_and_the_same_strength_everywhere() {
    let mut renderer = renderer();
    for width in [0.05, 0.3, 0.7] {
        let ends = vec![px(-80.0, -23.0), px(80.0, 31.0)];
        let image = draw(&mut renderer, &scene(vec![line(ends, width)], Rgba::WHITE), PIXEL);
        let columns: Vec<f64> = (4..124)
            .map(|x| (0..128).map(|y| coverage(&image, x, y)).sum())
            .collect();
        let expected = f64::max(width, 0.45) * f64::hypot(1.0, 54.0 / 160.0);
        for (x, column) in columns.iter().enumerate() {
            assert!(
                (column - expected).abs() < 0.1,
                "width {width} column {x}: {column}, {expected}"
            );
        }
    }
}

#[test]
#[ignore = "needs a GPU adapter"]
fn a_translucent_stroke_does_not_show_its_joints() {
    let mut renderer = renderer();
    let half = Rgba::new(255, 255, 255, 128);
    let corners = [
        (-50.0, -40.0),
        (0.0, -40.0),
        (0.0, 0.0),
        (30.0, 30.0),
        (30.0, 50.0),
        (-40.0, 20.0),
    ];
    let mut shapes = vec![line(corners.map(|(x, y)| px(x + 0.37, y + 0.11)).to_vec(), 9.0)];
    let arc = Shape::Arc(Arc {
        center: px(-25.0, -10.0),
        radius: length(14.0),
        start: Angle(0),
        sweep: Angle(300_000_000),
        width: length(5.0),
        cap: Cap::Butt,
    });
    let single = draw(
        &mut renderer,
        &scene(vec![line(vec![px(-50.0, 0.0), px(50.0, 0.0)], 9.0)], half),
        PIXEL,
    );
    let once = coverage(&single, 64, 64);
    shapes.push(arc);
    for shape in shapes {
        let image = draw(&mut renderer, &scene(vec![shape], half), PIXEL);
        let most = (0..128 * 128)
            .map(|i| coverage(&image, i % 128, i / 128))
            .fold(0.0, f64::max);
        assert!((most - once).abs() < 0.02, "{most} instead of {once}");
    }
}

#[test]
#[ignore = "needs a GPU adapter"]
fn caps_joints_and_discs_have_their_area() {
    let mut renderer = renderer();
    let pi = core::f64::consts::PI;
    let bent = |cap| {
        Shape::Polyline(Polyline {
            points: vec![px(-30.0, 0.0), px(10.0, 0.0), px(10.0, 30.0)],
            width: length(8.0),
            cap,
            closed: false,
        })
    };
    // Two arms, less the inner corner counted twice, plus the quarter disc outside the corner.
    let arms = 8.0 * 70.0 - 16.0 + 4.0 * pi;
    let disc = Shape::Circle(Circle {
        center: px(3.3, -2.7),
        radius: length(11.0),
    });
    for (what, shape, area) in [
        ("butt", bent(Cap::Butt), arms),
        ("round", bent(Cap::Round), arms + 16.0 * pi),
        ("square", bent(Cap::Square), arms + 64.0),
        ("disc", disc, 121.0 * pi),
    ] {
        let drawn = ink(&draw(&mut renderer, &scene(vec![shape], Rgba::WHITE), PIXEL));
        assert!(
            (drawn / area - 1.0).abs() < 0.01,
            "{what}: {drawn} instead of {area}"
        );
    }
    let mut ring = scene(
        vec![Shape::Circle(Circle {
            center: px(0.2, 0.4),
            radius: length(20.0),
        })],
        Rgba::WHITE,
    );
    let outline = Style {
        fill: Fill::Outline { width: length(3.0) },
        ..Style::default()
    };
    let items = &mut ring.layers.get_mut(&LayerId(1)).unwrap().items;
    items.change(|_| Some(outline), |outline, _, style| *style = *outline);
    let drawn = ink(&draw(&mut renderer, &ring, PIXEL));
    let area = 2.0 * pi * 20.0 * 3.0;
    assert!(
        (drawn / area - 1.0).abs() < 0.01,
        "ring: {drawn} instead of {area}"
    );
}

fn text(cap: f64) -> Shape {
    Shape::Text(Text {
        anchor: px(0.0, 0.0),
        text: "R12".to_owned(),
        height: length(cap),
        rotation: Angle::ZERO,
        h_align: HAlign::Center,
        v_align: VAlign::Middle,
        mirrored: false,
        italic: false,
    })
}

#[test]
#[ignore = "needs a GPU adapter"]
fn small_text_keeps_its_ink_and_fades_out_before_it_is_noise() {
    let mut renderer = renderer();
    // Ink per square of the cap height; large text is drawn as outlines, small from the atlas.
    let mut share =
        |cap: f64| ink(&draw(&mut renderer, &scene(vec![text(cap)], Rgba::WHITE), PIXEL)) / (cap * cap);
    let large = share(40.0);
    for cap in [27.0, 20.0, 16.0] {
        let small = share(cap);
        assert!(
            (small / large - 1.0).abs() < 0.06,
            "cap {cap}: {small} of {large}"
        );
    }
    for cap in [10.0, 7.0, 5.0] {
        // A little heavier, so thin stems stay readable.
        let small = share(cap);
        assert!(
            (0.95..1.6).contains(&(small / large)),
            "cap {cap}: {small} of {large}"
        );
    }
    assert!(share(3.5) < 0.6 * large);
    assert!(share(2.4) < 0.001);
    // On a display with two device pixels per logical one, 4 device pixels are too small for the eye.
    renderer.set_pixel_ratio(2.0);
    assert!(ink(&draw(&mut renderer, &scene(vec![text(4.0)], Rgba::WHITE), PIXEL)) < 0.01);
}

#[test]
#[ignore = "needs a GPU adapter"]
fn the_grid_marks_its_points_and_hides_steps_too_fine_to_see() {
    let mut renderer = renderer();
    let mut grid = Grid {
        pitch: length(20.0),
        origin: Point2::ORIGIN,
        color: Rgba::WHITE,
        width: Nm(1),
        dots: true,
    };
    let mut empty = Scene::new(Rgba::BLACK);
    empty.grid = Some(grid);
    let dots = draw(&mut renderer, &empty, PIXEL);
    // The view's center is the corner between pixels 63 and 64: points lie in pixels 4, 24, 44, …
    for y in 0..128u32 {
        for x in 0..128u32 {
            let near = |v: u32, at: u32| (v + 20 - at) % 20;
            let on = near(x, 4) == 0 && near(y, 4) == 0;
            let far = (2..=18).contains(&near(x, 4)) || (2..=18).contains(&near(y, 4));
            let c = coverage(&dots, x, y);
            assert!(!on || c > 0.4, "no dot at {x} {y}: {c}");
            assert!(!far || c < 0.01, "ink off the grid at {x} {y}: {c}");
        }
    }
    grid.dots = false;
    empty.grid = Some(grid);
    let lines = draw(&mut renderer, &empty, PIXEL);
    assert!((coverage(&lines, 24, 11) - coverage(&lines, 24, 33)).abs() < 1e-6);
    assert!(coverage(&lines, 24, 11) > 0.2 && coverage(&lines, 14, 11) < 0.01);
    // Ten times out the pitch would be 2 pixels: every fifth line is drawn.
    let out = draw(&mut renderer, &empty, 10 * PIXEL);
    let bright = (0..128).filter(|&x| coverage(&out, x, 3) > 0.05).count();
    assert!((12..=14).contains(&bright), "{bright} lines");
    renderer.set_mark_origin(true);
    let marked = draw(&mut renderer, &empty, PIXEL);
    assert!(coverage(&marked, 64, 64 + 9) > coverage(&lines, 64, 64 + 9) + 0.2);
}
