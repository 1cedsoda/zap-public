use std::collections::BTreeMap;

use zap_base::diag::Span;
use zap_base::num::{Angle, Nm, Point2};
use zap_model::{ComponentDef, Design, Path, Placed, PortType};

use crate::board::{auto_place, fit_outline};
use zap_geom::board::{Footprints, Placement, Placements};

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
    d.declare_net(p("n1"), PortType::Net, S).expect("n1");
    d.connect(p("n1"), p("r1.a"), S).expect("n1~r1.a");
    d.connect(p("n1"), p("r3.a"), S).expect("n1~r3.a");
    d
}

fn placed() -> BTreeMap<Path, Placed> {
    BTreeMap::from([(p("r1"), Placed::at(Point2::new(mm(10), mm(10)), S))])
}

#[test]
fn unplaced_parts_go_right_of_the_placed_ones() {
    let d = design();
    let mut placements = Placements::from_placed(&placed());
    let diags = auto_place(&d, &mut placements, &Footprints::default());
    let codes: Vec<&str> = diags.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["board.auto_placed", "board.auto_placed"]);
    assert_eq!(diags[0].path.as_deref(), Some("r2"));
    let r1 = placements.get(&p("r1")).expect("r1").position;
    for name in ["r2", "r3"] {
        let at = placements.get(&p(name)).expect(name).position;
        assert!(at.x.0 > r1.x.0, "{name} at {at:?} is right of r1 at {r1:?}");
    }
    // Same input, same placement.
    let mut again = Placements::from_placed(&placed());
    auto_place(&d, &mut again, &Footprints::default());
    assert_eq!(again, placements);
}

/// Copies of a module look the same, whichever way they are turned, and each lies at its own place.
#[test]
fn unplaced_parts_of_a_block_lie_around_it() {
    let mut d = design();
    d.define_component(ComponentDef::new("Block")).expect("Block");
    for block in ["b1", "b2"] {
        d.instantiate(p(block), "Block", S).expect("block");
        for name in ["hi", "lo"] {
            d.instantiate(p(&format!("{block}.{name}")), "R", S).expect("r");
        }
    }
    let mut placements = Placements::from_placed(&placed());
    let block = |x| Placement::at(Point2::new(mm(x), mm(50)));
    placements.place(p("b1"), block(100));
    placements.place(p("b2"), block(200).rotated(Angle::RIGHT));
    let found = auto_place(&d, &mut placements, &Footprints::default());
    let own = |name: &str| *placements.get(&p(name)).expect(name);
    for name in ["hi", "lo"] {
        assert_eq!(own(&format!("b1.{name}")), own(&format!("b2.{name}")));
    }
    let sum = |of: fn(&Point2) -> i64| of(&own("b1.hi").position) + of(&own("b1.lo").position);
    assert_eq!((sum(|at| at.x.0), own("b1.hi").position.x.0 < 0), (0, true));
    let paths: Vec<&str> = found.iter().filter_map(|f| f.path.as_deref()).collect();
    assert_eq!(paths, ["b1.hi", "b1.lo", "b2.hi", "b2.lo", "r2", "r3"]);
    // The others stay near what is placed on the board itself and beside everything.
    assert!(own("r2").position.x.0 > mm(200).0);
}

/// With a part of the block placed, the others go beside it, in the frame of the block.
#[test]
fn unplaced_parts_of_a_block_go_right_of_its_placed_ones() {
    let mut d = design();
    d.define_component(ComponentDef::new("Block")).expect("Block");
    d.instantiate(p("b"), "Block", S).expect("block");
    for name in ["b.hi", "b.lo"] {
        d.instantiate(p(name), "R", S).expect("r");
    }
    let mut placements = Placements::from_placed(&placed());
    placements.place(
        p("b"),
        Placement::at(Point2::new(mm(100), mm(50))).rotated(Angle::RIGHT),
    );
    placements.place(p("b.hi"), Placement::at(Point2::new(mm(3), mm(4))));
    let found = auto_place(&d, &mut placements, &Footprints::default());
    let lo = placements.get(&p("b.lo")).expect("lo").position;
    assert!(lo.x.0 > mm(3).0 && (lo.y.0 - mm(4).0).abs() < mm(2).0, "{lo:?}");
    // The hint is a statement: its position is in the block, too.
    let hint = found[0].hints.join(" ");
    assert!(hint.contains(&format!("{}", lo.x.0 / 1_000_000)), "{hint}");
}

#[test]
fn nothing_to_do_when_everything_is_placed() {
    let d = design();
    let mut all = placed();
    all.insert(p("r2"), Placed::at(Point2::new(mm(20), mm(10)), S));
    all.insert(p("r3"), Placed::at(Point2::new(mm(30), mm(10)), S));
    let mut placements = Placements::from_placed(&all);
    assert!(auto_place(&d, &mut placements, &Footprints::default()).is_empty());
}

#[test]
fn the_generated_outline_encloses_every_part() {
    let d = design();
    let mut placements = Placements::from_placed(&placed());
    auto_place(&d, &mut placements, &Footprints::default());
    let outline = fit_outline(&d, &placements, &Footprints::default());
    assert_eq!(outline.outer.len(), 4);
    let (lo, hi) = (outline.outer[0], outline.outer[2]);
    for (_, placement) in placements.iter() {
        let at = placement.position;
        assert!(lo.x.0 < at.x.0 && at.x.0 < hi.x.0 && lo.y.0 < at.y.0 && at.y.0 < hi.y.0);
    }
}
