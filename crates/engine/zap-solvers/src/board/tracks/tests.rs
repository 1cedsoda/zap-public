use std::collections::BTreeMap;
use std::sync::Arc;

use crate::route::{GridRouter, Shape, segment_clearance_ok};
use zap_base::diag::Span;
use zap_base::num::{Angle, Nm, Point2, Vec2};
use zap_geom::layers::Stackup;
use zap_model::{
    BoardLayout, BundleSpec, ComponentDef, Design, NodePos, Path, PlaceAnchor, Placed, PortType, SpanMode,
    TrackLayer, TrackNode, TrackSpanSpec, TrackSpec,
};

use super::{DEFAULT_WIDTH, RoutedCopper, route_tracks, width_for_current};
use zap_geom::board::copper::{CopperGeometry, CopperItem, LaidBy, Via};
use zap_geom::board::{Board, Footprints, Placements, codes, resolve};

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn mm(v: f64) -> Nm {
    Nm(zap_base::num::round::round_f64_to_i64(v * 1e6).expect("mm"))
}

fn at(x: f64, y: f64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

/// Two-pin parts `r1`, `r2`, `r3`; `sig` joins `r1.a` and `r2.a`, `other` joins `r3.a` and `r3.b`,
/// `sig2` joins `r1.b` and `r2.b`.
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
        d.instantiate(p(name), "R", S).expect("part");
    }
    for (net, pins) in [
        ("sig", ["r1.a", "r2.a"]),
        ("sig2", ["r1.b", "r2.b"]),
        ("other", ["r3.a", "r3.b"]),
    ] {
        d.declare_net(p(net), PortType::Net, S).expect("net");
        for pin in pins {
            d.connect(p(net), p(pin), S).expect("connect");
        }
    }
    d
}

fn board(parts: &[(&str, Point2)]) -> Board {
    let mut board = Board::rectangle(mm(40.0), mm(20.0), Stackup::two_layer_fr4());
    let placed: BTreeMap<Path, Placed> = parts.iter().map(|(n, q)| (p(n), Placed::at(*q, S))).collect();
    board.placements = Placements::from_placed(&placed);
    board
}

/// The board position of the pad `pin` of `part` sits on.
fn pad(d: &Design, board: &Board, part: &str, pin: &str) -> Point2 {
    let fp = resolve(d, &p(part), &Footprints::default());
    let index = fp
        .pins
        .iter()
        .position(|q| q.as_ref() == Some(&p(&format!("{part}.{pin}"))))
        .expect("pad");
    let world = board.placements.world(&p(part)).expect("placed");
    world
        .frame
        .apply_point(fp.footprint.pads[index].center)
        .expect("point")
}

fn pad_node(pin: &str) -> TrackNode {
    let part = pin.split('.').next().expect("part");
    node(
        pin,
        NodePos::Pad {
            part: p(part),
            pin: p(pin),
        },
    )
}

fn node(name: &str, pos: NodePos) -> TrackNode {
    TrackNode {
        name: name.to_owned(),
        pos,
        grid: None,
        angle: None,
        width: None,
        via: None,
        via_size: None,
        via_style: None,
        span: S,
    }
}

fn track(name: &str, nodes: Vec<TrackNode>, mode: SpanMode) -> Arc<TrackSpec> {
    let spans = (1..nodes.len())
        .map(|_| TrackSpanSpec {
            mode: mode.clone(),
            width: None,
            span: S,
        })
        .collect();
    Arc::new(TrackSpec {
        path: p(name),
        instance: Path::root(),
        net: None,
        nodes,
        spans,
        width: None,
        profile: None,
        clearance: None,
        layer: TrackLayer::Top,
        cut: None,
        span: S,
    })
}

fn lay(d: &Design, board: &Board, tracks: Vec<Arc<TrackSpec>>, bundles: Vec<BundleSpec>) -> RoutedCopper {
    let layout = BoardLayout {
        tracks,
        bundles,
        ..BoardLayout::default()
    };
    route_tracks(d, board, &layout, &Footprints::default(), &GridRouter::default())
}

fn points(r: &RoutedCopper, k: usize) -> Vec<Point2> {
    match &r.copper[k].geometry {
        CopperGeometry::Track { points, .. } => points.clone(),
        CopperGeometry::Area(_) => panic!("an area"),
    }
}

#[test]
fn manual_track_attaches_to_pads_and_follows_a_moved_part() {
    let d = design();
    let t = || {
        track(
            "t",
            vec![
                pad_node("r1.a"),
                node("n1", NodePos::Fixed(at(10.0, 15.0))),
                pad_node("r2.a"),
            ],
            SpanMode::Manual(Vec::new()),
        )
    };
    let b1 = board(&[("r1", at(5.0, 5.0)), ("r2", at(20.0, 5.0))]);
    let r1 = lay(&d, &b1, vec![t()], Vec::new());
    assert!(r1.diagnostics.is_empty(), "{:?}", r1.diagnostics);
    assert_eq!(r1.copper.len(), 2);
    assert_eq!(points(&r1, 0), vec![pad(&d, &b1, "r1", "a"), at(10.0, 15.0)]);
    assert_eq!(r1.copper[0].net.as_deref(), Some("sig"));
    assert!(r1.tracks[0].complete);
    // `r1` moves: the attached end follows, the fixed node stays.
    let b2 = board(&[("r1", at(5.0, 9.0)), ("r2", at(20.0, 5.0))]);
    let r2 = lay(&d, &b2, vec![t()], Vec::new());
    assert_eq!(points(&r2, 0), vec![pad(&d, &b2, "r1", "a"), at(10.0, 15.0)]);
    assert_ne!(pad(&d, &b1, "r1", "a"), pad(&d, &b2, "r1", "a"));
}

#[test]
fn a_net_passes_through_junctions_whose_place_is_known_before_it() {
    let d = design();
    let b = board(&[("r1", at(5.0, 5.0)), ("r2", at(20.0, 5.0))]);
    let joint = |track: &str| {
        let pos = NodePos::Junction {
            track: p(track),
            node: "n1".to_owned(),
        };
        node("j", pos)
    };
    let manual = || SpanMode::Manual(Vec::new());
    // Each joins the next, and only the last has a pad: the first knows its place a round before its net.
    let tracks = vec![
        track(
            "t1",
            vec![node("n1", NodePos::Fixed(at(10.0, 18.0))), joint("t2")],
            manual(),
        ),
        track(
            "t2",
            vec![node("n1", NodePos::Fixed(at(10.0, 15.0))), joint("t3")],
            manual(),
        ),
        track(
            "t3",
            vec![node("n1", NodePos::Fixed(at(10.0, 12.0))), pad_node("r1.a")],
            manual(),
        ),
    ];
    let routed = lay(&d, &b, tracks, Vec::new());
    assert_eq!(routed.copper.len(), 3);
    assert!(
        routed.copper.iter().all(|c| c.net.as_deref() == Some("sig")),
        "{:?}",
        routed.copper
    );
}

#[test]
fn relative_node_moves_with_its_anchor() {
    let d = design();
    let t = track(
        "t",
        vec![
            pad_node("r1.a"),
            node(
                "n1",
                NodePos::Relative {
                    anchor: PlaceAnchor::Center(p("r1")),
                    offset: Vec2::new(mm(0.0), mm(3.0)),
                },
            ),
        ],
        SpanMode::Manual(Vec::new()),
    );
    for y in [5.0, 8.0] {
        let b = board(&[("r1", at(5.0, y)), ("r2", at(20.0, 5.0))]);
        let r = lay(&d, &b, vec![t.clone()], Vec::new());
        let last = *points(&r, 0).last().expect("point");
        let center = resolve(&d, &p("r1"), &Footprints::default())
            .footprint
            .courtyard_bounds()
            .center();
        let center = b
            .placements
            .world(&p("r1"))
            .expect("world")
            .frame
            .apply_point(center)
            .expect("c");
        assert_eq!(last, Point2::new(center.x, Nm(center.y.0 + mm(3.0).0)));
    }
}

#[test]
fn auto_span_walks_around_other_nets_and_is_deterministic() {
    let d = design();
    // `r3` (net `other`) sits right between the two pads of `sig`.
    let b = board(&[
        ("r1", at(5.0, 10.0)),
        ("r2", at(30.0, 10.0)),
        ("r3", at(17.5, 10.0)),
    ]);
    let a = pad(&d, &b, "r1", "a");
    let z = pad(&d, &b, "r2", "a");
    let mut b = b;
    b.placements.place(
        p("r3"),
        zap_geom::board::Placement::at(Point2::new(Nm((a.x.0 + z.x.0) / 2), a.y)),
    );
    let t = track("t", vec![pad_node("r1.a"), pad_node("r2.a")], SpanMode::Auto);
    let r = lay(&d, &b, vec![t.clone()], Vec::new());
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let route = points(&r, 0);
    assert_eq!(route.first(), Some(&pad(&d, &b, "r1", "a")));
    assert_eq!(route.last(), Some(&pad(&d, &b, "r2", "a")));
    assert!(route.len() > 2, "{route:?}");
    let netlist = d.netlist();
    let obstacles = super::pad_copper(&d, &b, &Footprints::default(), &netlist, Some(Nm::ZERO)).obstacles;
    for o in obstacles.iter().filter(|o| o.net.as_deref() == Some("other")) {
        // The links from the pad centres to the grid are not checked: they lie inside the own pads.
        assert!(
            segment_clearance_ok(
                &route[1..route.len() - 1],
                DEFAULT_WIDTH,
                super::DEFAULT_CLEARANCE,
                &o.shape,
                mm(0.02)
            ),
            "{route:?} too close to {o:?}"
        );
    }
    assert_eq!(lay(&d, &b, vec![t], Vec::new()), r);
}

#[test]
fn free_node_lands_on_the_route_and_changes_the_width() {
    let d = design();
    let b = board(&[("r1", at(5.0, 10.0)), ("r2", at(30.0, 10.0))]);
    let mut neck = node("neck", NodePos::Free);
    neck.width = Some(mm(0.5));
    let t = track(
        "t",
        vec![pad_node("r1.a"), neck, pad_node("r2.a")],
        SpanMode::Auto,
    );
    let r = lay(&d, &b, vec![t], Vec::new());
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    assert_eq!(r.copper.len(), 2);
    let widths: Vec<Nm> = r
        .copper
        .iter()
        .map(|c| match &c.geometry {
            CopperGeometry::Track { width, .. } => *width,
            CopperGeometry::Area(_) => Nm::ZERO,
        })
        .collect();
    assert_eq!(widths, vec![DEFAULT_WIDTH, mm(0.5)]);
    let mid = r.tracks[0].nodes[1].1.expect("placed");
    assert_eq!(points(&r, 0).last(), Some(&mid));
    assert_eq!(points(&r, 1).first(), Some(&mid));
}

#[test]
fn via_changes_the_layer() {
    let d = design();
    let b = board(&[("r1", at(5.0, 10.0)), ("r2", at(30.0, 10.0))]);
    let mut via = node("v1", NodePos::Fixed(at(15.0, 15.0)));
    via.via = Some(TrackLayer::Bottom);
    let mut back = node("v2", NodePos::Fixed(at(20.0, 15.0)));
    back.via = Some(TrackLayer::Top);
    let t = track(
        "t",
        vec![pad_node("r1.a"), via, back, pad_node("r2.a")],
        SpanMode::Manual(Vec::new()),
    );
    let r = lay(&d, &b, vec![t], Vec::new());
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let stack = Stackup::two_layer_fr4();
    let (top, bottom) = (stack.copper()[0], stack.copper()[1]);
    let layers: Vec<usize> = r.copper.iter().map(|c| c.layer).collect();
    assert_eq!(layers, vec![top, bottom, top]);
    assert_eq!(r.vias.len(), 2);
    assert_eq!(r.vias[0].at, at(15.0, 15.0));
    assert_eq!((r.vias[0].from, r.vias[0].to), (top.min(bottom), top.max(bottom)));
}

#[test]
fn bundle_members_run_parallel_at_their_pitch() {
    let d = design();
    let b = board(&[("r1", at(5.0, 10.0)), ("r2", at(30.0, 10.0))]);
    let t1 = track("dp", vec![pad_node("r1.a"), pad_node("r2.a")], SpanMode::Auto);
    let t2 = track("dn", vec![pad_node("r1.b"), pad_node("r2.b")], SpanMode::Auto);
    let bundle = BundleSpec {
        path: p("pair"),
        members: vec![p("dp"), p("dn")],
        spacing: mm(0.2),
        skew: None,
        span: S,
    };
    let r = lay(&d, &b, vec![t1, t2], vec![bundle]);
    assert!(
        r.diagnostics
            .iter()
            .all(|d| d.code == codes::ROUTE_PAIR_SKEW && d.severity == zap_base::diag::Severity::Info),
        "{:?}",
        r.diagnostics
    );
    assert_eq!(r.copper.len(), 2);
    assert!(r.tracks.iter().all(|t| t.complete));
    let (a, z) = (points(&r, 0), points(&r, 1));
    // The inner vertices (the offset centre line) keep width + spacing between the members.
    let pitch = DEFAULT_WIDTH.0 + mm(0.2).0;
    // A meander (if the legs to the pads made the lengths differ) only moves away from the partner.
    // Each member leaves its pad straight before it joins the other: two points at each end are its own.
    for (k, pa) in a[2..a.len() - 2].iter().enumerate() {
        let d2 = z[2..z.len() - 2]
            .windows(2)
            .map(|w| crate::route::dist_sq_point_segment(*pa, w[0], w[1]))
            .min()
            .expect("segments");
        let dist = zap_base::num::math::sqrt(d2 as f64);
        assert!(dist > pitch as f64 - 2_000.0, "{dist} vs {pitch}");
        if k == 0 || k + 5 == a.len() {
            assert!((dist - pitch as f64).abs() < 2_000.0, "{dist} vs {pitch}");
        }
    }
}

/// Both parts turned the same way give the members one order at both ends; turned against each other the ends lie
/// crosswise, and nothing is laid across anything.
#[test]
fn a_bundle_whose_ends_lie_crosswise_is_told_and_not_laid() {
    let d = design();
    let b = board(&[("r1", at(5.0, 10.0)), ("r2", at(30.0, 10.0))]);
    let route = |far: [f64; 2]| {
        let member = |name: &str, pin: &str, near: f64, far: f64| {
            let inner = |name: &str, x: f64, y: f64| node(name, NodePos::Fixed(at(x, y)));
            let nodes = vec![
                pad_node(&format!("r1.{pin}")),
                inner("n1", 9.0, near),
                inner("n2", 25.0, far),
                pad_node(&format!("r2.{pin}")),
            ];
            track(name, nodes, SpanMode::Auto)
        };
        let bundle = BundleSpec {
            path: p("pair"),
            members: vec![p("dp"), p("dn")],
            spacing: mm(0.2),
            skew: None,
            span: S,
        };
        let tracks = vec![member("dp", "a", 11.0, far[0]), member("dn", "b", 9.0, far[1])];
        lay(&d, &b, tracks, vec![bundle])
    };
    let crosswise = |r: &RoutedCopper| {
        r.diagnostics
            .iter()
            .filter(|d| d.message.contains("crosswise"))
            .count()
    };
    assert_eq!(crosswise(&route([11.0, 9.0])), 0);
    let crossed = route([9.0, 11.0]);
    assert_eq!(crosswise(&crossed), 1, "{:?}", crossed.diagnostics);
}

/// Between two pads of a bundle a part leaves open to which side it goes; the far end takes the one that keeps the
/// members from crossing. Two parts turned against each other leave no such side, and nothing is laid.
#[test]
fn a_bundle_between_the_pads_of_two_parts_never_crosses_itself() {
    let d = design();
    for (first, second) in [(0, 0), (90, 90), (90, 270), (0, 90), (0, 180), (270, 90)] {
        let mut b = Board::rectangle(mm(40.0), mm(20.0), Stackup::two_layer_fr4());
        let turned = |x: f64, degrees: i64| Placed {
            rotation: Angle(degrees * 1_000_000),
            ..Placed::at(at(x, 10.0), S)
        };
        let placed = BTreeMap::from([(p("r1"), turned(5.0, first)), (p("r2"), turned(30.0, second))]);
        b.placements = Placements::from_placed(&placed);
        let t1 = track("dp", vec![pad_node("r1.a"), pad_node("r2.a")], SpanMode::Auto);
        let t2 = track("dn", vec![pad_node("r1.b"), pad_node("r2.b")], SpanMode::Auto);
        let bundle = BundleSpec {
            path: p("pair"),
            members: vec![p("dp"), p("dn")],
            spacing: mm(0.2),
            skew: None,
            span: S,
        };
        let r = lay(&d, &b, vec![t1, t2], vec![bundle]);
        if first % 180 == 90 && first != second && second % 180 == 90 {
            assert!(
                r.copper.is_empty() && r.diagnostics[0].message.contains("crosswise"),
                "{:?}",
                r.diagnostics
            );
            continue;
        }
        assert_eq!(r.copper.len(), 2, "{first} {second}: {:?}", r.diagnostics);
        let (a, z) = (points(&r, 0), points(&r, 1));
        for w in z.windows(2) {
            let other = Shape::Segment {
                a: w[0],
                b: w[1],
                half_width: Nm(DEFAULT_WIDTH.0 / 2),
            };
            assert!(
                a.windows(2)
                    .all(|s| !other.segment_within(s[0], s[1], Nm(DEFAULT_WIDTH.0 / 2))),
                "{first} {second}: the members touch: {a:?} {z:?}"
            );
        }
    }
}

/// The lengths of a routed track's copper (its pieces).
fn copper_length(r: &RoutedCopper, net: &str) -> f64 {
    r.copper
        .iter()
        .filter(|c| c.net.as_deref() == Some(net))
        .map(|c| match &c.geometry {
            CopperGeometry::Track { points, .. } => super::length(points),
            CopperGeometry::Area(_) => 0.0,
        })
        .sum()
}

#[test]
fn a_pair_around_a_bend_is_length_matched_and_its_skew_reported() {
    let d = design();
    // The pair bends by 45° between the parts: the inner member is the shorter one before matching.
    let b = board(&[("r1", at(5.0, 5.0)), ("r2", at(30.0, 14.0))]);
    let t1 = track("dp", vec![pad_node("r1.a"), pad_node("r2.a")], SpanMode::Auto);
    let t2 = track("dn", vec![pad_node("r1.b"), pad_node("r2.b")], SpanMode::Auto);
    let bundle = BundleSpec {
        path: p("pair"),
        members: vec![p("dp"), p("dn")],
        spacing: mm(0.2),
        skew: None,
        span: S,
    };
    let r = lay(&d, &b, vec![t1, t2], vec![bundle]);
    assert_eq!(r.pairs.len(), 1, "{:?}", r.diagnostics);
    let pair = &r.pairs[0];
    assert!(pair.skew <= super::PAIR_SKEW_TOLERANCE, "{pair:?}");
    // The reported lengths are the copper's (no fan-out spans here).
    let (dp, dn) = (copper_length(&r, "sig"), copper_length(&r, "sig2"));
    assert!(
        (dp - pair.lengths[0].0 as f64).abs() < 1_000.0,
        "{dp} vs {pair:?}"
    );
    assert!(
        (dn - pair.lengths[1].0 as f64).abs() < 1_000.0,
        "{dn} vs {pair:?}"
    );
    assert!((dp - dn).abs() <= super::PAIR_SKEW_TOLERANCE.0 as f64);
    let info = r
        .diagnostics
        .iter()
        .find(|d| d.code == codes::ROUTE_PAIR_SKEW)
        .expect("the skew is reported");
    assert_eq!(info.severity, zap_base::diag::Severity::Info);
    // The members keep their gap between their legs to the pads (with the pads in line with the pair,
    // the legs at the far end pass each other): the meander keeps it too.
    let segs = |net: &str| -> Vec<(Point2, Point2)> {
        r.copper
            .iter()
            .filter(|c| c.net.as_deref() == Some(net))
            .flat_map(|c| match &c.geometry {
                CopperGeometry::Track { points, .. } => {
                    let segs: Vec<_> = points.windows(2).map(|w| (w[0], w[1])).collect();
                    segs[2..segs.len() - 2].to_vec()
                }
                CopperGeometry::Area(_) => Vec::new(),
            })
            .collect()
    };
    let (a, z) = (segs("sig"), segs("sig2"));
    for (p0, p1) in &a {
        for (q0, q1) in &z {
            let shape = Shape::Segment {
                a: *q0,
                b: *q1,
                half_width: Nm(DEFAULT_WIDTH.0 / 2),
            };
            assert!(
                segment_clearance_ok(&[*p0, *p1], DEFAULT_WIDTH, mm(0.19), &shape, mm(0.02)),
                "{p0:?}-{p1:?} too close to {q0:?}-{q1:?}"
            );
        }
    }
}

#[test]
fn the_meander_adds_exactly_the_missing_length_away_from_the_partner() {
    let a = vec![at(0.0, 0.0), at(1.0, 0.0), at(11.0, 0.0), at(12.0, 0.0)];
    let partner = vec![at(0.0, -0.4), at(12.0, -0.4)];
    let out = super::meander(&a, &partner, 1_500_000.0, mm(0.2), mm(0.2), |_, _| true).expect("room");
    let added = super::length(&out) - super::length(&a);
    assert!((added - 1_500_000.0).abs() < 10.0, "{added}");
    assert!(out.iter().all(|q| q.y.0 >= 0), "bumps go away from the partner");
    // Nothing fits on a segment too short for one bump, and a blocked bump gives up.
    assert!(super::meander(&a[..2], &partner, 1e5, mm(0.2), mm(0.2), |_, _| true).is_none());
    assert!(super::meander(&a, &partner, 1e5, mm(0.2), mm(0.2), |_, _| false).is_none());
}

#[test]
fn fan_out_puts_one_via_per_piece_or_joins_the_pad_beside() {
    use zap_model::{ZoneConnect, ZoneLayer, ZoneShape, ZoneSpec};
    let d = design();
    let zone = |layer| ZoneSpec {
        instance: Path::root(),
        net: p("sig"),
        layer,
        shape: ZoneShape::Outline,
        clearance: mm(0.3),
        connect: ZoneConnect::Solid,
        priority: 0,
        keep_islands: false,
        keepouts: Vec::new(),
        span: S,
    };
    let layout = BoardLayout {
        zones: vec![zone(ZoneLayer::Top), zone(ZoneLayer::Bottom)],
        ..BoardLayout::default()
    };
    let options = super::RouteOptions {
        fan_out: true,
        ..super::RouteOptions::default()
    };
    // The pour on the other side, whole.
    let pour = |x: f64| {
        let ring = [at(x, 0.0), at(40.0, 0.0), at(40.0, 20.0), at(x, 20.0)];
        zap_geom::poly::Shape::polygon(&ring).expect("an area")
    };
    let bottom = *Stackup::two_layer_fr4().copper().last().expect("copper");
    let apart = |pours| {
        vec![super::Apart {
            net: "sig".to_owned(),
            pads: vec![super::Terminal::parse("r1.a").expect("a pad")],
            pours,
        }]
    };
    let groups = apart(vec![(bottom, pour(0.0))]);
    // Far apart: a via next to `r1.a`, joined to it by a stub, clear of `r1.b`.
    let far = board(&[("r1", at(5.0, 10.0)), ("r2", at(30.0, 10.0))]);
    let r = super::fan_out(&d, &far, &layout, &Footprints::default(), &groups, &options);
    assert_eq!(r.vias.len(), 1, "{r:?}");
    let via = &r.vias[0];
    let center = pad(&d, &far, "r1", "a");
    let dist = zap_base::num::math::hypot((via.at.x.0 - center.x.0) as f64, (via.at.y.0 - center.y.0) as f64);
    assert!(dist < 1.5e6, "{dist}");
    assert_eq!(points(&r, 0), vec![center, via.at]);
    let other = pad(&d, &far, "r1", "b");
    let gap = zap_base::num::math::hypot((via.at.x.0 - other.x.0) as f64, (via.at.y.0 - other.y.0) as f64);
    assert!(gap > 0.5e6, "{gap}");
    // A pad of the net within reach: a stub to it and no via.
    let near = board(&[("r1", at(5.0, 10.0)), ("r2", at(5.0, 12.0))]);
    let r = super::fan_out(&d, &near, &layout, &Footprints::default(), &groups, &options);
    assert!(r.vias.is_empty(), "{r:?}");
    assert_eq!(r.copper.len(), 1);
    // The pour is cut off near the pad: a via there would land on nothing.
    let away = apart(vec![(bottom, pour(20.0))]);
    let r = super::fan_out(&d, &far, &layout, &Footprints::default(), &away, &options);
    assert!(r.vias.is_empty() && r.copper.is_empty(), "{r:?}");
    // One zone layer only: nothing to fan out to and no pad within reach.
    let single = BoardLayout {
        zones: vec![zone(ZoneLayer::Top)],
        ..BoardLayout::default()
    };
    let r = super::fan_out(&d, &far, &single, &Footprints::default(), &groups, &options);
    assert!(r.vias.is_empty() && r.copper.is_empty(), "{r:?}");
}

#[test]
fn unroutable_span_is_reported_and_stays_unrouted() {
    let d = design();
    let b = board(&[("r1", at(5.0, 10.0)), ("r2", at(30.0, 10.0))]);
    // A wall of copper of no net across the whole board, on both layers (an auto span may change layers).
    let mut b = b;
    for layer in Stackup::two_layer_fr4().copper() {
        b.copper.push(zap_geom::board::copper::CopperItem {
            by: Default::default(),
            layer,
            net: None,
            geometry: CopperGeometry::Track {
                points: vec![at(17.0, -1.0), at(17.0, 21.0)],
                width: mm(1.0),
            },
        });
    }
    let t = track("t", vec![pad_node("r1.a"), pad_node("r2.a")], SpanMode::Auto);
    let r = lay(&d, &b, vec![t], Vec::new());
    assert!(r.copper.is_empty());
    assert!(!r.tracks[0].complete);
    assert_eq!(r.diagnostics.len(), 1);
    assert_eq!(r.diagnostics[0].code, codes::ROUTE_UNROUTED);
}

#[test]
fn width_follows_the_current() {
    assert_eq!(width_for_current(0.1), Some(DEFAULT_WIDTH));
    assert_eq!(width_for_current(1.0), Some(mm(0.35)));
    assert_eq!(width_for_current(2.5), Some(mm(1.1)));
    assert_eq!(width_for_current(50.0), None);
}

#[test]
fn obstacle_shapes_contain_pads() {
    let d = design();
    let b = board(&[("r1", at(5.0, 10.0))]);
    let netlist = d.netlist();
    let super::Pads {
        by_pin: pads,
        obstacles,
        ..
    } = super::pad_copper(&d, &b, &Footprints::default(), &netlist, Some(Nm::ZERO));
    let a = pads.get(&p("r1.a")).expect("pad");
    assert!(
        obstacles
            .iter()
            .any(|o| matches!(&o.shape, Shape::Polygon(_)) && o.shape.within(a.center, Nm(1)))
    );
}

#[test]
fn route_between_proposes_vertices_from_pad_to_pad() {
    let d = design();
    let b = board(&[("r1", at(5.0, 10.0)), ("r2", at(30.0, 10.0))]);
    let route = super::route_between(
        &d,
        &b,
        &BoardLayout::default(),
        &Footprints::default(),
        (&p("r1.a"), &p("r2.a")),
        &TrackLayer::Top,
        None,
        &GridRouter::default(),
    )
    .expect("route");
    assert_eq!(route.first(), Some(&pad(&d, &b, "r1", "a")));
    assert_eq!(route.last(), Some(&pad(&d, &b, "r2", "a")));
}

fn autoroute(d: &Design, board: &Board, tracks: Vec<Arc<TrackSpec>>, nets: &[Option<&str>]) -> RoutedCopper {
    let layout = BoardLayout {
        tracks,
        autoroutes: nets
            .iter()
            .map(|n| zap_model::AutoRouteSpec::of(n.map(p), S))
            .collect(),
        ..BoardLayout::default()
    };
    route_tracks(d, board, &layout, &Footprints::default(), &GridRouter::default())
}

/// `board` with the routed copper on it.
fn with_copper(board: &Board, r: &RoutedCopper) -> Board {
    let mut b = board.clone();
    b.copper.extend(r.copper.iter().cloned());
    b.vias.extend(r.vias.iter().cloned());
    b
}

/// Without the statement each piece comes from, which is a position among the statements.
fn sorted_copper(r: &RoutedCopper) -> Vec<String> {
    let copper = r.copper.iter().map(|c| CopperItem {
        by: LaidBy::Hand,
        ..c.clone()
    });
    let mut v: Vec<String> = copper.map(|c| format!("{c:?}")).collect();
    let vias = r.vias.iter().map(|v| Via {
        by: LaidBy::Hand,
        ..v.clone()
    });
    v.extend(vias.map(|c| format!("{c:?}")));
    v.sort();
    v
}

#[test]
fn route_all_auto_joins_every_net() {
    let d = design();
    let b = board(&[
        ("r1", at(5.0, 10.0)),
        ("r2", at(30.0, 10.0)),
        ("r3", at(17.0, 10.0)),
    ]);
    let r = autoroute(&d, &b, Vec::new(), &[None]);
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let nets: std::collections::BTreeSet<_> = r.copper.iter().filter_map(|c| c.net.clone()).collect();
    assert_eq!(nets.len(), 3, "{nets:?}");
    assert!(
        zap_geom::board::zones::open_connections(&d, &with_copper(&b, &r), &Footprints::default()).is_empty()
    );
    // A named net alone.
    let r = autoroute(&d, &b, Vec::new(), &[Some("other")]);
    assert!(r.copper.iter().all(|c| c.net.as_deref() == Some("other")));
    assert!(!r.copper.is_empty());
}

#[test]
fn route_all_auto_skips_what_tracks_join_and_the_statement_order_does_not_matter() {
    let d = design();
    let b = board(&[
        ("r1", at(5.0, 10.0)),
        ("r2", at(30.0, 10.0)),
        ("r3", at(17.0, 10.0)),
    ]);
    let t1 = track("t1", vec![pad_node("r1.a"), pad_node("r2.a")], SpanMode::Auto);
    let t2 = track("t2", vec![pad_node("r1.b"), pad_node("r2.b")], SpanMode::Auto);
    let forward = autoroute(&d, &b, vec![t1.clone(), t2.clone()], &[None]);
    assert!(forward.diagnostics.is_empty(), "{:?}", forward.diagnostics);
    assert!(forward.tracks.iter().all(|t| t.complete));
    // `sig` and `sig2` come from the tracks only: one piece of copper each (plus the `other` link).
    let sig = forward
        .copper
        .iter()
        .filter(|c| c.net.as_deref() == Some("sig"))
        .count();
    let other = forward
        .copper
        .iter()
        .filter(|c| c.net.as_deref() == Some("other"))
        .count();
    assert!(sig >= 1 && other >= 1);
    let backward = autoroute(&d, &b, vec![t2, t1], &[None]);
    assert_eq!(sorted_copper(&forward), sorted_copper(&backward));
}

#[test]
fn an_auto_span_crosses_a_wall_on_one_layer_through_vias() {
    let d = design();
    let mut b = board(&[("r1", at(5.0, 10.0)), ("r2", at(30.0, 10.0))]);
    b.copper.push(zap_geom::board::copper::CopperItem {
        by: Default::default(),
        layer: Stackup::two_layer_fr4().copper()[0],
        net: None,
        geometry: CopperGeometry::Track {
            points: vec![at(17.0, -1.0), at(17.0, 21.0)],
            width: mm(1.0),
        },
    });
    let t = track("t", vec![pad_node("r1.a"), pad_node("r2.a")], SpanMode::Auto);
    let r = lay(&d, &b, vec![t], Vec::new());
    assert!(r.tracks[0].complete, "{:?}", r.diagnostics);
    assert_eq!(r.vias.len(), 2);
    let bottom = Stackup::two_layer_fr4().copper()[1];
    assert!(r.copper.iter().any(|c| c.layer == bottom));
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
}

#[test]
fn routes_stay_out_of_an_area_without_copper() {
    use zap_model::{KeepoutSpec, ZoneLayer, ZoneShape};
    let d = design();
    let b = board(&[("r1", at(5.0, 10.0)), ("r2", at(30.0, 10.0))]);
    let wall = |layers| BoardLayout {
        tracks: vec![track(
            "t",
            vec![pad_node("r1.a"), pad_node("r2.a")],
            SpanMode::Auto,
        )],
        keepouts: vec![KeepoutSpec {
            instance: Path::root(),
            shape: ZoneShape::Rect {
                center: at(17.0, 10.0),
                width: mm(2.0),
                height: mm(30.0),
            },
            layers,
            copper: true,
            vias: false,
            parts: false,
            span: S,
        }],
        ..BoardLayout::default()
    };
    let route =
        |layout: &BoardLayout| route_tracks(&d, &b, layout, &Footprints::default(), &GridRouter::default());
    let below = route(&wall(vec![ZoneLayer::Top]));
    assert!(below.tracks[0].complete, "{:?}", below.diagnostics);
    assert_eq!(below.vias.len(), 2, "under the area, on the other layer");
    let closed = route(&wall(vec![ZoneLayer::Top, ZoneLayer::Bottom]));
    assert!(!closed.tracks[0].complete);
    assert_eq!(closed.diagnostics[0].code, codes::ROUTE_UNROUTED);
}

/// Two holes too near each other break the drill, also where their copper is one net.
#[test]
fn a_via_keeps_its_hole_from_one_of_its_own_net() {
    let d = design();
    let mut bare = board(&[("r1", at(5.0, 10.0)), ("r2", at(30.0, 10.0))]);
    bare.copper.push(CopperItem {
        by: Default::default(),
        layer: Stackup::two_layer_fr4().copper()[0],
        net: None,
        geometry: CopperGeometry::Track {
            points: vec![at(17.0, -1.0), at(17.0, 21.0)],
            width: mm(1.0),
        },
    });
    let route = |b: &Board, hole_gap: Nm| {
        let layout = BoardLayout {
            tracks: vec![track(
                "t",
                vec![pad_node("r1.a"), pad_node("r2.a")],
                SpanMode::Auto,
            )],
            ..BoardLayout::default()
        };
        let rules = super::RouteRules {
            hole_gap,
            ..super::RouteRules::default()
        };
        super::route_tracks_with(
            &d,
            b,
            &layout,
            &Footprints::default(),
            &GridRouter::default(),
            &rules,
        )
    };
    let asked = mm(0.45);
    let first = route(&bare, asked);
    assert_eq!(first.vias.len(), 2, "{:?}", first.diagnostics);
    // A via of the same net a little beside the one the wire would take.
    let mut there = first.vias[0].clone();
    there.at.y.0 += mm(0.1).0;
    let mut b = bare.clone();
    b.vias.push(there.clone());
    let nearest = |r: &RoutedCopper| {
        assert!(r.tracks[0].complete, "{:?}", r.diagnostics);
        let gaps = r.vias.iter().filter(|v| v.at != there.at).map(|v| {
            let (dx, dy) = ((v.at.x.0 - there.at.x.0) as f64, (v.at.y.0 - there.at.y.0) as f64);
            dx.hypot(dy) - (v.drill.0 + there.drill.0) as f64 / 2.0
        });
        gaps.fold(f64::INFINITY, f64::min)
    };
    assert!(nearest(&route(&b, Nm::ZERO)) < asked.0 as f64, "the case is none");
    assert!(nearest(&route(&b, asked)) >= asked.0 as f64);
}
