//! Tracks, laid by the router and dragged by hand, against pads and holes as they are made: with arcs, not with the chords
//! that the router takes for them.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;
use std::sync::Arc;

use proptest::prelude::*;
use zap_base::diag::Span;
use zap_base::num::{Angle, Nm, Point2};
use zap_geom::board::copper::{CopperGeometry, CopperItem};
use zap_geom::board::zones::TOLERANCE;
use zap_geom::board::zones::closest::beside_tracks;
use zap_geom::board::{Board, Footprints, Placement, resolve};
use zap_geom::footprint::{Drill, PadKind, PadShape};
use zap_geom::layers::Stackup;
use zap_model::{AutoRouteSpec, BoardLayout, ComponentDef, Design, Path, PortType};
use zap_solvers::board::RouteRules;
use zap_solvers::board::spacing::Spacing;
use zap_solvers::board::tracks::{DEFAULT_CLEARANCE, DEFAULT_WIDTH, route_tracks_with};
use zap_solvers::route::GridRouter;
use zap_solvers::route::interactive::{Action, Head, Mode, Options, World, from_board};

const S: Span = Span::DETACHED;
const MM: i64 = 1_000_000;

fn p(text: &str) -> Path {
    Path::parse(text).unwrap()
}

fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

/// `left` and `right` are joined by two nets, and `post` with its two large round pads or holes stands between them.
fn design() -> Design {
    let mut d = Design::new();
    let part = ComponentDef::new("R").part();
    d.define_component(part.port("a", PortType::Net).port("b", PortType::Net))
        .unwrap();
    d.define_component(ComponentDef::new("Top")).unwrap();
    d.instantiate(Path::root(), "Top", S).unwrap();
    for name in ["left", "right", "post"] {
        d.instantiate(p(name), "R", S).unwrap();
    }
    for (net, pins) in [
        ("sig", ["left.a", "right.a"]),
        ("sig2", ["left.b", "right.b"]),
        ("other", ["post.a", "post.b"]),
    ] {
        d.declare_net(p(net), PortType::Net, S).unwrap();
        for pin in pins {
            d.connect(p(net), p(pin), S).unwrap();
        }
    }
    d
}

/// Where the parts stand and how they are turned; the size of the post's pads, how far they are apart, and whether they
/// are holes.
#[derive(Clone, Debug)]
struct Case {
    parts: Vec<(i64, i64, i64)>,
    size: (i64, i64),
    pitch: i64,
    holes: bool,
    /// Where the track is dragged to, and how.
    pointer: (i64, i64),
    mode: usize,
}

fn case() -> impl Strategy<Value = Case> {
    let part = |x: i64| (x - MM..x + MM, 4 * MM..10 * MM, 0..360_000_000_i64);
    (
        (part(3 * MM), part(17 * MM), part(10 * MM)),
        (600_000..3_200_000_i64, 600_000..3_200_000_i64, any::<bool>()),
        3_800_000..5_000_000_i64,
        any::<bool>(),
        (6 * MM..18 * MM, MM..13 * MM),
        0_usize..3,
    )
        .prop_map(|((l, r, m), (x, y, round), pitch, holes, pointer, mode)| Case {
            parts: vec![l, r, m],
            size: (x, if round { x } else { y }),
            pitch,
            holes,
            pointer,
            mode,
        })
}

fn laid_out(design: &Design, case: &Case) -> (Board, Footprints) {
    let mut board = Board::rectangle(Nm(20 * MM), Nm(14 * MM), Stackup::two_layer_fr4());
    for ((x, y, turn), name) in case.parts.iter().zip(["left", "right", "post"]) {
        board.place(p(name), Placement::at(pt(*x, *y)).rotated(Angle(*turn)));
    }
    let of = |name: &str| {
        let mut part = resolve(design, &p(name), &Footprints::default());
        let mut footprint = (*part.footprint).clone();
        for (pad, side) in footprint.pads.iter_mut().zip([-1, 1]) {
            pad.shape = PadShape::Oval;
            if name == "post" {
                pad.size = (Nm(case.size.0), Nm(case.size.1));
                pad.center = pt(side * case.pitch / 2, 0);
                if case.holes {
                    pad.kind = PadKind::Hole(Drill { size: pad.size });
                }
            }
        }
        part.footprint = Arc::new(footprint);
        (p(name), part)
    };
    let parts: BTreeMap<_, _> = ["left", "right", "post"].map(of).into_iter().collect();
    let footprints = Footprints {
        parts,
        ..Footprints::default()
    };
    (board, footprints)
}

/// By how many nanometers a track on `board` is nearer to something than it may be.
fn short(design: &Design, board: &Board, footprints: &Footprints) -> f64 {
    let gaps = beside_tracks(design, board, footprints)
        .into_iter()
        .map(|b| b.gap);
    DEFAULT_CLEARANCE.0 as f64 - gaps.fold(f64::INFINITY, f64::min)
}

fn routed(design: &Design, case: &Case, net: Option<Path>, rules: &RouteRules) -> (Board, Footprints) {
    let (mut board, footprints) = laid_out(design, case);
    let layout = BoardLayout {
        autoroutes: vec![AutoRouteSpec::of(net, S)],
        ..BoardLayout::default()
    };
    let routed = route_tracks_with(
        design,
        &board,
        &layout,
        &footprints,
        &GridRouter::default(),
        rules,
    );
    board.copper.extend(routed.copper);
    board.vias.extend(routed.vias);
    (board, footprints)
}

fn short_when_routed(case: &Case) -> f64 {
    let design = design();
    let (board, footprints) = routed(&design, case, None, &RouteRules::default());
    short(&design, &board, &footprints)
}

fn dragged(design: &Design, case: &Case, rules: &RouteRules) -> (Board, Footprints) {
    let (mut board, footprints) = laid_out(design, case);
    let layout = BoardLayout::default();
    let (parts, nets) = from_board(design, &board, &layout, &footprints, rules, |_| false);
    let spacing = Spacing::of(design, &layout, &nets, rules, None, &board);
    let left = resolve(design, &p("left"), &footprints);
    let from = left.footprint.pads[0].center;
    let from = board
        .placements
        .world(&p("left"))
        .unwrap()
        .frame
        .apply_point(from)
        .unwrap();
    let head = Head {
        key: 1,
        net: nets.number("sig"),
        layer: 0,
        width: DEFAULT_WIDTH,
        from,
        via: None,
    };
    let options = Options {
        mode: [Mode::Walkaround, Mode::Shove, Mode::Hug][case.mode],
        ..Options::default()
    };
    let (x, y) = case.pointer;
    let outcome = World::new(parts).drag(&spacing, &Action::Route(head), pt(x, y), &options);
    let layer = board.stackup.copper()[0];
    board.copper.extend(outcome.heads.iter().map(|line| CopperItem {
        layer,
        net: Some("sig".to_owned()),
        geometry: CopperGeometry::Track {
            points: line.path.iter().map(|v| v.at).collect(),
            width: line.width,
        },
        by: Default::default(),
    }));
    (board, footprints)
}

fn short_when_dragged(case: &Case) -> f64 {
    let design = design();
    let (board, footprints) = dragged(&design, case, &RouteRules::default());
    short(&design, &board, &footprints)
}

/// Tracks may come close to copper, and less close to holes without copper.
fn by_a_fab() -> RouteRules {
    RouteRules {
        clearance: Nm(100_000),
        bare_hole: Nm(350_000),
        ..RouteRules::default()
    }
}

/// By how many nanometers a track is nearer to a hole of the post than [`by_a_fab`] says; pads stand far from it.
fn short_of_holes(design: &Design, case: &Case, (board, footprints): &(Board, Footprints)) -> f64 {
    let post = board.placements.world(&p("post")).unwrap().frame;
    let limit = by_a_fab().bare_hole.0 as f64;
    let is_at_hole = |at: Point2| {
        [-1, 1].iter().any(|side| {
            let hole = post.apply_point(pt(side * case.pitch / 2, 0)).unwrap();
            let far = ((at.x.0 - hole.x.0) as f64).hypot((at.y.0 - hole.y.0) as f64);
            far <= case.size.0.max(case.size.1) as f64 / 2.0 + limit
        })
    };
    let gaps = beside_tracks(design, board, footprints).into_iter();
    let gaps = gaps.filter(|b| is_at_hole(b.at)).map(|b| b.gap);
    limit - gaps.fold(f64::INFINITY, f64::min)
}

/// Chords lie up to the tolerance within their arcs, and corners are rounded to whole nanometers.
const PASSES: f64 = TOLERANCE.0 as f64 + 10.0;

proptest! {
    #[test]
    fn a_routed_track_keeps_its_clearance(case in case()) {
        let short = short_when_routed(&case);
        prop_assert!(short < PASSES, "{short} nm too near");
    }

    #[test]
    fn a_dragged_track_keeps_its_clearance(case in case()) {
        let short = short_when_dragged(&case);
        prop_assert!(short < PASSES, "{short} nm too near");
    }
}

proptest! {
    #[test]
    fn tracks_keep_farther_from_holes_without_copper(case in case()) {
        let (case, design) = (Case { holes: true, ..case }, design());
        // One net alone: tracks beside each other would be nearer than the hole.
        let routed = routed(&design, &case, Some(p("sig")), &by_a_fab());
        for laid in [routed, dragged(&design, &case, &by_a_fab())] {
            let short = short_of_holes(&design, &case, &laid);
            prop_assert!(short < PASSES, "{short} nm too near");
        }
    }
}
/// The largest shortfalls of many boards, for whoever changes the outlines: `--run-ignored only --no-capture`.
#[test]
#[ignore = "a measurement"]
fn measured() {
    use proptest::strategy::ValueTree;
    use std::io::Write;
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let (mut routed, mut dragged) = (Vec::new(), Vec::new());
    for _ in 0..3_000 {
        let case = case().new_tree(&mut runner).unwrap().current();
        routed.push(short_when_routed(&case));
        dragged.push(short_when_dragged(&case));
    }
    for (name, mut all) in [("routed", routed), ("dragged", dragged)] {
        all.sort_by(f64::total_cmp);
        let over = |nm: f64| all.iter().filter(|s| **s > nm).count();
        let line = format!(
            "{name}: largest {:.0} nm, {} over 10 nm, {} over 5 µm, of {}\n",
            all.last().unwrap(),
            over(10.0),
            over(5_010.0),
            all.len()
        );
        std::io::stdout().write_all(line.as_bytes()).unwrap();
    }
}
