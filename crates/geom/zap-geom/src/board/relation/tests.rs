use std::collections::BTreeMap;

use zap_base::diag::Span;
use zap_model::{ComponentDef, PortType};

use super::*;
use crate::board::Placement;

fn p(path: &str) -> Path {
    Path::parse(path).expect("a path")
}

fn mm_(v: f64) -> Nm {
    Nm((v * 1e6) as i64)
}

fn at(x: f64, y: f64) -> Point2 {
    Point2::new(mm_(x), mm_(y))
}

/// Parts with two pins, `a` and `b`, where the test puts them.
struct Bench {
    design: Design,
    placements: Placements,
    footprints: Footprints,
}

fn bench(parts: &[(&str, f64, f64)]) -> Bench {
    let mut design = Design::new();
    let two = ComponentDef::new("C").part();
    let two = two.port("a", PortType::Net).port("b", PortType::Net);
    design.define_component(two).expect("C");
    design.define_component(ComponentDef::new("Top")).expect("Top");
    design
        .instantiate(Path::root(), "Top", Span::DETACHED)
        .expect("the root");
    let mut placed = BTreeMap::new();
    for (name, x, y) in parts {
        design.instantiate(p(name), "C", Span::DETACHED).expect("a part");
        placed.insert(p(name), zap_model::Placed::at(at(*x, *y), Span::DETACHED));
    }
    Bench {
        design,
        placements: Placements::from_placed(&placed),
        footprints: Footprints::default(),
    }
}

impl Bench {
    fn judge(&self, rule: LayoutRule) -> Verdict {
        let constraint = LayoutConstraint {
            rule,
            span: Span::DETACHED,
            scope: Path::root(),
        };
        let judge = Judge::new(&self.design, &self.footprints, &self.placements);
        judge.judge(&constraint).expect("everything is on the board")
    }

    fn holds(&self, rule: LayoutRule) -> bool {
        self.judge(rule).holds
    }
}

fn part(path: &str) -> RuleEnd {
    RuleEnd::Parts {
        of: p(path),
        parts: vec![p(path)],
    }
}

fn origins(paths: &[&str]) -> Vec<PlaceAnchor> {
    paths.iter().map(|x| PlaceAnchor::Origin(p(x))).collect()
}

fn square(half: f64) -> ZoneShape {
    ZoneShape::Rect {
        center: Point2::ORIGIN,
        width: mm_(2.0 * half),
        height: mm_(2.0 * half),
    }
}

#[test]
fn a_gap_is_measured_between_the_edges_of_the_nearest_pads() {
    let b = bench(&[("u", 0.0, 0.0), ("v", 10.0, 0.0)]);
    let judge = Judge::new(&b.design, &b.footprints, &b.placements);
    let (u, v) = (judge.pads(&part("u")), judge.pads(&part("v")));
    let brute = u
        .iter()
        .flat_map(|x| v.iter().filter_map(|y| apart(&x.outline, &y.outline)))
        .map(|(far, ..)| far)
        .fold(f64::INFINITY, f64::min);
    let (far, ..) = nearest(&u, &v).expect("two parts");
    assert!((far - brute).abs() < 1.0, "{far} {brute}");
    assert!(far < 10e6, "less than from center to center");
    let there = Nm(far.round() as i64);
    let gap = |bound| LayoutRule::Gap {
        a: part("u"),
        b: part("v"),
        bound,
    };
    assert!(b.holds(gap(LengthBound::AtMost(there))));
    assert!(b.holds(gap(LengthBound::AtLeast(there))));
    assert!(!b.holds(gap(LengthBound::AtMost(Nm(there.0 - 1_000)))));
    assert!(!b.holds(gap(LengthBound::AtLeast(Nm(there.0 + 1_000)))));
    let said = b.judge(gap(LengthBound::AtMost(mm_(1.0))));
    assert!(
        said.said.contains("u.") && said.said.contains("v."),
        "{}",
        said.said
    );
    assert_eq!(said.gap, Some(there));
}

/// The sweep along x finds what comparing every pair finds.
#[test]
fn the_nearest_of_many_pads_are_the_nearest_of_all_pairs() {
    let mut seed: u64 = 7;
    let mut next = |most: i64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        i64::try_from(seed >> 33).expect("31 bits") % most
    };
    for _ in 0..50 {
        let mut pads = |name: &str| -> Vec<Pad> {
            (0..12)
                .map(|i| {
                    let (x, y) = (next(40_000_000), next(40_000_000));
                    let (w, h) = (next(3_000_000) + 1, next(3_000_000) + 1);
                    let corner = |dx, dy| Point2::new(Nm(x + dx), Nm(y + dy));
                    let ring = vec![corner(0, 0), corner(w, 0), corner(w, h), corner(0, h)];
                    Pad::new(p(&format!("{name}{i}")), None, corner(w / 2, h / 2), ring)
                })
                .collect()
        };
        let (a, b) = (pads("a"), pads("b"));
        let all = a
            .iter()
            .flat_map(|x| b.iter().filter_map(|y| super::apart(&x.outline, &y.outline)));
        let least = all.map(|(far, ..)| far).fold(f64::INFINITY, f64::min);
        let (far, ..) = nearest(&a, &b).expect("pads");
        assert!((far - least).abs() < 1.0, "{far} instead of {least}");
    }
}

#[test]
fn an_area_holds_what_is_inside_by_the_margin() {
    let b = bench(&[("u", 0.0, 0.0), ("v", 40.0, 0.0), ("w", 10.0, 0.0)]);
    let region = |of: &str, outside, margin: f64| LayoutRule::Region {
        what: part(of),
        area: square(10.0),
        margin: mm_(margin),
        outside,
    };
    assert!(b.holds(region("u", false, 0.0)) && !b.holds(region("u", true, 0.0)));
    assert!(b.holds(region("v", true, 0.0)) && !b.holds(region("v", false, 0.0)));
    assert!(!b.holds(region("u", false, 9.9)), "the courtyard has a size");
    // On the edge it is neither.
    assert!(!b.holds(region("w", false, 0.0)) && !b.holds(region("w", true, 0.0)));
    // No corner of the part lies in a strip through it, and none of a spot below it is near its edge.
    let outside = |width: f64, height: f64| LayoutRule::Region {
        what: part("u"),
        area: ZoneShape::Rect {
            center: Point2::ORIGIN,
            width: mm_(width),
            height: mm_(height),
        },
        margin: Nm::ZERO,
        outside: true,
    };
    assert!(!b.holds(outside(0.1, 40.0)) && !b.holds(outside(0.1, 0.1)));
}

#[test]
fn arrangements_are_places_from_the_first_part() {
    let row = bench(&[("u", 1.0, 1.0), ("v", 4.0, 1.0), ("w", 7.0, 1.0)]);
    let paths = || vec![p("u"), p("v"), p("w")];
    let pattern = |x: f64| LayoutRule::Pattern {
        parts: paths(),
        step: (mm_(x), Nm::ZERO),
    };
    assert!(row.holds(pattern(3.0)) && !row.holds(pattern(2.0)));
    let order = |of: &[&str], descending| LayoutRule::Order {
        axis: PlaceAxis::X,
        anchors: origins(of),
        descending,
    };
    assert!(row.holds(order(&["u", "v", "w"], false)));
    assert!(row.holds(order(&["w", "v", "u"], true)));
    assert!(!row.holds(order(&["v", "u", "w"], false)));
    let even = |b: &Bench| {
        b.holds(LayoutRule::Distribute {
            axis: PlaceAxis::X,
            parts: paths(),
        })
    };
    assert!(even(&row));
    assert!(!even(&bench(&[
        ("u", 1.0, 1.0),
        ("v", 4.0, 1.0),
        ("w", 9.0, 1.0)
    ])));
    let grid = bench(&[("u", 0.0, 0.0), ("v", 5.0, 0.0), ("w", 0.0, -5.0)]);
    let arranged = |b: &Bench, shape, step| {
        b.holds(LayoutRule::Arrange {
            parts: paths(),
            shape,
            step,
        })
    };
    assert!(arranged(&grid, Arrangement::Grid, Some(mm_(5.0))));
    assert!(arranged(&grid, Arrangement::Grid, None));
    assert!(!arranged(&grid, Arrangement::Circle, None));
    assert!(!arranged(&row, Arrangement::Grid, None));
}

/// Neighbours on a circle are a step apart, and all are equally far from its center.
#[test]
fn a_circle_has_its_step_between_neighbours() {
    for count in 2..9 {
        let on = places(Arrangement::Circle, count, 1000.0);
        for (i, (x, y)) in on.iter().enumerate() {
            let (u, v) = on[(i + 1) % count];
            let step = (u - x).hypot(v - y);
            assert!((step - 1000.0).abs() < 1e-6, "{count}: {step}");
        }
    }
}

#[test]
fn a_mirror_image_a_curve_and_a_side() {
    let mut b = bench(&[("u", -3.0, 2.0), ("v", 3.0, 2.0)]);
    let anchor = |x: &str| PlaceAnchor::Origin(p(x));
    let mirrored = |x: f64| LayoutRule::Symmetric {
        a: anchor("u"),
        b: anchor("v"),
        about: (at(x, 0.0), at(x, 10.0)),
    };
    assert!(b.holds(mirrored(0.0)) && !b.holds(mirrored(0.5)));
    let on = |y: f64| LayoutRule::On {
        point: anchor("u"),
        curve: vec![at(-9.0, y), at(9.0, y)],
    };
    assert!(b.holds(on(2.0)) && !b.holds(on(3.0)));
    let side = || LayoutRule::SameSide {
        a: part("u"),
        b: part("v"),
    };
    assert!(b.holds(side()));
    let below = Placement {
        side: Side::Bottom,
        ..Placement::at(at(3.0, 2.0))
    };
    b.placements.place(p("v"), below);
    assert!(!b.holds(side()));
}

#[test]
fn an_offset_turns_with_its_part() {
    let mut b = bench(&[("u", 1.0, 1.0), ("v", 1.0, 4.0)]);
    let beside = || PlaceAnchor::Offset {
        anchor: Box::new(PlaceAnchor::Origin(p("u"))),
        by: at(3.0, 0.0),
    };
    let meets = || LayoutRule::Dist {
        a: beside(),
        b: PlaceAnchor::Origin(p("v")),
        axis: None,
        bound: LengthBound::Equal(Nm::ZERO),
    };
    assert!(!b.holds(meets()));
    let turned = Placement {
        rotation: zap_base::num::Angle(zap_base::num::Angle::FULL_TURN.0 / 4),
        ..Placement::at(at(1.0, 1.0))
    };
    b.placements.place(p("u"), turned);
    assert!(b.holds(meets()));
}

#[test]
fn the_areas_of_a_group_and_of_a_loop() {
    let b = bench(&[("u", 0.0, 0.0), ("v", 10.0, 0.0)]);
    let group = |max| LayoutRule::Hull {
        what: RuleEnd::Parts {
            of: Path::root(),
            parts: vec![p("u"), p("v")],
        },
        max,
    };
    assert!(b.holds(group(1_000_000_000_000_000)) && !b.holds(group(1_000_000_000_000)));
    assert_eq!(
        area(&[at(0.0, 0.0), at(2.0, 0.0), at(2.0, 3.0), at(0.0, 3.0)]),
        6_000_000_000_000
    );
    let points = [
        at(0.0, 0.0),
        at(4.0, 0.0),
        at(1.0, 1.0),
        at(0.0, 4.0),
        at(4.0, 4.0),
    ];
    assert_eq!(hull(&points).len(), 4, "a point inside is no corner");
}

/// A relation about a part without a stated place waits for the board, and is checked once.
#[test]
fn a_relation_is_checked_where_its_parts_are_known() {
    let b = bench(&[("u", 0.0, 0.0), ("v", 10.0, 0.0), ("w", 20.0, 0.0)]);
    let near = |x: &str, y: &str| LayoutConstraint {
        rule: LayoutRule::Gap {
            a: part(x),
            b: part(y),
            bound: LengthBound::AtMost(mm_(1.0)),
        },
        span: Span::DETACHED,
        scope: Path::root(),
    };
    let layout = BoardLayout {
        constraints: vec![near("u", "v"), near("v", "w")],
        ..BoardLayout::default()
    };
    let mut stated = b.placements.clone();
    stated.remove(&p("w"));
    assert!(needs_solver(&b.design, &layout, &stated));
    assert!(!needs_solver(&b.design, &layout, &b.placements));
    let found = |about| {
        let on = (&b.placements, &b.footprints);
        findings(&b.design, &layout, &[], on, &stated, about)
    };
    let [first] = found(About::Stated).try_into().expect("one finding");
    let [second] = found(About::Solved).try_into().expect("one finding");
    assert_eq!(first.code, codes::RELATION);
    assert!(first.message.contains("near(u, v)"), "{}", first.message);
    assert!(second.message.contains("near(v, w)"), "{}", second.message);
}
