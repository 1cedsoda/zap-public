use zap_base::diag::Span;
use zap_base::num::{Interval, Point2};
use zap_geom::board::affinity::{evaluate, label};
use zap_geom::board::{Board, Footprints, Placement};
use zap_geom::layers::Stackup;
use zap_model::{AffinityEnd, AffinityKind, ComponentDef, Design, Path, PortType, Purpose};

use super::*;
use crate::board::build_scene_with;

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

/// How many rings and how many dashes.
fn drawn_as<'a>(items: impl IntoIterator<Item = &'a Item>) -> (usize, usize) {
    let is_ring = |i: &&'a Item| matches!(i.shape, crate::Shape::Circle(_));
    let (rings, dashes): (Vec<_>, Vec<_>) = items.into_iter().partition(is_ring);
    (rings.len(), dashes.len())
}
fn design() -> Design {
    let mut d = Design::new();
    d.define_component(
        ComponentDef::new("C")
            .part()
            .port("a", PortType::Net)
            .port("b", PortType::Net),
    )
    .expect("C");
    d.define_component(ComponentDef::new("Top")).expect("Top");
    d.instantiate(Path::root(), "Top", S).expect("top");
    for name in ["c1", "u1"] {
        d.instantiate(p(name), "C", S).expect("part");
    }
    d
}

fn decoupling(bound_mm: f64) -> Vec<Affinity> {
    vec![
        Affinity {
            kind: AffinityKind::Distance {
                a: AffinityEnd::Part(p("c1")),
                b: AffinityEnd::Pins(vec![p("u1.a")]),
            },
            bound: Some(Interval::at_most(bound_mm * 1e-3)),
            prefer: None,
            span: S,
            scope: Path::root(),
            purpose: Some(0),
        },
        Affinity {
            kind: AffinityKind::Loop {
                pins: vec![p("c1.a"), p("u1.a"), p("u1.b"), p("c1.b")],
            },
            bound: None,
            prefer: None,
            span: S,
            scope: Path::root(),
            purpose: Some(0),
        },
    ]
}

fn purposes() -> Vec<Purpose> {
    vec![Purpose {
        part: p("c1"),
        meaning: "Decoupling".into(),
        args: vec![p("u1.a")],
        span: S,
        scope: Path::root(),
    }]
}

#[test]
fn affinity_lines_are_drawn_coloured_and_labelled() {
    let d = design();
    let fp = Footprints::default();
    let mut board = Board::rectangle(mm(40), mm(20), Stackup::two_layer_fr4());
    board.place(p("u1"), Placement::at(Point2::new(mm(0), mm(0))));
    board.place(p("c1"), Placement::at(Point2::new(mm(5), mm(0))));
    let affinities = decoupling(20.0);
    let status = evaluate(&d, &affinities, &board.placements, &fp);
    let mut view = build_scene_with(&d, &board, &fp);
    draw(&mut view, &affinities, &status);
    let layer = view.scene.layers.get(&AFFINITY_LAYER).expect("layer");
    let rings = layer
        .items
        .iter()
        .filter(|i| matches!(i.shape, crate::Shape::Circle(_)));
    assert_eq!(rings.count(), 2, "one at each end of the line, none on the loop");
    assert!(view.pick(Pick::Affinity(0).id()).is_some());
    let text = label(&affinities[0], &purposes(), &status[0]);
    assert!(text.starts_with("c1: decoupling of u1.a, "), "{text}");
    assert!(
        text.ends_with("mm (good)") || text.ends_with("mm (fair)"),
        "{text}"
    );
}

/// Parts that shall keep apart have a line only while they do not, and a group has its hull.
#[test]
fn a_line_between_what_is_too_close_and_the_hull_of_a_group() {
    let d = design();
    let fp = Footprints::default();
    let relation = |kind, bound: Interval| Affinity {
        kind,
        bound: Some(bound),
        prefer: None,
        span: S,
        scope: Path::root(),
        purpose: None,
    };
    let ends = || AffinityKind::Distance {
        a: AffinityEnd::Part(p("c1")),
        b: AffinityEnd::Part(p("u1")),
    };
    let affinities = [
        relation(ends(), Interval::at_least(10e-3)),
        relation(
            AffinityKind::Hull {
                of: vec![p("c1"), p("u1")],
            },
            Interval::at_most(1.0),
        ),
    ];
    let drawn = |x: i64| {
        let mut board = Board::rectangle(mm(60), mm(20), Stackup::two_layer_fr4());
        board.place(p("u1"), Placement::at(Point2::new(mm(0), mm(0))));
        board.place(p("c1"), Placement::at(Point2::new(mm(x), mm(0))));
        let status = evaluate(&d, &affinities, &board.placements, &fp);
        let mut view = build_scene_with(&d, &board, &fp);
        draw(&mut view, &affinities, &status);
        let layer = view.scene.layers.get(&AFFINITY_LAYER).expect("layer").clone();
        (
            layer.items.into_iter().collect::<Vec<_>>(),
            label(&affinities[0], &[], &status[0]),
        )
    };
    let (near, text) = drawn(5);
    let (rings, dashes) = drawn_as(&near);
    assert!(
        rings == 2 && dashes > 2,
        "a line with its rings, and the hull: {rings}, {dashes}"
    );
    assert_eq!(near[0].style.color, Some(score_color(0.0)));
    assert!(
        text.starts_with("apart(c1, u1): ") && text.ends_with("(too close)"),
        "{text}"
    );
    let (far, _) = drawn(25);
    let (rings, dashes) = drawn_as(&far);
    assert!(
        rings == 0 && dashes > 1,
        "only the hull is left: {rings}, {dashes}"
    );
}

/// Dash, gap, dash: a line that is whole is one of the ratsnest.
#[test]
fn a_line_is_cut_into_dashes_from_end_to_end() {
    let (a, b) = (Point2::new(mm(0), mm(0)), Point2::new(mm(6), mm(0)));
    let line = dashes(&[a, b], false);
    assert_eq!((line[0][0], line[line.len() - 1][1]), (a, b));
    assert!(line.windows(2).all(|w| w[0][1].x < w[1][0].x), "{line:?}");
    assert!(line.iter().all(|d| d[1].x.0 - d[0].x.0 <= 2 * DASH.0));
    // Shorter than one dash and a gap: whole. A closed one comes back to its start.
    assert_eq!(dashes(&[a, Point2::new(Nm(100_000), mm(0))], false).len(), 1);
    let ring = dashes(&[a, b, Point2::new(mm(3), mm(4))], true);
    assert_eq!(ring[ring.len() - 1][1], a);
}
