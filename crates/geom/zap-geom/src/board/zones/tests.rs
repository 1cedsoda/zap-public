use crate::layers::Stackup;
use crate::poly::Shape;
use proptest::prelude::*;
use zap_base::diag::{FileId, Span};
use zap_base::num::{Nm, Point2};
use zap_model::{
    ComponentDef, Design, Path, PortType, ZONE_THERMAL, ZoneConnect, ZoneLayer, ZoneShape, ZoneSpec,
};

use crate::board::copper::{CopperGeometry, CopperItem};
use crate::board::{Board, Footprints, Placement};

use super::{PourCache, TOLERANCE, ZONE_MIN_WIDTH, pad_copper, pour, pour_cached};
use crate::board::joins::copper_joins;
use crate::board::relation::Judge;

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

fn area(item: &CopperItem) -> &Shape {
    match &item.geometry {
        CopperGeometry::Area(shape) => shape,
        CopperGeometry::Track { .. } => panic!("a zone is an area"),
    }
}

fn pad(board: &Board, pin: &str) -> Shape {
    pad_copper(&design(), board, &Footprints::default())
        .into_iter()
        .find(|c| c.pin.as_ref() == Some(&p(pin)))
        .expect("pad")
        .shape
}

/// `|p − segment(a, b)|² ≥ c²`, decided exactly in integers.
fn at_least(p: Point2, a: Point2, b: Point2, c: i128) -> bool {
    let (px, py) = (i128::from(p.x.0), i128::from(p.y.0));
    let (ax, ay) = (i128::from(a.x.0), i128::from(a.y.0));
    let (bx, by) = (i128::from(b.x.0), i128::from(b.y.0));
    let (dx, dy) = (bx - ax, by - ay);
    let (wx, wy) = (px - ax, py - ay);
    let dd = dx * dx + dy * dy;
    let t = wx * dx + wy * dy;
    if dd == 0 || t <= 0 {
        return wx * wx + wy * wy >= c * c;
    }
    if t >= dd {
        let (vx, vy) = (px - bx, py - by);
        return vx * vx + vy * vy >= c * c;
    }
    let cross = wx * dy - wy * dx;
    cross * cross >= c * c * dd
}

fn rings(shape: &Shape) -> Vec<Vec<Point2>> {
    shape.rings().map(|c| c.points().to_vec()).collect()
}

/// Every vertex of one shape against every edge of the other (polygons: the closest points of two
/// disjoint polygons include a vertex of one of them), and no overlap.
fn gap_at_least(a: &Shape, b: &Shape, c: i64) -> bool {
    let c = i128::from(c);
    let (ra, rb) = (rings(a), rings(b));
    let check = |from: &[Vec<Point2>], to: &[Vec<Point2>]| {
        from.iter().flatten().all(|&v| {
            to.iter()
                .all(|ring| (0..ring.len()).all(|i| at_least(v, ring[i], ring[(i + 1) % ring.len()], c)))
        })
    };
    !a.overlaps(b) && check(&ra, &rb) && check(&rb, &ra)
}

#[test]
fn the_pour_keeps_the_exact_clearance_to_other_nets_and_the_edge() {
    let (d, b) = (design(), board());
    let poured = pour(
        &[zone("gnd", ZoneShape::Outline)],
        &d,
        &b,
        &Footprints::default(),
        &[],
        &[],
    );
    assert!(poured.diagnostics.is_empty(), "{:?}", poured.diagnostics);
    assert_eq!(poured.copper.len(), 1);
    let gnd = area(&poured.copper[0]);
    assert_eq!(poured.copper[0].net.as_deref(), Some("gnd"));
    for pin in ["r1.b", "r2.b", "r3.b"] {
        assert!(gap_at_least(&pad(&b, pin), gnd, 300_000), "{pin}");
    }
    // The edge: every vertex of the fill at least the clearance inside the outline's edges.
    let outline = Shape::polygon(&b.outline.outer).expect("outline");
    assert!(gap_at_least(&outline.difference(gnd), gnd, 0));
    for ring in rings(gnd) {
        for v in ring {
            let o = &b.outline.outer;
            assert!((0..o.len()).all(|i| at_least(v, o[i], o[(i + 1) % o.len()], 300_000)));
        }
    }
}

#[test]
fn same_net_pads_get_four_spokes_across_the_gap() {
    let (d, b) = (design(), board());
    let poured = pour(
        &[zone("gnd", ZoneShape::Outline)],
        &d,
        &b,
        &Footprints::default(),
        &[],
        &[],
    );
    let gnd = area(&poured.copper[0]);
    let a = pad(&b, "r1.a");
    let bbox = a.bbox().expect("bbox");
    let center = pt(
        (bbox.min.x.0 + bbox.max.x.0) / 2,
        (bbox.min.y.0 + bbox.max.y.0) / 2,
    );
    // The gap ring around the pad holds copper only where the spokes cross it.
    let ring = a
        .offset(Nm(250_000), crate::poly::Join::Round, Nm(1_000))
        .expect("ring")
        .difference(&a);
    let bridges = ring.intersection(gnd);
    assert!(!bridges.is_empty());
    // Spokes are 0.3 mm wide: in the ring each bridge is at most 0.3 mm across one axis.
    for piece in bridges.polygons() {
        let r = Shape::from_polygon(piece.clone()).bbox().expect("bbox");
        let (w, h) = (r.max.x.0 - r.min.x.0, r.max.y.0 - r.min.y.0);
        assert!(w.min(h) <= 300_000 + 10_000, "{w} x {h}");
    }
    // Corners of the ring stay clear; the spoke on the axis carries copper.
    assert!(!gnd.contains(pt(bbox.max.x.0 + 125_000, bbox.max.y.0 + 100_000)));
    assert!(gnd.contains(pt(bbox.max.x.0 + 125_000, center.y.0)));
    // `solid` covers the pad instead.
    let mut solid = zone("gnd", ZoneShape::Outline);
    solid.connect = ZoneConnect::Solid;
    let poured = pour(&[solid], &d, &b, &Footprints::default(), &[], &[]);
    let gnd = area(&poured.copper[0]);
    assert!(gnd.contains(center));
    assert!(a.difference(gnd).is_empty());
}

#[test]
fn islands_without_a_same_net_pad_are_removed_unless_kept() {
    let (d, b) = (design(), board());
    // A `sig` track across the board between r2 and r3; r3.a is on `gnd`, so both sides stay. Put
    // another wall right of r3 so the strip at the right edge reaches no `gnd` copper.
    let wall = |x: i64| CopperItem {
        by: Default::default(),
        layer: top(),
        net: Some("sig".into()),
        geometry: CopperGeometry::Track {
            points: vec![pt(x, -MM), pt(x, 21 * MM)],
            width: Nm(500_000),
        },
    };
    let walls = [wall(24 * MM), wall(36 * MM)];
    let poured = pour(
        &[zone("gnd", ZoneShape::Outline)],
        &d,
        &b,
        &Footprints::default(),
        &walls,
        &[],
    );
    let gnd = area(&poured.copper[0]);
    assert!(gnd.contains(pt(2 * MM, 2 * MM)));
    assert!(gnd.contains(pt(30 * MM, 2 * MM)));
    assert!(!gnd.contains(pt(38 * MM, 2 * MM)));
    let mut keep = zone("gnd", ZoneShape::Outline);
    keep.keep_islands = true;
    let poured = pour(&[keep], &d, &b, &Footprints::default(), &walls, &[]);
    assert!(area(&poured.copper[0]).contains(pt(38 * MM, 2 * MM)));
}

#[test]
fn pouring_is_deterministic() {
    let (d, b) = (design(), board());
    let track = |x: i64, net: &str| CopperItem {
        by: Default::default(),
        layer: top(),
        net: Some(net.into()),
        geometry: CopperGeometry::Track {
            points: vec![pt(x, 2 * MM), pt(x + 3 * MM, 18 * MM)],
            width: Nm(250_000),
        },
    };
    let obstacles = [track(4 * MM, "sig"), track(20 * MM, "gnd"), track(26 * MM, "sig")];
    let zones = [zone("gnd", ZoneShape::Outline)];
    let a = pour(&zones, &d, &b, &Footprints::default(), &obstacles, &[]);
    let reversed: Vec<CopperItem> = obstacles.iter().rev().cloned().collect();
    let again = pour(&zones, &d, &b, &Footprints::default(), &reversed, &[]);
    assert_eq!(a, again);
}

#[test]
fn the_higher_priority_zone_wins_where_zones_overlap() {
    let (d, b) = (design(), board());
    let left = ZoneShape::Rect {
        center: pt(12 * MM, 10 * MM),
        width: Nm(20 * MM),
        height: Nm(16 * MM),
    };
    let right = ZoneShape::Rect {
        center: pt(22 * MM, 10 * MM),
        width: Nm(20 * MM),
        height: Nm(16 * MM),
    };
    let overlap = pt(17 * MM, 3 * MM);
    for (gnd_priority, sig_priority) in [(1, 0), (0, 1)] {
        let mut g = zone("gnd", left.clone());
        g.priority = gnd_priority;
        let mut s = zone("sig", right.clone());
        s.priority = sig_priority;
        // `sig` reaches no pad of its own outside `gnd`: keep it whole.
        s.keep_islands = true;
        let poured = pour(&[g, s], &d, &b, &Footprints::default(), &[], &[]);
        assert_eq!(poured.copper.len(), 2, "{:?}", poured.diagnostics);
        let by = |net: &str| {
            poured
                .copper
                .iter()
                .find(|c| c.net.as_deref() == Some(net))
                .map(area)
                .expect("zone")
        };
        let (gnd, sig) = (by("gnd"), by("sig"));
        assert!(gap_at_least(gnd, sig, 300_000));
        let winner = if gnd_priority > sig_priority { gnd } else { sig };
        assert!(winner.contains(overlap));
        // The first poured zone is listed first.
        assert_eq!(area(&poured.copper[0]), winner);
    }
}
#[test]
fn copper_joins_pads_of_a_net() {
    let (d, mut b) = (design(), board());
    let poured = pour(
        &[zone("gnd", ZoneShape::Outline)],
        &d,
        &b,
        &Footprints::default(),
        &[],
        &[],
    );
    b.copper = poured.copper;
    let joins = copper_joins(&d, &b, &Footprints::default());
    let t = |text: &str| crate::board::joins::Terminal::parse(text).unwrap();
    assert_eq!(joins, vec![(t("r1.a"), t("r2.a")), (t("r1.a"), t("r3.a"))]);
    // A track from pad to pad joins them as well.
    let r1b = pad(&b, "r1.b").bbox().expect("bbox");
    let r2b = pad(&b, "r2.b").bbox().expect("bbox");
    let mid = |r: &crate::poly::Rect| pt((r.min.x.0 + r.max.x.0) / 2, (r.min.y.0 + r.max.y.0) / 2);
    b.copper = vec![CopperItem {
        by: Default::default(),
        layer: top(),
        net: Some("sig".into()),
        geometry: CopperGeometry::Track {
            points: vec![
                mid(&r1b),
                pt(mid(&r1b).x.0, 2 * MM),
                pt(mid(&r2b).x.0, 2 * MM),
                mid(&r2b),
            ],
            width: Nm(250_000),
        },
    }];
    let joins = copper_joins(&d, &b, &Footprints::default());
    assert_eq!(joins, vec![(t("r1.b"), t("r2.b"))]);
}

#[test]
fn a_zone_with_a_hole_lies_in_the_frame_of_its_module() {
    let square = |mm: i64| {
        let r = mm * MM;
        vec![pt(-r, -r), pt(r, -r), pt(r, r), pt(-r, r)]
    };
    let moved = |c: Vec<Point2>| -> Vec<Point2> {
        c.into_iter()
            .map(|p| Point2::new(Nm(-p.x.0 + 10_000_000), Nm(p.y.0 + 5_000_000)))
            .collect()
    };
    let zone = ZoneSpec {
        instance: p("cell"),
        ..zone("Main.gnd", ZoneShape::Contours(vec![square(3), square(1)]))
    };
    let mut placed = zap_model::Placed::at(pt(10 * MM, 5 * MM), S);
    placed.mirror = Some(zap_model::PlaceAxis::Y);
    let placements = crate::board::Placements::from_placed([(&p("cell"), &placed)]);
    let (design, footprints) = (Design::default(), Footprints::default());
    let judge = Judge::new(&design, &footprints, &placements);
    let contours = super::zone_contours(&zone, &judge).expect("a stated shape");
    assert_eq!(contours, vec![moved(square(3)), moved(square(1))]);
    // 6 mm by 6 mm without 2 mm by 2 mm, twice the area in square nanometers.
    let area = Shape::from_contours(&contours).expect("a shape").double_area();
    assert_eq!(area, 2 * 32_000_000_000_000);
}

#[test]
fn a_zone_reaches_up_to_an_area_without_copper() {
    let rect = |x, w| ZoneShape::Rect {
        center: pt(x * MM, 10 * MM),
        width: Nm(w * MM),
        height: Nm(4 * MM),
    };
    let keepout = |x, layer, copper| zap_model::KeepoutSpec {
        instance: Path::root(),
        shape: rect(x, 2),
        layers: vec![layer],
        copper,
        vias: false,
        parts: true,
        span: S,
    };
    let mut z = zone("gnd", ZoneShape::Outline);
    z.keepouts = vec![
        keepout(22, ZoneLayer::Top, true),
        keepout(26, ZoneLayer::Bottom, true),
        keepout(28, ZoneLayer::Top, false),
    ];
    let poured = pour(&[z], &design(), &board(), &Footprints::default(), &[], &[]);
    assert_eq!(poured.diagnostics, Vec::new());
    let CopperGeometry::Area(shape) = &poured.copper[0].geometry else {
        panic!("an area")
    };
    let has = |x: i64| shape.contains(pt(x, 10 * MM));
    assert!(!has(22 * MM), "no copper in the area");
    assert!(!has(21 * MM + 10_000) && has(21 * MM - 10_000), "up to its edge");
    assert!(has(26 * MM) && has(28 * MM), "another layer, or no parts only");
}

proptest! {
    /// Parts move, tracks come and go and the zones change their rules; what earlier pours left behind changes
    /// nothing. The same zones further down in the text are the same pours.
    #[test]
    fn a_cache_never_changes_a_pour(
        steps in prop::collection::vec(
            (
                (0_usize..3, 1_i64..39, 1_i64..19),
                (any::<bool>(), any::<bool>(), 0_i64..3),
                prop::collection::vec((0_i64..40, 0_i64..20, any::<bool>()), 0..6),
            ),
            1..6,
        ),
    ) {
        let design = design();
        let mut board = board();
        let footprints = Footprints::default();
        let mut kept = PourCache::default();
        for ((part, x, y), (solid, keep_islands, gap), way) in steps {
            let connect = if solid { ZoneConnect::Solid } else { ZONE_THERMAL };
            let clearance = Nm(gap * 150_000);
            let top_zone = ZoneSpec { connect, keep_islands, clearance, ..zone("gnd", ZoneShape::Outline) };
            let bottom_zone = ZoneSpec { layer: ZoneLayer::Bottom, connect, ..zone("sig", ZoneShape::Outline) };
            let mut zones = [top_zone, bottom_zone];
            board.place(p(&format!("r{}", part + 1)), Placement::at(pt(x * MM, y * MM)));
            let tracks: Vec<CopperItem> = way
                .windows(2)
                .map(|ends| CopperItem {
                    layer: top(),
                    net: Some(if ends[0].2 { "sig" } else { "gnd" }.to_owned()),
                    geometry: CopperGeometry::Track {
                        points: ends.iter().map(|(x, y, _)| pt(x * MM, y * MM)).collect(),
                        width: Nm(250_000),
                    },
                    by: Default::default(),
                })
                .collect();
            let pour_warm = |zones: &[ZoneSpec], kept: &mut PourCache| {
                pour_cached(zones, &design, &board, &footprints, &tracks, &[], ZONE_MIN_WIDTH, kept)
            };
            let warm = pour_warm(&zones, &mut kept);
            let cold = pour(&zones, &design, &board, &footprints, &tracks, &[]);
            prop_assert_eq!(&warm.copper, &cold.copper);
            for item in &cold.copper {
                let narrow = crate::poly::width_issues(area(item), ZONE_MIN_WIDTH, TOLERANCE).unwrap();
                prop_assert!(narrow.is_empty(), "{:?}", narrow);
            }
            let poured = kept.entries.len();
            for zone in &mut zones {
                zone.span = Span::new(FileId(0), 100, 120);
            }
            let moved = pour_warm(&zones, &mut kept);
            prop_assert_eq!(moved.copper, cold.copper);
            prop_assert_eq!(kept.entries.len(), poured);
            kept.sweep();
        }
    }
}

/// Parts whose pads have round corners, or none, in a row of their own.
fn round_pads(design: &Design, shape: crate::footprint::PadShape) -> Footprints {
    let of = |name: &str| {
        let mut part = crate::board::footprint::resolve(design, &p(name), &Footprints::default());
        let mut footprint = (*part.footprint).clone();
        for pad in &mut footprint.pads {
            pad.shape = shape;
            if name == "r3" {
                // As large as the ring of a mounting hole.
                pad.size = (Nm(3 * MM), Nm(3 * MM));
            }
        }
        part.footprint = std::sync::Arc::new(footprint);
        (p(name), part)
    };
    Footprints {
        parts: ["r1", "r2", "r3"].map(of).into_iter().collect(),
        ..Footprints::default()
    }
}

/// Where the parts are and how they are turned, tracks and vias with their widths, and the clearance, the least width,
/// whether pads are covered, and the shape of the pads.
type Crowd = (
    Vec<(i64, i64, i32)>,
    Vec<(Vec<(i64, i64)>, i64)>,
    Vec<(i64, i64, i64)>,
    (i64, i64, bool, u8),
);
/// Tracks in any direction, vias and turned pads close to each other, and two zones on a layer.
fn crowd() -> impl Strategy<Value = Crowd> {
    let at = || (0..14 * MM, 0..10 * MM);
    (
        prop::collection::vec((0..14 * MM, 0..10 * MM, 0..360_000_000), 3),
        prop::collection::vec((prop::collection::vec(at(), 2..5), 90_000_i64..600_000), 0..5),
        prop::collection::vec((0..14 * MM, 0..10 * MM, 300_000_i64..1_200_000), 0..5),
        (0_i64..500_000, 90_000_i64..400_000, any::<bool>(), 0_u8..3),
    )
}

/// The pours of a crowd, and by how much they are nearer to other copper and to the edge than they may be.
fn short_in_a_crowd((parts, tracks, vias, (clearance, width, solid, pads)): Crowd) -> [f64; 2] {
    use crate::footprint::PadShape;
    let design = design();
    let mut board = Board::rectangle(Nm(14 * MM), Nm(10 * MM), Stackup::two_layer_fr4());
    for ((x, y, turn), name) in parts.into_iter().zip(["r1", "r2", "r3"]) {
        let turn = zap_base::num::Angle(turn.into());
        board.place(p(name), Placement::at(pt(x, y)).rotated(turn));
    }
    let shape = [
        PadShape::Rect,
        PadShape::Oval,
        PadShape::RoundRect { percent: 25 },
    ][usize::from(pads)];
    let footprints = round_pads(&design, shape);
    board.copper = tracks
        .into_iter()
        .map(|(points, width)| CopperItem {
            layer: top(),
            net: Some("sig".to_owned()),
            geometry: CopperGeometry::Track {
                points: points.into_iter().map(|(x, y)| pt(x, y)).collect(),
                width: Nm(width),
            },
            by: Default::default(),
        })
        .collect();
    let copper = board.stackup.copper();
    board.vias = vias
        .into_iter()
        .map(|(x, y, diameter)| crate::board::copper::Via {
            at: pt(x, y),
            drill: Nm(diameter / 2),
            diameter: Nm(diameter),
            from: copper[0],
            to: copper[1],
            net: Some("sig".to_owned()),
            by: Default::default(),
            make: Default::default(),
        })
        .collect();
    let connect = if solid { ZoneConnect::Solid } else { ZONE_THERMAL };
    let one = ZoneSpec {
        connect,
        keep_islands: true,
        clearance: Nm(clearance),
        ..zone("gnd", ZoneShape::Outline)
    };
    let first = ZoneShape::Rect {
        center: pt(5 * MM, 4 * MM),
        width: Nm(5 * MM),
        height: Nm(3 * MM),
    };
    let zones = [
        one.clone(),
        ZoneSpec {
            net: p("sig"),
            shape: first,
            priority: 1,
            ..one
        },
    ];
    let poured = pour_cached(
        &zones,
        &design,
        &board,
        &footprints,
        &board.copper,
        &board.vias,
        Nm(width),
        &mut PourCache::default(),
    );
    board.copper.extend(poured.copper);
    let mut out = [f64::NEG_INFINITY; 2];
    for nearest in super::closest::closest(&zones, &design, &board, &footprints) {
        for (out, near) in out.iter_mut().zip(nearest) {
            *out = near.map_or(*out, |n| out.max(n.short()));
        }
    }
    out
}
/// What the rules let pass of a width, too: corners are rounded to whole nanometers more than once.
const PASSES: f64 = 10.0;

proptest! {
    /// Against the copper as it is made, not its chords.
    #[test]
    fn a_pour_comes_no_nearer_than_its_clearance(case in crowd()) {
        let short = short_in_a_crowd(case);
        prop_assert!(short.iter().all(|short| *short < PASSES), "nm too near to copper and edge: {:?}", short);
    }
}

#[test]
fn what_is_too_near_is_measured() {
    let (design, mut board) = (design(), board());
    let zones = [zone("gnd", ZoneShape::Outline)];
    let poured = pour(&zones, &design, &board, &Footprints::default(), &[], &[]);
    board.copper.extend(poured.copper);
    let via = |x: i64| crate::board::copper::Via {
        at: pt(x, 5 * MM),
        drill: Nm(300_000),
        diameter: Nm(600_000),
        from: board.stackup.copper()[0],
        to: board.stackup.copper()[1],
        net: Some("sig".to_owned()),
        by: Default::default(),
        make: Default::default(),
    };
    // The pour ends 0.315 mm beside the edge at the left; the via is 0.2 mm nearer to it than it should be.
    let poured_to = area(&board.copper[0]).bbox().expect("copper").min.x.0;
    board.vias = vec![via(poured_to - 300_000 - 100_000)];
    let nearest = super::closest::closest(&zones, &design, &board, &Footprints::default());
    let short = nearest[0][0].expect("near").short();
    assert!((short - 200_000.0).abs() < 1.0, "{short}");
}
