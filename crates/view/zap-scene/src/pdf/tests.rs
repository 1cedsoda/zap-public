use zap_base::num::{Angle, Nm, Point2};

use crate::{
    Arc, Cap, Circle, Fill, HAlign, Item, Layer, LayerRole, Polygon, Polyline, Scene, Style, Text, VAlign,
    to_pdf,
};
use zap_base::color::Rgba;

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

fn scene() -> Scene {
    let mut s = Scene::new(Rgba::opaque(255, 255, 255));
    let mut layer = Layer::new(
        "fab",
        LayerRole::Custom("fab".to_owned()),
        Rgba::opaque(0, 0, 0),
        1,
    );
    layer.items.push(Item::new(Polyline {
        points: vec![pt(0, 0), pt(50, 0), pt(50, 20), pt(0, 20)],
        width: Nm(200_000),
        cap: Cap::Round,
        closed: true,
    }));
    layer.items.push(Item::new(Polygon {
        outer: vec![pt(1, 1), pt(5, 1), pt(5, 5), pt(1, 5)].into(),
        holes: vec![vec![pt(2, 2), pt(3, 2), pt(3, 3)].into()],
    }));
    layer.items.push(
        Item::new(Circle {
            center: pt(10, 10),
            radius: mm(1),
        })
        .with_style(Style {
            fill: Fill::Outline { width: Nm(100_000) },
            ..Style::default()
        }),
    );
    layer.items.push(Item::new(Arc {
        center: pt(20, 10),
        radius: mm(2),
        start: Angle::ZERO,
        sweep: Angle(90_000_000),
        width: Nm(100_000),
        cap: Cap::Butt,
    }));
    layer.items.push(Item::new(Text {
        anchor: pt(30, 10),
        text: "R1 (10kΩ ±1%)".to_owned(),
        height: mm(1),
        rotation: Angle(90_000_000),
        h_align: HAlign::Center,
        v_align: VAlign::Middle,
        mirrored: false,
        italic: false,
    }));
    s.layers.insert(crate::LayerId(1), layer);
    s
}

#[test]
fn a_pdf_with_its_cross_reference_table_right() {
    let bytes = to_pdf(&scene());
    let text = String::from_utf8_lossy(&bytes).into_owned();
    assert!(text.starts_with("%PDF-1.4\n"));
    assert!(text.ends_with("%%EOF\n"));
    // Every offset in the table points at its object.
    let xref = text.find("\nxref\n").expect("xref") + 1;
    let start: usize = text[text.rfind("startxref\n").expect("startxref") + 10..]
        .lines()
        .next()
        .and_then(|l| l.parse().ok())
        .expect("number");
    assert_eq!(start, bytes[..xref].len());
    let table: Vec<usize> = text[xref..]
        .lines()
        .skip(3)
        .take(5)
        .map(|l| l[..10].parse().expect("offset"))
        .collect();
    for (i, offset) in table.into_iter().enumerate() {
        let head = format!("{} 0 obj", i + 1);
        assert_eq!(&bytes[offset..offset + head.len()], head.as_bytes());
    }
    // The page is the bounds (50 x 20 mm, the stroke's half width around it; the turned text's Helvetica
    // box inside them) plus 5 mm: 60.2 x 30.2 mm.
    assert!(text.contains("/MediaBox [0 0 170.646 85.606]"), "{text}");
    // The text in Helvetica, `Ω` spelled out, `±` as WinAnsi octal, the parentheses escaped.
    assert!(text.contains("/BaseFont /Helvetica"));
    assert!(text.contains("(R1 \\(10kOhm \\2611%\\)) Tj"), "{text}");
    assert!(text.contains("f*\n"));
    assert!(text.contains(" c\n"));
}

#[test]
fn same_scene_same_bytes() {
    assert_eq!(to_pdf(&scene()), to_pdf(&scene()));
    assert!(!to_pdf(&Scene::new(Rgba::opaque(0, 0, 0))).is_empty());
}
