//! The ratsnest of a board scene counts pads that poured or routed copper joins as connected.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};
use zap_geom::board::copper::{CopperGeometry, CopperItem};
use zap_geom::board::{Board, Footprints, Placement, pad_copper, pour};
use zap_geom::layers::Stackup;
use zap_model::{ComponentDef, Design, Path, PortType, ZONE_THERMAL, ZoneLayer, ZoneShape, ZoneSpec};
use zap_scene::board::{RATSNEST, build_scene};

const S: Span = Span::DETACHED;
const MM: i64 = 1_000_000;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

/// Three two-pad parts on top: `r1.a`, `r2.a` and `r3.a` on `gnd`, `r1.b`/`r2.b` on `sig`, `r3.b` alone.
fn design() -> Design {
    let mut d = Design::new();
    d.define_component(
        ComponentDef::new("R")
            .part()
            .port("a", PortType::Net)
            .port("b", PortType::Net),
    )
    .expect("R");
    d.define_component(ComponentDef::new("Top")).expect("Top");
    d.instantiate(Path::root(), "Top", S).expect("top");
    for name in ["r1", "r2", "r3"] {
        d.instantiate(p(name), "R", S).expect("r");
    }
    d.declare_net(p("gnd"), PortType::Net, S).expect("gnd");
    d.declare_net(p("sig"), PortType::Net, S).expect("sig");
    for pin in ["r1.a", "r2.a", "r3.a"] {
        d.connect(p("gnd"), p(pin), S).expect("gnd");
    }
    d.connect(p("sig"), p("r1.b"), S).expect("sig");
    d.connect(p("sig"), p("r2.b"), S).expect("sig");
    d
}

fn board() -> Board {
    let mut b = Board::rectangle(Nm(40 * MM), Nm(20 * MM), Stackup::two_layer_fr4());
    b.place(p("r1"), Placement::at(pt(8 * MM, 10 * MM)));
    b.place(p("r2"), Placement::at(pt(16 * MM, 10 * MM)));
    b.place(p("r3"), Placement::at(pt(32 * MM, 10 * MM)));
    b
}

/// The stackup index of the top copper.
fn top() -> usize {
    Stackup::two_layer_fr4().copper()[0]
}
fn zone(net: &str, shape: ZoneShape) -> ZoneSpec {
    ZoneSpec {
        instance: Path::root(),
        net: p(net),
        layer: ZoneLayer::Top,
        shape,
        clearance: Nm(300_000),
        connect: ZONE_THERMAL,
        priority: 0,
        keep_islands: false,
        keepouts: Vec::new(),
        span: S,
    }
}

#[test]
fn copper_takes_lines_out_of_the_ratsnest() {
    let (d, mut b) = (design(), board());
    let rats = |b: &Board| {
        build_scene(&d, b)
            .scene
            .layers
            .get(&RATSNEST)
            .map(|l| l.items.len())
            .expect("ratsnest")
    };
    // gnd: 3 pads, 2 lines; sig: 2 pads, 1 line.
    assert_eq!(rats(&b), 3);
    let poured = pour(
        &[zone("gnd", ZoneShape::Outline)],
        &d,
        &b,
        &Footprints::default(),
        &[],
        &[],
    );
    b.copper = poured.copper;
    assert_eq!(rats(&b), 1);
    // A track from pad to pad joins them as well.
    let center = |pin: &str| {
        pad_copper(&d, &b, &Footprints::default())
            .into_iter()
            .find(|c| c.pin == Some(p(pin)))
            .expect("pad")
            .center
    };
    let (r1b, r2b) = (center("r1.b"), center("r2.b"));
    b.copper = vec![CopperItem {
        by: Default::default(),
        layer: top(),
        net: Some("sig".into()),
        geometry: CopperGeometry::Track {
            points: vec![r1b, pt(r1b.x.0, 2 * MM), pt(r2b.x.0, 2 * MM), r2b],
            width: Nm(250_000),
        },
    }];
    assert_eq!(rats(&b), 2);
}
