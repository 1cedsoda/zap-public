use std::sync::Arc;
use zap_base::diag::Span;
use zap_base::num::Angle;
use zap_model::{PlaceAnchor, SpanMode, Stretch, TrackLayer, TrackNode, TrackSpanSpec, ZoneShape};

use super::*;
use crate::layers::Stackup;

fn at(x: f64, y: f64) -> Point2 {
    Point2::new(nanometers(x * 1e6), nanometers(y * 1e6))
}

fn p(path: &str) -> Path {
    Path::parse(path).expect("a path")
}

fn laid(track: &str, span: usize, points: &[(f64, f64)]) -> CopperItem {
    CopperItem {
        layer: 0,
        net: Some(track.to_owned()),
        geometry: CopperGeometry::Track {
            points: points.iter().map(|(x, y)| at(*x, *y)).collect(),
            width: Nm(200_000),
        },
        by: LaidBy::Track {
            path: p(track),
            index: 0,
            span: Some(span),
        },
    }
}

/// A track with the nodes `0`, `1`, .. between its automatic spans.
fn spec(track: &str, spans: usize) -> TrackSpec {
    let node = |i: usize| TrackNode {
        name: i.to_string(),
        pos: NodePos::Free,
        grid: None,
        angle: None,
        width: None,
        via: None,
        via_size: None,
        via_style: None,
        span: Span::DETACHED,
    };
    let span = TrackSpanSpec {
        mode: SpanMode::Auto,
        width: None,
        span: Span::DETACHED,
    };
    TrackSpec {
        path: p(track),
        instance: Path::root(),
        net: None,
        nodes: (0..=spans).map(node).collect(),
        spans: vec![span; spans],
        width: None,
        profile: None,
        clearance: None,
        layer: TrackLayer::Top,
        cut: None,
        span: Span::DETACHED,
    }
}

struct Laid {
    design: Design,
    board: Board,
    layout: BoardLayout,
}

fn board(copper: Vec<CopperItem>) -> Laid {
    let mut board = Board::rectangle(Nm(100_000_000), Nm(100_000_000), Stackup::two_layer_fr4());
    let spans = |track: &str| {
        let of = copper.iter().filter(|c| c.net.as_deref() == Some(track));
        of.count()
    };
    let layout = BoardLayout {
        tracks: ["t", "u"].map(|name| Arc::new(spec(name, spans(name)))).into(),
        ..BoardLayout::default()
    };
    board.copper = copper;
    Laid {
        design: Design::new(),
        board,
        layout,
    }
}

impl Laid {
    fn judged(
        &self,
        rule: TrackRule,
        between: Option<(usize, usize)>,
        within: Option<ZoneShape>,
    ) -> Option<bool> {
        let relation = TrackRelation {
            rule,
            between: between.map(|(from, to)| Stretch {
                track: p("t"),
                from: from.to_string(),
                to: to.to_string(),
            }),
            within,
            span: Span::DETACHED,
            scope: Path::root(),
        };
        let footprints = Footprints::default();
        let judge = Judge::new(&self.design, &footprints, &self.board.placements);
        let judge = judge.on_board(&self.board, &self.layout);
        judge.judge_tracks(&relation).map(|v| v.holds)
    }

    fn holds(&self, rule: TrackRule) -> bool {
        self.judged(rule, None, None).expect("a verdict")
    }
}

fn curve(points: &[(f64, f64)]) -> Directed {
    Directed::Curve(points.iter().map(|(x, y)| at(*x, *y)).collect())
}

#[test]
fn directions_count_for_every_segment_or_for_a_stretch() {
    let b = board(vec![
        laid("t", 0, &[(0.0, 0.0), (5.0, 0.0)]),
        laid("t", 1, &[(5.0, 0.0), (5.0, 5.0)]),
        laid("u", 0, &[(0.0, 1.0), (4.0, 1.0)]),
    ]);
    let parallel = || TrackRule::Turned {
        track: p("t"),
        to: Directed::Track(p("u")),
        angle: Angle::ZERO,
    };
    assert!(!b.holds(parallel()));
    assert_eq!(b.judged(parallel(), Some((0, 1)), None), Some(true));
    let below = ZoneShape::Rect {
        center: at(2.0, 0.0),
        width: Nm(4_000_000),
        height: Nm(1_000_000),
    };
    assert_eq!(b.judged(parallel(), None, Some(below)), Some(true));
    let heading = |track: &str, degrees: i64| TrackRule::Heading {
        track: p(track),
        angle: Angle(degrees * 1_000_000),
    };
    assert!(b.holds(heading("u", 0)) && !b.holds(heading("u", 90)) && !b.holds(heading("t", 0)));
    assert_eq!(b.judged(heading("t", 90), Some((1, 2)), None), Some(true));
    let collinear = |y: f64| TrackRule::Collinear {
        track: p("u"),
        to: curve(&[(10.0, y), (20.0, y)]),
    };
    assert!(b.holds(collinear(1.0)) && !b.holds(collinear(1.1)));
}

#[test]
fn a_track_without_copper_has_no_verdict() {
    let b = board(vec![laid("t", 0, &[(0.0, 0.0), (5.0, 0.0)])]);
    let rules = [
        TrackRule::Straight(p("u")),
        TrackRule::NoCross { a: p("t"), b: p("u") },
        TrackRule::Follow {
            track: p("t"),
            other: p("u"),
            offset: Nm(1_000_000),
        },
    ];
    for rule in rules {
        assert_eq!(b.judged(rule, None, None), None);
    }
}

#[test]
fn a_node_lies_where_the_copper_of_its_span_starts() {
    // The router lays spans in an order of its own.
    let b = board(vec![
        laid("t", 1, &[(5.0, 0.0), (5.0, 5.0)]),
        laid("t", 0, &[(0.0, 0.0), (5.0, 0.0)]),
    ]);
    let node = |i| node_at(&b.board, &b.layout.tracks[0], i);
    assert_eq!(
        [node(0), node(1), node(2)],
        [at(0.0, 0.0), at(5.0, 0.0), at(5.0, 5.0)].map(Some)
    );
    let on = |y: f64| TrackRule::OnTrack {
        point: PlaceAnchor::Item {
            of: Path::root(),
            track: p("t"),
            name: "1".to_owned(),
        },
        track: p(if y > 0.0 { "u" } else { "t" }),
        middle: false,
    };
    assert!(b.holds(on(0.0)));
    let middle = TrackRule::OnTrack {
        point: PlaceAnchor::Item {
            of: Path::root(),
            track: p("t"),
            name: "1".to_owned(),
        },
        track: p("t"),
        middle: true,
    };
    assert!(b.holds(middle));
}

#[test]
fn a_straight_stretch_has_no_corner() {
    let b = board(vec![
        laid("t", 0, &[(0.0, 0.0), (2.0, 0.0), (5.0, 0.0)]),
        laid("t", 1, &[(5.0, 0.0), (8.0, 3.0)]),
    ]);
    let straight = || TrackRule::Straight(p("t"));
    assert!(!b.holds(straight()));
    assert_eq!(b.judged(straight(), Some((0, 1)), None), Some(true));
}

/// The chords of an arc about the origin, from the x axis.
fn arc(radius: f64, degrees: f64, chords: i32) -> Vec<(f64, f64)> {
    let point = |i: i32| {
        let angle = (degrees * f64::from(i) / f64::from(chords)).to_radians();
        (radius * cos(angle), radius * sin(angle))
    };
    (0..=chords).map(point).collect()
}

#[test]
fn an_arc_has_its_radius_and_a_corner_has_none() {
    let mut round = arc(3.0, 90.0, 40);
    round.insert(0, (3.0, -5.0));
    round.push((-5.0, 3.0));
    let b = board(vec![
        laid("t", 0, &round),
        laid("u", 0, &[(20.0, 0.0), (25.0, 0.0), (25.0, 5.0)]),
    ]);
    let bend = |track: &str, min: i64| TrackRule::BendRadius {
        track: p(track),
        min: Nm(min),
    };
    assert!(b.holds(bend("t", 3_000_000)));
    assert!(!b.holds(bend("t", 3_200_000)));
    assert!(!b.holds(bend("u", 100_000)));
}

#[test]
fn a_track_follows_another_at_its_offset_also_around_a_corner() {
    let b = board(vec![
        laid("t", 0, &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]),
        laid("u", 0, &[(0.0, 1.0), (9.0, 1.0), (9.0, 10.0)]),
    ]);
    let follow = |offset: i64| TrackRule::Follow {
        track: p("t"),
        other: p("u"),
        offset: Nm(offset),
    };
    assert!(b.holds(follow(1_000_000)));
    assert!(!b.holds(follow(1_100_000)));
    let b = board(vec![
        laid("t", 0, &[(0.0, 0.0), (10.0, 0.0)]),
        laid("u", 0, &[(0.0, 1.0), (4.0, 1.0)]),
    ]);
    assert!(!b.holds(follow(1_000_000)));
}

#[test]
fn tracks_cross_through_a_segment_or_a_corner_but_not_where_one_ends() {
    let cross = |u: &[(f64, f64)]| {
        let b = board(vec![
            laid("t", 0, &[(0.0, 0.0), (5.0, 0.0), (10.0, 0.0)]),
            laid("u", 0, u),
        ]);
        !b.holds(TrackRule::NoCross { a: p("t"), b: p("u") })
    };
    assert!(cross(&[(3.0, -2.0), (3.0, 2.0)]));
    assert!(cross(&[(4.0, -2.0), (5.0, 0.0), (6.0, 2.0)]));
    assert!(!cross(&[(4.0, 2.0), (5.0, 0.0), (6.0, 2.0)]), "it touches");
    assert!(!cross(&[(3.0, 0.0), (3.0, 2.0)]), "a junction");
    assert!(!cross(&[(3.0, 1.0), (8.0, 1.0)]));
}

#[test]
fn lengths_have_a_ratio_and_a_tangent_only_touches() {
    let b = board(vec![
        laid("t", 0, &[(0.0, 0.0), (10.0, 0.0)]),
        laid("u", 0, &[(0.0, 5.0), (5.0, 5.0)]),
    ]);
    let ratio = |of: (i64, i64)| TrackRule::Ratio {
        a: Directed::Track(p("t")),
        b: Directed::Track(p("u")),
        of,
    };
    assert!(b.holds(ratio((2_000_000, 2_000_000))) && b.holds(ratio((1_500_000, 2_500_000))));
    assert!(!b.holds(ratio((1_000_000, 1_000_000))));
    let circle = |y: f64| {
        let points: Vec<_> = arc(2.0, 360.0, 128)
            .into_iter()
            .map(|(a, b)| (5.0 + a, y + b))
            .collect();
        TrackRule::Tangent {
            track: p("t"),
            to: curve(&points),
        }
    };
    assert!(b.holds(circle(2.0)));
    assert!(!b.holds(circle(1.5)) && !b.holds(circle(2.5)));
}
