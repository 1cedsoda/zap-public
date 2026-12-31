#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use zap_base::num::Nm;

use super::*;
use crate::schematic::drawing::{Anchor, Seat, Stroke};
use crate::schematic::point;
use crate::schematic::symbol::{Orient, two_terminal};
use crate::value::Curve;

const M: Metrics = Metrics { g: 2_540_000 };
const G: i64 = M.g;

fn anchor(name: &str, at: Xy, edge: Side, lead: i64) -> Anchor {
    Anchor {
        name: name.to_owned(),
        also: Vec::new(),
        at: point(at),
        edge,
        lead: Nm(lead),
    }
}

fn line(from: Xy, to: Xy, pin: Option<&str>) -> Stroke {
    Stroke {
        shape: Curve::polyline(&[point(from), point(to)]).expect("a line"),
        width: Nm(100),
        filled: false,
        pin: pin.map(str::to_owned),
    }
}

fn part(strokes: Vec<Stroke>, anchors: Vec<Anchor>) -> PartSymbol {
    let pins = anchors.iter().enumerate().map(|(anchor, a)| {
        let seat = Seat { anchor, unit: None };
        (Path::parse(&format!("p.{}", a.name)).unwrap(), Some(seat))
    });
    PartSymbol {
        pins: pins.collect(),
        drawing: Arc::new(Drawing { strokes, anchors }),
        compact: None,
    }
}

fn pin(name: &str) -> PinIn {
    PinIn {
        path: Path::parse(&format!("p.{name}")).unwrap(),
        name: name.to_owned(),
        role: None,
        rail: None,
        net: None,
        label: None,
        number: None,
        group: None,
        slot: None,
        bus: None,
        member_of: None,
    }
}

fn drawn(part: &PartSymbol, pins: &[&str], m: Metrics) -> Option<Sym> {
    let pins = pins.iter().map(|p| pin(p)).collect();
    own(
        Path::parse("p").unwrap(),
        String::new(),
        Vec::new(),
        part,
        pins,
        m,
    )
}

fn points(sym: &Sym, m: Metrics) -> Vec<Vec<Xy>> {
    let marks = sym.marks(m).expect("a drawing").into_iter();
    marks
        .map(|m| match m.form {
            Form::Line { points, .. } => points,
            Form::Circle { center, .. } => vec![center],
        })
        .collect()
}

#[test]
fn connection_points_move_out_onto_the_grid() {
    let of = part(
        vec![line((0, 0), (3 * G, 0), None)],
        vec![
            anchor("grid", (-G, 0), Side::Left, G),
            anchor("beside", (3 * G + 10, G + 10), Side::Right, G),
            // Without a lead the trace would run half a square into the drawing.
            anchor("bare", (G, -G), Side::Bottom, 0),
        ],
    );
    let sym = drawn(&of, &["bare", "beside", "grid"], M).expect("a symbol");
    let places: Vec<(Xy, Xy)> = sym.pins.iter().map(|p| (p.at, p.attach)).collect();
    assert_eq!(
        places,
        [
            ((G, -2 * G), (G, -G)),
            ((4 * G, G), (2 * G + 10, G + 10)),
            ((-G, 0), (0, 0))
        ]
    );
    let Shape::Own { body } = sym.shape else {
        panic!("{:?}", sym.shape)
    };
    assert_eq!(body, ((0, -G), (3 * G, 2 * G)));
    // Everything it draws lies inside its box.
    assert!(sym.min.0 <= -G && sym.min.1 <= -2 * G && sym.max.0 >= 4 * G && sym.max.1 >= 2 * G);
}

#[test]
fn pins_at_one_point_or_without_an_anchor_have_no_drawing() {
    let of = part(
        vec![line((0, 0), (G, 0), None)],
        vec![
            anchor("a", (-G, 0), Side::Left, G),
            anchor("b", (-G, 100), Side::Left, G),
        ],
    );
    assert!(drawn(&of, &["a"], M).is_some());
    assert!(drawn(&of, &["a", "b"], M).is_none());
    assert!(drawn(&of, &["a", "c"], M).is_none());
}

#[test]
fn a_stroke_of_a_pin_the_part_does_not_have_is_left_out_and_another_grid_scales() {
    let of = part(
        vec![line((0, 0), (G, 0), None), line((0, G), (G, G), Some("b"))],
        vec![
            anchor("a", (-G, 0), Side::Left, G),
            anchor("b", (3 * G, 0), Side::Right, G),
        ],
    );
    assert_eq!(points(&drawn(&of, &["a", "b"], M).unwrap(), M).len(), 2);
    let half = Metrics { g: G / 2 };
    let sym = drawn(&of, &["a"], half).unwrap();
    assert_eq!(points(&sym, half), [vec![(0, 0), (G / 2, 0)]]);
    assert_eq!(sym.pins[0].at, (-G / 2, 0));
}

/// The bar of a diode stands where its cathode is, however the symbol lies; what lies beside the axis keeps its side.
#[test]
fn a_drawing_of_two_pins_follows_its_symbol() {
    let of = part(
        vec![line((3 * G, 0), (3 * G, G), None)],
        vec![
            anchor("a", (0, 0), Side::Left, G),
            anchor("k", (4 * G, 0), Side::Right, G),
        ],
    );
    let lying = |vertical, first, kind| {
        let orient = Some(Orient { vertical, first });
        let pins = vec![pin("a"), pin("k")];
        let path = Path::parse("p").unwrap();
        let mut sym = two_terminal(path, String::new(), Vec::new(), kind, pins, orient, M);
        dress(&mut sym, &of, M);
        points(&sym, M).remove(0)
    };
    let diode = PassiveKind::Diode;
    assert_eq!(lying(false, 0, diode), [(3 * G, 0), (3 * G, G)]);
    assert_eq!(lying(false, 1, diode), [(G, 0), (G, G)]);
    assert_eq!(lying(true, 0, diode), [(0, -3 * G), (G, -3 * G)]);
    assert_eq!(lying(true, 1, diode), [(0, -G), (G, -G)]);
    // The ends of a capacitor are alike.
    assert_eq!(lying(false, 1, PassiveKind::Capacitor), [(3 * G, 0), (3 * G, G)]);
}
