use zap_base::num::{Nm, Point2};

use crate::{Circle, Fill, Item, Layer, LayerId, LayerRole, PlanCamera, Polyline, Scene, Style};
use zap_base::color::Rgba;

fn p(x: i64, y: i64) -> Point2 {
    Point2 { x: Nm(x), y: Nm(y) }
}

#[test]
fn draw_order_is_by_z_then_id() {
    let mut scene = Scene::new(Rgba::BLACK);
    scene
        .layers
        .insert(LayerId(3), Layer::new("c", LayerRole::Silk, Rgba::WHITE, 5));
    scene
        .layers
        .insert(LayerId(1), Layer::new("a", LayerRole::Copper, Rgba::WHITE, 5));
    scene
        .layers
        .insert(LayerId(2), Layer::new("b", LayerRole::Mask, Rgba::WHITE, -1));
    let ids: Vec<LayerId> = scene.draw_order().iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, vec![LayerId(2), LayerId(1), LayerId(3)]);
}

#[test]
fn equal_builds_compare_equal_and_item_order_matters() {
    let build = |reverse: bool| {
        let mut scene = Scene::new(Rgba::BLACK);
        let mut layer = Layer::new("top", LayerRole::Copper, Rgba::opaque(200, 120, 40), 0);
        let mut items = vec![
            Item::new(Circle {
                center: p(0, 0),
                radius: Nm(5),
            }),
            Item::new(Circle {
                center: p(9, 0),
                radius: Nm(1),
            }),
        ];
        if reverse {
            items.reverse();
        }
        layer.items = items.into();
        scene.layers.insert(LayerId(7), layer);
        scene
    };
    assert_eq!(build(false), build(false));
    // Order is part of the contract: the same items pushed in another order are another scene.
    assert_ne!(build(false), build(true));
}

#[test]
fn square_caps_on_diagonals_are_covered() {
    let mut scene = Scene::new(Rgba::BLACK);
    let mut layer = Layer::new("top", LayerRole::Silk, Rgba::WHITE, 0);
    layer.items.push(Item::new(Polyline {
        points: vec![p(0, 0), p(100, 100)],
        width: Nm(20),
        cap: crate::Cap::Square,
        closed: false,
    }));
    scene.layers.insert(LayerId(1), layer);
    // The cap corner at (100, 100) reaches y = 100 + 10·√2 ≈ 114.1.
    let (lo, hi) = scene.bounds_2d().expect("bounds");
    assert!(
        hi.y.0 >= 115 && hi.x.0 >= 115 && lo.x.0 <= -15 && lo.y.0 <= -15,
        "{lo:?} {hi:?}"
    );
}

#[test]
fn arcs_count_with_their_circle() {
    let mut scene = Scene::new(Rgba::BLACK);
    let mut layer = Layer::new("top", LayerRole::Silk, Rgba::WHITE, 0);
    layer.items.push(Item::new(crate::Arc {
        center: p(0, 0),
        radius: Nm(50),
        start: zap_base::num::Angle::ZERO,
        sweep: zap_base::num::Angle(10_000_000),
        width: Nm(2),
        cap: crate::Cap::Round,
    }));
    scene.layers.insert(LayerId(1), layer);
    assert_eq!(scene.bounds_2d(), Some((p(-51, -51), p(51, 51))));
}

#[test]
fn fit_accepts_corners_in_any_order_and_new_clamps_zoom() {
    let a = PlanCamera::fit(p(-1000, 0), p(1000, 500), 100, 100);
    let b = PlanCamera::fit(p(1000, 500), p(-1000, 0), 100, 100);
    assert_eq!(a, b);
    assert_eq!(PlanCamera::new(p(0, 0), Nm(0)).nm_per_pixel, Nm(1));
    assert_eq!(PlanCamera::new(p(0, 0), Nm(-5)).nm_per_pixel, Nm(1));
}

#[test]
fn bounds_include_stroke_width_and_skip_hidden_layers() {
    let mut scene = Scene::new(Rgba::BLACK);
    let mut layer = Layer::new("top", LayerRole::Copper, Rgba::WHITE, 0);
    layer.items.push(Item::new(Polyline {
        points: vec![p(0, 0), p(100, 50)],
        width: Nm(10),
        cap: crate::Cap::Round,
        closed: false,
    }));
    layer.items.push(
        Item::new(Circle {
            center: p(-100, 0),
            radius: Nm(20),
        })
        .with_style(Style {
            color: None,
            fill: Fill::Outline { width: Nm(4) },
            fade_to: None,
            dash: None,
            hatch: None,
            cutout: None,
        }),
    );
    scene.layers.insert(LayerId(1), layer);
    let mut hidden = Layer::new("hidden", LayerRole::Notes, Rgba::WHITE, 1);
    hidden.visible = false;
    hidden.items.push(Item::new(Circle {
        center: p(10_000, 10_000),
        radius: Nm(1),
    }));
    scene.layers.insert(LayerId(2), hidden);

    assert_eq!(scene.bounds_2d(), Some((p(-122, -22), p(105, 55))));
    assert_eq!(Scene::default().bounds_2d(), None);
}

#[test]
fn fit_centers_and_rounds_zoom_up() {
    let camera = PlanCamera::fit(p(-1000, 0), p(1000, 500), 100, 100);
    assert_eq!(camera.center, p(0, 250));
    assert_eq!(camera.nm_per_pixel, Nm(20));
    let odd = PlanCamera::fit(p(0, 0), p(1001, 1), 100, 100);
    assert_eq!(odd.nm_per_pixel, Nm(11));
}

/// A text counts with the box it covers, by its alignment and quarter turns, not as a square as wide as
/// the text around its anchor (a long label once made a schematic's extent a 62 cm square).
#[test]
fn texts_count_with_their_box() {
    let text = |h_align, v_align, rotation| crate::Text {
        anchor: p(1000, 0),
        text: "abcdefghij".to_owned(),
        height: Nm(100),
        rotation: zap_base::num::Angle(rotation),
        h_align,
        v_align,
        mirrored: false,
        italic: false,
    };
    use crate::{HAlign, VAlign};
    // Ten characters of 62 at a size of 100.
    assert_eq!(
        text(HAlign::Left, VAlign::Bottom, 0).bounds(),
        (p(1000, 0), p(1620, 100))
    );
    assert_eq!(
        text(HAlign::Center, VAlign::Middle, 0).bounds(),
        (p(690, -50), p(1310, 50))
    );
    // A quarter turn counterclockwise: the text reads upwards from its anchor.
    assert_eq!(
        text(HAlign::Left, VAlign::Bottom, 90_000_000).bounds(),
        (p(900, 0), p(1000, 620))
    );
    let mut scene = Scene::new(Rgba::BLACK);
    let mut layer = Layer::new("top", LayerRole::Silk, Rgba::WHITE, 0);
    layer.items.push(Item::new(text(HAlign::Right, VAlign::Top, 0)));
    scene.layers.insert(LayerId(1), layer);
    assert_eq!(scene.bounds_2d(), Some((p(380, -100), p(1000, 0))));
}
