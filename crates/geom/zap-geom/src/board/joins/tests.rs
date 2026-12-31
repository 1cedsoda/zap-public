use proptest::prelude::*;
use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};
use zap_model::{ComponentDef, PortType};

use super::*;
use crate::board::Placement;
use crate::stack::{Region, library};

const MM: i64 = 1_000_000;
const PARTS: usize = 6;
const NETS: [&str; 2] = ["gnd", "sig"];

fn p(text: &str) -> Path {
    Path::parse(text).unwrap()
}

/// Two-pad parts, one pad of each on `gnd` and the other on `sig`.
fn design() -> Design {
    let mut d = Design::new();
    let pads = ComponentDef::new("R").part();
    let pads = pads.port("a", PortType::Net).port("b", PortType::Net);
    d.define_component(pads).unwrap();
    d.define_component(ComponentDef::new("Top")).unwrap();
    d.instantiate(Path::root(), "Top", Span::DETACHED).unwrap();
    for net in NETS {
        d.declare_net(p(net), PortType::Net, Span::DETACHED).unwrap();
    }
    for i in 0..PARTS {
        d.instantiate(p(&format!("r{i}")), "R", Span::DETACHED).unwrap();
        for (net, pin) in NETS.iter().zip(["a", "b"]) {
            d.connect(p(net), p(&format!("r{i}.{pin}")), Span::DETACHED)
                .unwrap();
        }
    }
    d
}

/// What an edit does to the board.
#[derive(Clone, Debug)]
enum Edit {
    Move(usize, Point2, bool),
    Track(usize, bool, Vec<Point2>),
    Via(usize, Point2),
    Area(usize, bool, Point2, i64),
    /// Takes away the copper item at an index, counted round.
    Cut(usize),
    /// The board ends in a tail from here on, with only the inner copper; or no longer.
    Tail(Option<i64>),
}

fn edit() -> impl Strategy<Value = Edit> {
    // A coarse grid, so that copper often meets.
    let at = || (0_i64..8, 0_i64..8).prop_map(|(x, y)| Point2::new(Nm(x * MM), Nm(y * MM)));
    prop_oneof![
        3 => (0..PARTS, at(), any::<bool>()).prop_map(|(i, at, b)| Edit::Move(i, at, b)),
        4 => (0..2_usize, any::<bool>(), prop::collection::vec(at(), 2..5)).prop_map(|(n, b, w)| Edit::Track(n, b, w)),
        1 => (0..2_usize, at()).prop_map(|(n, at)| Edit::Via(n, at)),
        1 => (0..2_usize, any::<bool>(), at(), 1_i64..4).prop_map(|(n, b, at, s)| Edit::Area(n, b, at, s)),
        2 => any::<usize>().prop_map(Edit::Cut),
        1 => prop::option::of(1_i64..7).prop_map(Edit::Tail),
    ]
}

fn apply(board: &mut Board, edit: Edit) {
    let copper = board.stackup.copper();
    let layer = |bottom: bool| copper[if bottom { copper.len() - 1 } else { 0 }];
    let item = |net: usize, bottom: bool, geometry: CopperGeometry| CopperItem {
        layer: layer(bottom),
        net: Some(NETS[net].to_owned()),
        geometry,
        by: Default::default(),
    };
    match edit {
        Edit::Move(i, at, bottom) => {
            let mut to = Placement::at(at);
            if bottom {
                to.side = crate::layers::Side::Bottom;
            }
            board.place(p(&format!("r{i}")), to);
        }
        Edit::Track(net, bottom, points) => {
            let width = Nm(MM / 4);
            board
                .copper
                .push(item(net, bottom, CopperGeometry::Track { points, width }));
        }
        Edit::Area(net, bottom, at, side) => {
            let to = Point2::new(Nm(at.x.0 + side * MM), Nm(at.y.0 + side * MM));
            let shape = Shape::rect(at, to).unwrap();
            board.copper.push(item(net, bottom, CopperGeometry::Area(shape)));
        }
        Edit::Via(net, at) => board.vias.push(Via {
            at,
            drill: Nm(MM / 4),
            diameter: Nm(MM / 2),
            from: layer(false),
            to: layer(true),
            net: Some(NETS[net].to_owned()),
            by: Default::default(),
            make: Default::default(),
        }),
        Edit::Tail(from) => {
            let area = |x0: i64, x1: i64| {
                let at = |x: i64, y: i64| Point2::new(Nm(x * MM), Nm(y * MM));
                Shape::rect(at(x0, 0), at(x1, 10)).unwrap()
            };
            let (rigid, tail) = library::rigid_flex4();
            board.regions.regions = from.map_or_else(Vec::new, |x| {
                vec![
                    Region::new("rigid", rigid, area(0, x)),
                    Region::new("tail", tail, area(x, 10)).continuing([(0, 1), (1, 2)]),
                ]
            });
        }
        Edit::Cut(i) => {
            if !board.copper.is_empty() {
                let i = i % board.copper.len();
                board.copper.remove(i);
            }
        }
    }
}

proptest! {
    #[test]
    fn a_cache_never_changes_what_is_joined(edits in prop::collection::vec(edit(), 1..24)) {
        let design = design();
        let footprints = Footprints::default();
        let mut board = Board::rectangle(Nm(10 * MM), Nm(10 * MM), library::rigid_flex4().0.stackup().clone());
        let mut kept = JoinCache::default();
        for edit in edits {
            apply(&mut board, edit);
            let parts = parts_at(&design, &board.placements, &footprints);
            let warm = net_joins(&design, &board, &parts, &mut kept);
            kept.sweep();
            let warm: Vec<_> = warm.into_values().flat_map(|net| net.pairs.to_vec()).collect();
            prop_assert_eq!(warm, copper_joins(&design, &board, &footprints));
        }
    }
}

proptest! {
    /// Whichever areas are taken away, who learns what is left of the groups works none of it out.
    #[test]
    fn what_was_found_holds_without_the_pieces_that_are_gone(
        edits in prop::collection::vec(edit(), 1..40),
        gone in prop::collection::vec(any::<bool>(), 40),
    ) {
        let design = design();
        let footprints = Footprints::default();
        let mut board = Board::rectangle(Nm(10 * MM), Nm(10 * MM), library::rigid_flex4().0.stackup().clone());
        edits.into_iter().for_each(|edit| apply(&mut board, edit));
        let is_area = |c: &CopperItem| matches!(c.geometry, CopperGeometry::Area(_));
        let gone: Vec<bool> = board.copper.iter().zip(gone).map(|(c, gone)| gone && is_area(c)).collect();
        let mut first = JoinCache::default();
        copper_groups_cached(&design, &board, &footprints, &mut first, |_| true);
        let found = first.found_without(|item, _| gone[item]);
        let mut stay = gone.iter().map(|g| !g);
        board.copper.retain(|_| stay.next().unwrap());
        let mut told = JoinCache::default();
        told.learn(&found);
        let groups = copper_groups_cached(&design, &board, &footprints, &mut told, |_| true);
        prop_assert_eq!(groups, copper_groups(&design, &board, &footprints));
        prop_assert_eq!(told.work().groups, 0);
    }
}
/// Three or four corners within 3 µm.
fn sliver() -> impl Strategy<Value = Vec<Point2>> {
    let corner = (0_i64..3_000, 0_i64..3_000).prop_map(|(x, y)| Point2::new(Nm(x), Nm(y)));
    prop::collection::vec(corner, 3..5)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]
    /// Two shapes a few nanometers beside each other, over each other and away from each other.
    #[test]
    fn copper_meets_as_if_all_of_it_was_grown(a in sliver(), b in sliver(), gap in -12_i64..14, along in -2_000_i64..2_000, turned: bool) {
        let (a, b) = (Shape::polygon(&a).unwrap(), Shape::polygon(&b).unwrap());
        prop_assume!(!a.is_empty() && !b.is_empty());
        let (of_a, of_b) = (area_of_shape(&a), area_of_shape(&b));
        let by = if turned { (along, of_a.3 - of_b.1 + gap) } else { (of_a.2 - of_b.0 + gap, along) };
        let b = b.translate(zap_base::num::Vec2::new(Nm(by.0), Nm(by.1))).unwrap();
        let grow = |shape: &Shape| shape.offset(Nm(1), Join::Bevel, TOLERANCE).unwrap();
        let (grown_a, grown_b) = (grow(&a), grow(&b));
        let expected = touching(&grown_a, &grown_b).unwrap_or_else(|| grown_a.overlaps(&grown_b));
        let (a, b) = (Keyed::new(a), Keyed::new(b));
        let edges = [OnceCell::new(), OnceCell::new()];
let shapes = [&a, &b];
        let side = |i: usize| Side {
            shape: shapes[i],
            prepared: &edges[i],
            area: area_of_shape(&shapes[i].shape),
        };
        prop_assert_eq!(JoinCache::default().meet(side(0), side(1)), expected);
    }
}

fn t(text: &str) -> Terminal {
    Terminal::parse(text).unwrap()
}

/// `r0` with four square pads of 1 mm in a row 3 mm apart: `1` and `2` are pin `a`, two numbered `3` are pin `b`. The other
/// parts are far from the board's origin or have no place.
fn four_pads(design: &Design) -> Footprints {
    let mut part = crate::board::footprint::resolve(design, &p("r0"), &Footprints::default());
    let mut shape = (*part.footprint).clone();
    let mut pad = shape.pads[0].clone();
    pad.kind = PadKind::Smd;
    pad.shape = crate::footprint::PadShape::Rect;
    pad.polygon = None;
    pad.size = (Nm(MM), Nm(MM));
    let numbered = ["1", "2", "3", "3"].iter().zip(0..);
    shape.pads = numbered
        .map(|(number, i)| crate::footprint::Pad {
            number: (*number).to_owned(),
            center: Point2::new(Nm(3 * i * MM), Nm(0)),
            ..pad.clone()
        })
        .collect();
    part.footprint = Arc::new(shape);
    part.pins = ["r0.a", "r0.a", "r0.b", "r0.b"]
        .iter()
        .map(|pin| Some(p(pin)))
        .collect();
    Footprints {
        parts: BTreeMap::from([(p("r0"), part)]),
        ..Footprints::default()
    }
}

fn square(x: i64, y: i64, half: i64) -> Shape {
    let at = |s: i64| Point2::new(Nm(x + s * half), Nm(y + s * half));
    Shape::rect(at(-1), at(1)).unwrap()
}

fn copper(layer: usize, geometry: CopperGeometry) -> CopperItem {
    CopperItem {
        layer,
        net: Some("gnd".to_owned()),
        geometry,
        by: Default::default(),
    }
}

#[test]
fn the_text_of_a_terminal_is_read_back() {
    for text in ["mcu.dvdd#50", "mcu.dvdd", "j_usb.pin[Shield]#S1:2"] {
        assert_eq!(t(text).to_string(), text);
    }
    assert_eq!((t("a.b#7").pad.as_deref(), t("a.b").pad), (Some("7"), None));
}

#[test]
fn pads_of_one_pin_and_pieces_of_one_area_stand_for_themselves() {
    let design = design();
    let footprints = four_pads(&design);
    let named: Vec<_> = terminals(&footprints.parts[&p("r0")])
        .into_iter()
        .flatten()
        .collect();
    assert_eq!(named, [t("r0.a#1"), t("r0.a#2"), t("r0.b#3"), t("r0.b#3:2")]);

    let mut board = Board::rectangle(
        Nm(40 * MM),
        Nm(40 * MM),
        library::rigid_flex4().0.stackup().clone(),
    );
    board.place(p("r0"), Placement::at(Point2::ORIGIN));
    let layers = board.stackup.copper();
    let gnd = |board: &Board| copper_groups(&design, board, &footprints).remove("gnd").unwrap();
    let alone = |pad: &str| Group {
        terminals: vec![t(pad)],
        ..Group::default()
    };
    assert_eq!(gnd(&board), [alone("r0.a#1"), alone("r0.a#2")]);
    assert!(copper_joins(&design, &board, &footprints).is_empty());

    // One area in three pieces: over the first pad, over the second, and an island with neither.
    let pieces = [square(0, 0, MM), square(3 * MM, 0, MM), square(0, 9 * MM, MM)];
    let area = Shape::union_all(&pieces);
    assert_eq!(area.polygons().len(), 3);
    board.copper.push(copper(layers[0], CopperGeometry::Area(area)));
    let groups = gnd(&board);
    let pads: Vec<_> = groups.iter().map(|g| g.terminals.clone()).collect();
    assert_eq!(pads, [vec![t("r0.a#1")], vec![t("r0.a#2")], vec![]]);
    assert!(groups.iter().all(|g| g.areas.len() == 1));
    assert!(copper_joins(&design, &board, &footprints).is_empty());

    let points = vec![Point2::ORIGIN, Point2::new(Nm(3 * MM), Nm(0))];
    let width = Nm(MM / 4);
    board
        .copper
        .push(copper(layers[0], CopperGeometry::Track { points, width }));
    assert_eq!(
        copper_joins(&design, &board, &footprints),
        [(t("r0.a#1"), t("r0.a#2"))]
    );
    let groups = gnd(&board);
    assert_eq!(
        (groups.len(), &groups[0].tracks, groups[0].areas.len()),
        (2, &vec![1], 2)
    );
}

#[test]
fn a_via_joins_the_layers_it_spans_and_no_others() {
    let design = design();
    let footprints = four_pads(&design);
    let mut board = Board::rectangle(
        Nm(40 * MM),
        Nm(40 * MM),
        library::rigid_flex4().0.stackup().clone(),
    );
    board.place(p("r0"), Placement::at(Point2::ORIGIN));
    let layers = board.stackup.copper();
    for x in [0, 3 * MM] {
        board.vias.push(Via {
            at: Point2::new(Nm(x), Nm(0)),
            drill: Nm(MM / 4),
            diameter: Nm(MM / 2),
            from: layers[0],
            to: layers[1],
            net: Some("gnd".to_owned()),
            by: Default::default(),
            make: Default::default(),
        });
    }
    let plane = CopperGeometry::Area(square(0, 0, 5 * MM));
    board.copper.push(copper(layers[2], plane.clone()));
    assert!(copper_joins(&design, &board, &footprints).is_empty());
    board.copper[0].layer = layers[1];
    assert_eq!(
        copper_joins(&design, &board, &footprints),
        [(t("r0.a#1"), t("r0.a#2"))]
    );
}

#[test]
fn pads_of_one_pin_that_overlap_are_joined_without_other_copper() {
    let design = design();
    let mut footprints = four_pads(&design);
    let part = footprints.parts.get_mut(&p("r0")).unwrap();
    Arc::make_mut(&mut part.footprint).pads[1].center = Point2::new(Nm(MM / 2), Nm(0));
    let mut board = Board::rectangle(
        Nm(40 * MM),
        Nm(40 * MM),
        library::rigid_flex4().0.stackup().clone(),
    );
    board.place(p("r0"), Placement::at(Point2::ORIGIN));
    assert_eq!(
        copper_joins(&design, &board, &footprints),
        [(t("r0.a#1"), t("r0.a#2"))]
    );
}
