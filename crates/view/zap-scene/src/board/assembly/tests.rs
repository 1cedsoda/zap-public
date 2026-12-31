use std::collections::BTreeMap;

use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};
use zap_geom::layers::{Side, Stackup};
use zap_model::{ComponentDef, Design, Path, PortType};

use super::{TEXT, assembly_drawing};
use zap_geom::board::{Board, Footprints, Placement, text_strokes};

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

fn design() -> Design {
    let mut d = Design::new();
    d.define_component(
        ComponentDef::new("Resistor")
            .part()
            .port("a", PortType::Net)
            .port("b", PortType::Net),
    )
    .expect("R");
    d.define_component(ComponentDef::new("Top")).expect("Top");
    d.instantiate(Path::root(), "Top", S).expect("top");
    for name in ["top_r", "bottom_r"] {
        d.instantiate(p(name), "Resistor", S).expect("r");
    }
    d
}

#[test]
fn each_side_names_its_own_parts_and_the_bottom_is_seen_from_below() {
    let d = design();
    let mut b = Board::rectangle(mm(20), mm(10), Stackup::two_layer_fr4());
    b.place(p("top_r"), Placement::at(Point2::new(mm(5), mm(5))));
    b.place(
        p("bottom_r"),
        Placement::at(Point2::new(mm(15), mm(5))).on(Side::Bottom),
    );
    let designators = zap_model::refdes::assign(&d, &BTreeMap::new());
    assert_eq!(designators.get(&p("top_r")), Some("R2"));
    let f = Footprints::default();
    let strokes =
        |text: &str, x: i64| text_strokes(text, Point2::new(mm(x), mm(5)), super::TEXT_HEIGHT, false, false);
    let top = assembly_drawing(&d, &b, &f, (&designators, &designators), Side::Top).scene;
    let text = |scene: &crate::Scene| scene.layers.get(&TEXT).map_or(0, |l| l.items.len());
    assert_eq!(text(&top), strokes("R2", 5).len());
    let bottom = assembly_drawing(&d, &b, &f, (&designators, &designators), Side::Bottom).scene;
    assert_eq!(text(&bottom), strokes("R1", -15).len());
    assert!(crate::to_svg(&bottom).contains("<svg"));
    let again = assembly_drawing(&d, &b, &f, (&designators, &designators), Side::Top);
    assert_eq!(top, again.scene);
    let made = |item: &crate::Item| again.sources.get(&item.source.unwrap()).cloned();
    let made: Vec<_> = top.layers[&TEXT].items.iter().map(made).collect();
    assert!(
        made.iter()
            .all(|m| *m == Some(crate::Source::Instance(p("top_r")))),
        "{made:?}"
    );
}

#[test]
fn a_part_that_is_not_fitted_says_so() {
    let mut d = design();
    d.leave_out(p("top_r"));
    let mut b = Board::rectangle(mm(20), mm(10), Stackup::two_layer_fr4());
    b.place(p("top_r"), Placement::at(Point2::new(mm(5), mm(5))));
    let designators = zap_model::refdes::assign(&d, &BTreeMap::new());
    let top = assembly_drawing(
        &d,
        &b,
        &Footprints::default(),
        (&designators, &designators),
        Side::Top,
    );
    let says = text_strokes(
        "R2 DNP",
        Point2::new(mm(5), mm(5)),
        super::TEXT_HEIGHT,
        false,
        false,
    );
    assert_eq!(
        top.scene.layers.get(&TEXT).map_or(0, |l| l.items.len()),
        says.len()
    );
}
