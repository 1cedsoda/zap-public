use std::collections::BTreeMap;

use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};
use zap_geom::layers::Stackup;
use zap_model::{ComponentDef, Design, Path, PortType, Value};

use super::{SYMBOLS, drill_drawing, holes};
use zap_geom::board::copper::Via;
use zap_geom::board::{Board, Footprints, Placement};
use zap_geom::footprint::{Drill, PadKind, placeholder};

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

fn design() -> Design {
    let mut d = Design::new();
    d.define_component(
        ComponentDef::new("J")
            .part()
            .port("p1", PortType::Net)
            .port("p2", PortType::Net),
    )
    .expect("J");
    d.define_component(ComponentDef::new("Top")).expect("Top");
    d.instantiate(Path::root(), "Top", Span::DETACHED).expect("top");
    d.instantiate(p("j1"), "J", Span::DETACHED).expect("j1");
    let mut header = Value::variant("Package", "Fixed");
    if let Value::Variant { fields, .. } = &mut header {
        fields.insert("0".to_owned(), Value::Str("Header".to_owned()));
    }
    d.record_param(&p("j1"), "package", header).expect("package");
    d
}

/// The two plated posts of `j1`.
fn footprints() -> Footprints {
    let mut header = placeholder(2);
    for pad in &mut header.pads {
        pad.kind = PadKind::Plated(Drill::round(mm(1)));
    }
    Footprints {
        named: [("Header".to_owned(), Ok(header))].into(),
        ..Footprints::default()
    }
}
#[test]
fn holes_group_by_tool_and_the_table_counts_them() {
    let d = design();
    let mut b = Board::rectangle(mm(20), mm(10), Stackup::two_layer_fr4());
    b.place(p("j1"), Placement::at(Point2::new(mm(10), mm(5))));
    b.vias.push(Via {
        by: Default::default(),
        make: Default::default(),
        at: Point2::new(mm(3), mm(3)),
        drill: Nm(300_000),
        diameter: Nm(600_000),
        from: 1,
        to: 2,
        net: None,
    });
    let designators = zap_model::refdes::assign(&d, &BTreeMap::new());
    let f = footprints();
    let tools = holes(&d, &b, &f, &designators);
    let counts: Vec<usize> = tools.values().map(Vec::len).collect();
    assert_eq!(
        counts,
        [1, 2],
        "the via's 0.3 mm before the header's holes: {tools:?}"
    );
    let scene = drill_drawing(&d, &b, &f, &designators).scene;
    // A circle for the via, a cross of two lines on each header hole.
    assert_eq!(scene.layers.get(&SYMBOLS).map(|l| l.items.len()), Some(1 + 2 * 2));
    let svg = crate::to_svg(&scene);
    assert!(svg.contains("3 holes, 2 tools"), "{svg}");
    let again = drill_drawing(&d, &b, &f, &designators);
    assert_eq!(scene, again.scene);
    let mut items = scene.layers.values().flat_map(|l| &l.items);
    assert!(items.all(|item| item.source.is_some_and(|id| again.sources.contains_key(&id))));
    assert!(
        again
            .sources
            .values()
            .any(|s| *s == crate::Source::Instance(p("j1")))
    );
}
