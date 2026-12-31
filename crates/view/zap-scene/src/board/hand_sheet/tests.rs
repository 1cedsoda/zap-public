use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};
use zap_geom::board::{Board, Footprints, Placement};
use zap_geom::layers::{Side, Stackup};
use zap_model::{ComponentDef, Design, Path, PortType};

use super::{HandRow, TABLE, hand_sheet};
use crate::Shape;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

#[test]
fn the_sheet_shows_the_sides_that_have_parts_by_hand() {
    let mut d = Design::new();
    let resistor = ComponentDef::new("Resistor").part();
    d.define_component(resistor.port("a", PortType::Net).port("b", PortType::Net))
        .expect("Resistor");
    d.define_component(ComponentDef::new("Top")).expect("Top");
    d.instantiate(Path::root(), "Top", Span::DETACHED).expect("top");
    let mut b = Board::rectangle(mm(20), mm(10), Stackup::two_layer_fr4());
    for (name, side) in [("near", Side::Top), ("far", Side::Bottom)] {
        d.instantiate(p(name), "Resistor", Span::DETACHED).expect("part");
        b.place(p(name), Placement::at(Point2::new(mm(5), mm(5))).on(side));
    }
    let row = |name: &str| HandRow {
        path: p(name),
        cells: vec!["R1".to_owned(), "5.000".to_owned()],
        designator: "R1".to_owned(),
    };
    let texts = |rows: &[HandRow]| -> Vec<String> {
        let sheet = hand_sheet(&d, &b, &Footprints::default(), "By hand", &["Ref", "X"], rows);
        assert!(crate::to_pdf(&sheet).starts_with(b"%PDF"));
        let items = sheet.layers[&TABLE].items.iter();
        items
            .filter_map(|i| match &i.shape {
                Shape::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        texts(&[row("near")]),
        ["Top", "By hand", "Ref", "R1", "X", "5.000"]
    );
    let both = texts(&[row("near"), row("far")]);
    assert!(both.contains(&"Bottom, seen from below".to_owned()), "{both:?}");
}
