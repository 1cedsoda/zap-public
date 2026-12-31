use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{FileId, Span};
use zap_base::num::{Angle, Nm, Point2};
use zap_geom::layers::Side;
use zap_model::{
    BoardLayout, ComponentDef, Design, LayoutConstraint, LayoutRule, LengthBound, OutlineSpec, Path,
    PlaceAnchor, PlaceAxis, Placed, PortType, Pose, RuleEnd,
};

use super::{PlaceOptions, SoftTerm, broken, outline_polygon, rounded_rect, settle, solve_layout};
use zap_geom::board::{Footprints, Placements, codes, resolve};

const S: Span = Span::DETACHED;

fn span(start: u32) -> Span {
    Span::new(FileId(1), start, start + 4)
}

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

fn at(x: i64, y: i64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

/// `u1` and `c1`..`c3`, all two-pin parts; `u1.a` and `c1.a` share the net `vdd`.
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
    for name in ["u1", "c1", "c2", "c3"] {
        d.instantiate(p(name), "R", S).expect("part");
    }
    d.declare_net(p("vdd"), PortType::Net, S).expect("vdd");
    d.connect(p("vdd"), p("u1.a"), S).expect("u1.a");
    d.connect(p("vdd"), p("c1.a"), S).expect("c1.a");
    d
}

fn placements(entries: &[(&str, Point2)]) -> Placements {
    let placed: BTreeMap<Path, Placed> = entries.iter().map(|(n, q)| (p(n), Placed::at(*q, S))).collect();
    Placements::from_placed(&placed)
}

fn layout(rules: Vec<(LayoutRule, Span)>) -> BoardLayout {
    BoardLayout {
        constraints: rules
            .into_iter()
            .map(|(rule, span)| LayoutConstraint {
                rule,
                span,
                scope: Path::root(),
            })
            .collect(),
        ..BoardLayout::default()
    }
}

fn pin(part: &str, pin: &str) -> PlaceAnchor {
    PlaceAnchor::Pin {
        part: p(part),
        pin: p(&format!("{part}.{pin}")),
    }
}

/// The pads `a` of `c1` and `u1` at most so many millimeters apart, from center to center.
fn reach(within: i64) -> LayoutRule {
    LayoutRule::Dist {
        a: pin("c1", "a"),
        b: pin("u1", "a"),
        axis: None,
        bound: LengthBound::AtMost(mm(within)),
    }
}

/// `start` with `u1` locked.
fn held(mut start: Placements) -> Placements {
    let u1 = *start.get(&p("u1")).expect("u1");
    start.place(p("u1"), u1.locked());
    start
}
/// The board position of the pad `pin` sits on.
fn pad(d: &Design, placements: &Placements, part: &str, pin: &str) -> Point2 {
    let fp = resolve(d, &p(part), &Footprints::default());
    let index = fp
        .pins
        .iter()
        .position(|q| q.as_ref() == Some(&p(&format!("{part}.{pin}"))))
        .expect("pad");
    let world = placements.world(&p(part)).expect("placed");
    world
        .frame
        .apply_point(fp.footprint.pads[index].center)
        .expect("point")
}

fn dist(a: Point2, b: Point2) -> f64 {
    zap_base::num::math::hypot((a.x.0 - b.x.0) as f64, (a.y.0 - b.y.0) as f64)
}

fn solve(d: &Design, start: &Placements, layout: &BoardLayout) -> super::LayoutSolution {
    solve_layout(
        d,
        start,
        layout,
        &Footprints::default(),
        None,
        &PlaceOptions::default(),
    )
}

#[test]
fn a_distance_brings_the_pads_within_reach_and_leaves_what_is_locked() {
    let d = design();
    let start = held(placements(&[
        ("u1", at(10, 10)),
        ("c1", at(40, 30)),
        ("c2", at(0, 30)),
        ("c3", at(30, 0)),
    ]));
    let l = layout(vec![(reach(2), span(10))]);
    let out = solve(&d, &start, &l);
    assert!(out.solved, "{:?}", out.diagnostics);
    assert_eq!(out.moved, [p("c1")]);
    let gap = dist(
        pad(&d, &out.placements, "c1", "a"),
        pad(&d, &out.placements, "u1", "a"),
    );
    assert!(gap <= 2_000_001.0, "pad gap {gap} nm");
    for name in ["u1", "c2", "c3"] {
        assert_eq!(
            out.placements.get(&p(name)),
            start.get(&p(name)),
            "{name} must not move"
        );
    }
    // The courtyards do not overlap.
    let boxes = super::part_boxes(&d, &out.placements, &Footprints::default());
    let (u, c) = (boxes[3], boxes[0]); // path order: c1, c2, c3, u1
    let apart =
        c.1.x.0 <= u.0.x.0 + 1 || u.1.x.0 <= c.0.x.0 + 1 || c.1.y.0 <= u.0.y.0 + 1 || u.1.y.0 <= c.0.y.0 + 1;
    assert!(apart, "courtyards overlap: {c:?} {u:?}");
}

#[test]
fn soft_terms_pull_a_moved_part_closer_but_never_against_a_constraint() {
    let d = design();
    let start = held(placements(&[("u1", at(10, 10)), ("c1", at(40, 30))]));
    let l = layout(vec![(reach(10), span(10))]);
    let plain = solve(&d, &start, &l);
    let options = PlaceOptions {
        soft: vec![SoftTerm::Attract {
            a: PlaceAnchor::Center(p("c1")),
            b: PlaceAnchor::Center(p("u1")),
            weight: 1,
        }],
        ..PlaceOptions::default()
    };
    let pulled = solve_layout(&d, &start, &l, &Footprints::default(), None, &options);
    assert!(plain.solved && pulled.solved, "{:?}", pulled.diagnostics);
    let gap = |out: &super::LayoutSolution| {
        dist(
            pad(&d, &out.placements, "c1", "a"),
            pad(&d, &out.placements, "u1", "a"),
        )
    };
    assert!(
        gap(&pulled) + 1_000_000.0 < gap(&plain),
        "soft {} nm, plain {} nm",
        gap(&pulled),
        gap(&plain)
    );
    assert_eq!(pulled.placements.get(&p("u1")), start.get(&p("u1")));
    let boxes = super::part_boxes(&d, &pulled.placements, &Footprints::default());
    let (u, c) = (boxes[1], boxes[0]); // path order: c1, u1
    let apart =
        c.1.x.0 <= u.0.x.0 + 1 || u.1.x.0 <= c.0.x.0 + 1 || c.1.y.0 <= u.0.y.0 + 1 || u.1.y.0 <= c.0.y.0 + 1;
    assert!(apart, "courtyards overlap: {c:?} {u:?}");
}

#[test]
fn parts_in_a_knot_settle_one_by_one_where_every_rule_holds() {
    let d = design();
    let start = held(placements(&[
        ("u1", at(0, 0)),
        ("c1", at(1, 0)),
        ("c2", at(1, 0)),
        ("c3", at(1, 0)),
    ]));
    let footprints = Footprints::default();
    let layout = layout(vec![(reach(4), S)]);
    let movable: BTreeSet<Path> = ["c1", "c2", "c3"].map(p).into();
    assert!(!broken(&d, &start, &layout, &footprints, &movable).is_empty());
    let settled = settle(&d, &start, &layout, &footprints, &movable).expect("room");
    assert_eq!(broken(&d, &settled, &layout, &footprints, &movable), Vec::new());
    assert_eq!(settled.get(&p("u1")), start.get(&p("u1")));
    // Where a rule leaves no room, nothing is claimed.
    let tight = self::layout(vec![(reach(0), S)]);
    assert!(settle(&d, &start, &tight, &footprints, &movable).is_none());
}

#[test]
fn the_same_input_gives_the_same_placement() {
    let d = design();
    let start = placements(&[("u1", at(10, 10)), ("c1", at(40, 30))]);
    let l = layout(vec![(reach(2), S)]);
    assert_eq!(solve(&d, &start, &l), solve(&d, &start, &l));
}

#[test]
fn a_part_with_only_a_pose_is_seeded_next_to_its_anchor_with_its_rotation_and_side() {
    let d = design();
    let start = placements(&[("u1", at(10, 10))]);
    let pad_of = |part: &str| RuleEnd::Pins {
        of: format!("{part}.a"),
        pins: vec![(p(part), p(&format!("{part}.a")))],
    };
    let mut l = layout(vec![(
        LayoutRule::Gap {
            a: pad_of("c1"),
            b: pad_of("u1"),
            bound: LengthBound::AtMost(mm(2)),
        },
        S,
    )]);
    l.poses.insert(
        p("c1"),
        Pose {
            rotation: Angle(90_000_000),
            bottom: true,
            locked: false,
            span: S,
        },
    );
    let out = solve(&d, &start, &l);
    assert!(out.solved, "{:?}", out.diagnostics);
    let c1 = out.placements.get(&p("c1")).expect("c1 placed");
    assert_eq!((c1.rotation, c1.side), (Angle(90_000_000), Side::Bottom));
    assert!(
        dist(
            pad(&d, &out.placements, "c1", "a"),
            pad(&d, &out.placements, "u1", "a")
        ) <= 5_000_000.0
    );
}

#[test]
fn locked_parts_stay_and_an_impossible_requirement_is_a_conflict_naming_both_statements() {
    let d = design();
    let mut start = placements(&[("c1", at(0, 0)), ("c2", at(20, 0))]);
    let c1 = *start.get(&p("c1")).expect("c1");
    start.place(p("c1"), c1.locked());
    let l = layout(vec![
        (
            LayoutRule::Dist {
                a: PlaceAnchor::Center(p("c1")),
                b: PlaceAnchor::Center(p("c2")),
                axis: None,
                bound: LengthBound::AtMost(mm(10)),
            },
            span(10),
        ),
        (
            LayoutRule::Dist {
                a: PlaceAnchor::Center(p("c1")),
                b: PlaceAnchor::Center(p("c2")),
                axis: None,
                bound: LengthBound::AtLeast(mm(15)),
            },
            span(30),
        ),
    ]);
    let out = solve(&d, &start, &l);
    assert!(!out.solved);
    assert_eq!(
        out.placements.get(&p("c1")),
        start.get(&p("c1")),
        "locked c1 moved"
    );
    assert_eq!(
        out.placements.get(&p("c2")),
        start.get(&p("c2")),
        "a failed group keeps its start"
    );
    let conflict = out
        .diagnostics
        .iter()
        .find(|d| d.code == zap_geom::solve::codes::CONFLICT)
        .expect("a conflict");
    let mut spans: Vec<Span> = conflict.labels.iter().map(|l| l.span).collect();
    spans.push(conflict.span);
    spans.sort();
    assert_eq!(spans, [span(10), span(30)], "{conflict:?}");
    assert!(
        conflict.message.contains("dist(c1, c2) <= 10mm"),
        "{}",
        conflict.message
    );
}

#[test]
fn a_row_spaces_parts_by_the_step_and_align_lines_them_up() {
    let d = design();
    let start = placements(&[("c1", at(0, 0)), ("c2", at(7, 4)), ("c3", at(3, -5))]);
    let l = layout(vec![(
        LayoutRule::Pattern {
            parts: vec![p("c1"), p("c2"), p("c3")],
            step: (mm(5), Nm::ZERO),
        },
        S,
    )]);
    let out = solve(&d, &start, &l);
    assert!(out.solved, "{:?}", out.diagnostics);
    let pos = |n: &str| out.placements.get(&p(n)).expect(n).position;
    for (a, b) in [("c1", "c2"), ("c2", "c3")] {
        assert!(
            (pos(b).x.0 - pos(a).x.0 - mm(5).0).abs() <= 2,
            "{a} {b}: {:?} {:?}",
            pos(a),
            pos(b)
        );
        assert!((pos(b).y.0 - pos(a).y.0).abs() <= 2);
    }

    let l = layout(vec![(
        LayoutRule::Align {
            axis: PlaceAxis::Y,
            anchors: vec![PlaceAnchor::Origin(p("c1")), PlaceAnchor::Origin(p("c2"))],
        },
        S,
    )]);
    let out = solve(&d, &start, &l);
    let pos = |n: &str| out.placements.get(&p(n)).expect(n).position;
    assert!((pos("c1").y.0 - pos("c2").y.0).abs() <= 2);
    // Least change: both move halfway, x stays.
    assert_eq!((pos("c1").x, pos("c2").x), (mm(0), mm(7)));
}

#[test]
fn a_previous_solution_is_the_start_so_solving_again_moves_nothing() {
    let d = design();
    let start = placements(&[("u1", at(10, 10)), ("c1", at(40, 30))]);
    let l = layout(vec![(reach(2), S)]);
    let first = solve(&d, &start, &l);
    let again = solve_layout(
        &d,
        &start,
        &l,
        &Footprints::default(),
        Some(&first.placements),
        &PlaceOptions::default(),
    );
    assert_eq!(again.placements, first.placements);
    assert_eq!(again.moved, first.moved);
}

#[test]
fn an_explicit_outline_keeps_moved_parts_inside() {
    let d = design();
    let start = placements(&[("u1", at(10, 10)), ("c1", at(40, 30))]);
    let mut l = layout(vec![(
        LayoutRule::Dist {
            a: PlaceAnchor::Center(p("u1")),
            b: PlaceAnchor::Center(p("c1")),
            axis: Some(PlaceAxis::X),
            bound: LengthBound::AtLeast(mm(5)),
        },
        S,
    )]);
    l.outline = Some((
        OutlineSpec::Rect {
            center: at(10, 10),
            width: mm(30),
            height: mm(20),
            radius: mm(1),
        },
        S,
    ));
    let out = solve(&d, &start, &l);
    assert!(out.solved, "{:?}", out.diagnostics);
    let boxes = super::part_boxes(&d, &out.placements, &Footprints::default());
    let c1 = boxes[0];
    assert!(
        c1.1.x.0 <= mm(25).0 + 1 && c1.1.y.0 <= mm(20).0 + 1,
        "c1 box {c1:?} outside"
    );
}

#[test]
fn outlines_from_statements() {
    let square = rounded_rect(at(0, 0), mm(10), mm(10), Nm::ZERO).expect("square");
    assert_eq!(square.outer, [at(-5, -5), at(5, -5), at(5, 5), at(-5, 5)]);
    let rounded = rounded_rect(at(0, 0), mm(10), mm(10), mm(2)).expect("rounded");
    assert_eq!(rounded.outer.len(), 4 * (super::CORNER_SEGMENTS as usize + 1));
    for q in &rounded.outer {
        let inside_corner = q.x.0.abs() > mm(3).0 && q.y.0.abs() > mm(3).0;
        if inside_corner {
            let r = dist(
                *q,
                Point2::new(Nm(mm(3).0 * q.x.0.signum()), Nm(mm(3).0 * q.y.0.signum())),
            );
            assert!((r - mm(2).0 as f64).abs() <= 1.0, "{q:?} off the arc: {r}");
        }
    }
    let fit = outline_polygon(
        &OutlineSpec::Fit {
            parts: Vec::new(),
            margin: mm(2),
            radius: Nm::ZERO,
        },
        &[(at(0, 0), at(4, 4)), (at(10, -3), at(12, 1))],
    )
    .expect("fit");
    assert_eq!(fit.outer, [at(-2, -5), at(14, -5), at(14, 6), at(-2, 6)]);
    assert!(
        outline_polygon(
            &OutlineSpec::Fit {
                parts: Vec::new(),
                margin: mm(2),
                radius: Nm::ZERO
            },
            &[]
        )
        .is_none()
    );
}

#[test]
fn a_block_named_by_a_rule_stays_with_a_warning_and_soft_terms_stay_quiet() {
    let d = design();
    let start = placements(&[("u1", at(10, 10)), ("c1", at(40, 30))]);
    let l = layout(vec![(
        LayoutRule::Dist {
            a: PlaceAnchor::Center(Path::root()),
            b: PlaceAnchor::Center(p("c1")),
            axis: None,
            bound: LengthBound::AtMost(mm(100)),
        },
        S,
    )]);
    let options = PlaceOptions {
        soft: vec![SoftTerm::Attract {
            a: PlaceAnchor::Center(p("u1")),
            b: PlaceAnchor::Center(p("c1")),
            weight: 1,
        }],
        ..PlaceOptions::default()
    };
    let out = solve_layout(&d, &start, &l, &Footprints::default(), None, &options);
    let found: Vec<&str> = out.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(
        found.contains(&codes::UNRESOLVED_ANCHOR.as_str())
            || found.contains(&codes::CONSTRAINT_TARGET.as_str()),
        "{found:?}"
    );
}

#[test]
fn moved_parts_stay_in_their_room_and_out_of_areas_without_parts() {
    use zap_model::{KeepoutSpec, RoomSpec, ZoneLayer, ZoneShape};
    let d = design();
    let start = held(placements(&[
        ("u1", at(10, 10)),
        ("c1", at(40, 30)),
        ("c2", at(0, 40)),
        ("c3", at(60, 0)),
    ]));
    let square = |x, y, size| ZoneShape::Rect {
        center: at(x, y),
        width: mm(size),
        height: mm(size),
    };
    let near = || layout(vec![(reach(12), span(10))]);
    let within = |q: Point2, x: i64, y: i64, size: i64| {
        (q.x.0 - x * 1_000_000).abs() < size * 500_000 && (q.y.0 - y * 1_000_000).abs() < size * 500_000
    };
    let place = |l: &BoardLayout| {
        let out = solve(&d, &start, l);
        assert!(out.solved, "{:?}", out.diagnostics);
        out.placements
            .world(&p("c1"))
            .unwrap()
            .frame
            .apply_point(Point2::ORIGIN)
            .unwrap()
    };
    let free = place(&near());
    let (x, y) = (free.x.0 / 1_000_000, free.y.0 / 1_000_000);
    let mut l = near();
    let keepout = |layer| KeepoutSpec {
        instance: Path::root(),
        shape: square(x, y, 6),
        layers: vec![layer],
        copper: false,
        vias: false,
        parts: true,
        span: span(20),
    };
    l.keepouts = vec![keepout(ZoneLayer::Bottom)];
    assert_eq!(place(&l), free, "the other side");
    l.keepouts = vec![keepout(ZoneLayer::Top)];
    assert!(!within(place(&l), x, y, 6));
    let mut l = near();
    l.rooms = vec![RoomSpec {
        subject: p("c1"),
        instance: Path::root(),
        shape: square(10, 19, 8),
        span: span(30),
    }];
    assert!(!within(free, 10, 19, 8));
    assert!(within(place(&l), 10, 19, 8));
    // The room of somebody else.
    l.rooms[0].subject = p("c2");
    l.rooms[0].shape = square(x, y, 6);
    assert!(!within(place(&l), x, y, 6));
}

/// The axes of a relation are those of the module that states it, however the module lies on the board.
#[test]
fn a_relation_of_a_turned_module_holds_in_its_frame() {
    use zap_geom::board::relation::Judge;
    let mut d = design();
    d.instantiate(p("m"), "Top", S).expect("a module");
    for name in ["m.c1", "m.c2"] {
        d.instantiate(p(name), "R", S).expect("a part");
    }
    let mut placed: BTreeMap<Path, Placed> = BTreeMap::new();
    let turned = Placed {
        rotation: Angle(90_000_000),
        ..Placed::at(at(50, 0), S)
    };
    placed.insert(p("m"), turned);
    placed.insert(p("m.c1"), Placed::at(at(0, 0), S));
    let rule = |axis, bound| LayoutConstraint {
        rule: LayoutRule::Dist {
            a: PlaceAnchor::Origin(p("m.c1")),
            b: PlaceAnchor::Origin(p("m.c2")),
            axis: Some(axis),
            bound: LengthBound::Equal(bound),
        },
        span: S,
        scope: p("m"),
    };
    let l = BoardLayout {
        constraints: vec![rule(PlaceAxis::X, mm(8)), rule(PlaceAxis::Y, mm(-3))],
        ..BoardLayout::default()
    };
    let fp = Footprints::default();
    let options = PlaceOptions {
        held: [p("m.c1")].into(),
        ..PlaceOptions::default()
    };
    let out = solve_layout(&d, &Placements::from_placed(&placed), &l, &fp, None, &options);
    assert!(out.solved, "{:?}", out.diagnostics);
    let judge = Judge::new(&d, &fp, &out.placements);
    for constraint in &l.constraints {
        let verdict = judge.judge(constraint).expect("both are placed");
        assert!(verdict.holds, "{}", verdict.said);
    }
    // To the right in the module is up on the board, and up in it is to the left.
    let there = out.placements.world(&p("m.c2")).expect("a place").frame;
    assert_eq!(there.apply_point(Point2::ORIGIN), Some(at(53, 8)));
}
