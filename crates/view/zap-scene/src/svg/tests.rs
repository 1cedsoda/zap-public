use zap_base::num::{Angle, Nm, Point2};

use crate::{
    Arc, Cap, Circle, Fill, Item, Layer, LayerId, LayerRole, PickId, Polygon, Polyline, Scene, Style,
    SvgOptions, Text, to_svg, to_svg_with,
};
use zap_base::color::Rgba;

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

fn scene() -> Scene {
    let mut s = Scene::new(Rgba::opaque(0, 16, 35));
    let mut top = Layer::new("F.Cu", LayerRole::Copper, Rgba::opaque(200, 52, 52), 20);
    top.items.push(
        Item::new(Polygon {
            outer: vec![pt(0, 0), pt(2, 0), pt(2, 1), pt(0, 1)].into(),
            holes: Vec::new(),
        })
        .with_pick(PickId(0xab)),
    );
    top.items.push(Item::new(Circle {
        center: pt(5, 5),
        radius: mm(1),
    }));
    let mut bottom = Layer::new("B.Cu", LayerRole::Copper, Rgba::new(77, 127, 196, 128), 10);
    bottom.items.push(Item::new(Polyline {
        points: vec![pt(0, 0), pt(10, 4)],
        width: Nm(250_000),
        cap: Cap::Round,
        closed: false,
    }));
    bottom.items.push(
        Item::new(Polygon {
            outer: vec![pt(1, 1), pt(3, 1), pt(3, 3)].into(),
            holes: Vec::new(),
        })
        .with_style(Style {
            color: None,
            fill: Fill::Outline { width: Nm(50_000) },
            fade_to: None,
            dash: None,
            hatch: None,
            cutout: None,
        }),
    );
    let mut silk = Layer::new("Silk", LayerRole::Silk, Rgba::WHITE, 30);
    silk.items.push(Item::new(Text {
        anchor: pt(1, 2),
        text: "R1 <a&b>".into(),
        height: mm(1),
        rotation: Angle::RIGHT,
        h_align: crate::HAlign::Center,
        v_align: crate::VAlign::Middle,
        mirrored: true,
        italic: false,
    }));
    silk.items.push(Item::new(Arc {
        center: pt(0, 0),
        radius: mm(2),
        start: Angle::ZERO,
        sweep: Angle::RIGHT,
        width: Nm(100_000),
        cap: Cap::Butt,
    }));
    let mut hidden = Layer::new("Hidden", LayerRole::Custom("Dielectric".into()), Rgba::BLACK, 0);
    hidden.visible = false;
    s.layers.insert(LayerId(1000), top);
    s.layers.insert(LayerId(1001), bottom);
    s.layers.insert(LayerId(7), silk);
    s.layers.insert(LayerId(3), hidden);
    s
}

#[test]
fn layers_in_draw_order_as_groups() {
    let svg = to_svg(&scene());
    let order: Vec<usize> = ["layer-3", "layer-1001", "layer-1000", "layer-7"]
        .iter()
        .map(|id| svg.find(&format!("<g id=\"{id}\"")).expect(id))
        .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{svg}");
    assert!(svg.contains("data-name=\"Hidden\" data-role=\"Dielectric\" data-z=\"0\" display=\"none\""));
    assert_eq!(svg.matches("<g ").count(), 4);
}

#[test]
fn y_is_flipped_and_numbers_are_exact_millimeters() {
    let svg = to_svg(&scene());
    assert!(
        svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\""),
        "{svg}"
    );
    assert!(svg.contains("<path d=\"M 0 0 L 2 0 L 2 -1 L 0 -1 Z\""), "{svg}");
    assert!(svg.contains("data-pick=\"00000000000000ab\""));
    assert!(svg.contains("<circle cx=\"5\" cy=\"-5\" r=\"1\" fill=\"#c83434\""));
    assert!(svg.contains("points=\"0,0 10,-4\""));
    assert!(svg.contains("stroke-opacity=\"0.502\""));
    assert!(svg.contains("fill=\"none\" stroke=\"#4d7fc4\""));
}

#[test]
fn arcs_text_and_mirroring() {
    let svg = to_svg(&scene());
    assert!(svg.contains("<path d=\"M 2 0 A 2 2 0 0 0 0 -2\""), "{svg}");
    assert!(
        svg.contains("transform=\"translate(1 -2) rotate(-90) scale(-1 1)\""),
        "{svg}"
    );
    assert!(svg.contains(">R1 &lt;a&amp;b&gt;</text>"));
}

#[test]
fn deterministic_and_background_optional() {
    assert_eq!(to_svg(&scene()), to_svg(&scene()));
    let plain = to_svg_with(
        &scene(),
        &SvgOptions {
            margin: Nm::ZERO,
            background: false,
            ..SvgOptions::default()
        },
    );
    assert!(!plain.contains("<rect"));
    assert!(plain.ends_with("</svg>\n"));
}

#[test]
fn empty_scene_has_a_view_box_around_the_origin() {
    let svg = to_svg(&Scene::new(Rgba::BLACK));
    assert!(svg.contains("viewBox=\"-1 -1 2 2\""), "{svg}");
}

#[test]
fn italic_text_says_so() {
    let mut s = scene();
    assert!(!to_svg(&s).contains("font-style"));
    for layer in s.layers.values_mut() {
        layer.items.change(
            |_| Some(()),
            |(), shape, _| {
                if let crate::Shape::Text(text) = shape {
                    text.italic = true;
                }
            },
        );
    }
    assert_eq!(to_svg(&s).matches(" font-style=\"italic\"").count(), 1);
}
