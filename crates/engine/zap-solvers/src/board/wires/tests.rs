use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};
use zap_geom::board::copper::{CopperGeometry, CopperItem, LaidBy};
use zap_geom::board::zones::{PourCache, ZONE_MIN_WIDTH};
use zap_geom::board::{Board, Footprints, Placements};
use zap_geom::layers::Stackup;
use zap_geom::poly::Shape;
use zap_geom::stack::{Region, library};
use zap_model::{
    AutoRouteSpec, BoardLayout, ComponentDef, Design, KeepoutSpec, LayoutRule, LengthBound, NodePos, Path,
    Placed, PortType, RuleEnd, SpanMode, TrackLayer, TrackNode, TrackRelation, TrackRule, TrackSpanSpec,
    TrackSpec, ZoneConnect, ZoneLayer, ZoneShape, ZoneSpec,
};

use super::{RouteInput, RouteSolver, items_of, lay};
use crate::board::tracks::{RouteOptions, Wire};
use crate::board::view::{LaidCopper, lay_copper};
use crate::route::GridRouter;
use crate::solver::{Answer, Ask, Bounds, Budget, PinFile, Pins, Request, Solver, State, run};

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

/// Two-pin parts on a board of 60 mm by 40 mm, every net routed by itself.
struct Case {
    design: Design,
    placed: BTreeMap<Path, Placed>,
    layout: BoardLayout,
    footprints: Footprints,
    options: RouteOptions,
    router: GridRouter,
    pours: RefCell<PourCache>,
}

impl Case {
    fn new() -> Case {
        let mut design = Design::new();
        let part = ComponentDef::new("R").part();
        design
            .define_component(part.port("a", PortType::Net).port("b", PortType::Net))
            .expect("R");
        design.define_component(ComponentDef::new("Top")).expect("Top");
        design.instantiate(Path::root(), "Top", S).expect("top");
        Case {
            design,
            placed: BTreeMap::new(),
            layout: BoardLayout {
                autoroutes: vec![AutoRouteSpec::of(None, S)],
                ..BoardLayout::default()
            },
            footprints: Footprints::default(),
            options: RouteOptions {
                fan_out: true,
                ..RouteOptions::default()
            },
            router: GridRouter::default(),
            pours: RefCell::default(),
        }
    }

    fn part(mut self, name: &str, x: i64, y: i64) -> Case {
        self.design.instantiate(p(name), "R", S).expect("part");
        self.moved(name, x, y)
    }

    fn moved(mut self, name: &str, x: i64, y: i64) -> Case {
        self.placed
            .insert(p(name), Placed::at(Point2::new(mm(x), mm(y)), S));
        self
    }

    fn net(mut self, name: &str, pins: &[&str]) -> Case {
        self.design.declare_net(p(name), PortType::Net, S).expect("net");
        for pin in pins {
            self.design.connect(p(name), p(pin), S).expect("connect");
        }
        self
    }

    /// A pour of `net` over the whole back.
    fn poured(mut self, net: &str) -> Case {
        self.layout.zones.push(ZoneSpec {
            net: p(net),
            instance: Path::root(),
            layer: ZoneLayer::Bottom,
            shape: ZoneShape::Outline,
            clearance: Nm(200_000),
            connect: ZoneConnect::Solid,
            priority: 0,
            keep_islands: false,
            keepouts: Vec::new(),
            span: S,
        });
        self
    }

    fn board(&self) -> Board {
        let mut board = Board::rectangle(mm(60), mm(40), Stackup::two_layer_fr4());
        board.placements = Placements::from_placed(&self.placed);
        board
    }

    fn with<T>(&self, work: impl FnOnce(&RouteInput<'_>) -> T) -> T {
        work(&RouteInput {
            design: &self.design,
            board: &self.board(),
            layout: &self.layout,
            footprints: &self.footprints,
            options: &self.options,
            router: &self.router,
            pour_width: ZONE_MIN_WIDTH,
            pours: &self.pours,
        })
    }

    fn ask(&self, file: Option<&PinFile>, ask: &Ask) -> Answer<Wire> {
        let request = Request {
            user: "Default",
            ask,
            frozen: false,
            budget: Budget::default(),
        };
        self.with(|input| run(&RouteSolver, input, file, request))
    }

    fn solved(&self, file: Option<&PinFile>, ask: &Ask) -> PinFile {
        let answer = self.ask(file, ask);
        assert!(answer.conflicts.is_empty(), "{:?}", answer.conflicts);
        self.pinned(file, &answer)
    }

    fn pinned(&self, file: Option<&PinFile>, answer: &Answer<Wire>) -> PinFile {
        match answer.pinned(file, RouteSolver::ID, "Default") {
            Some(next) => PinFile::from_text(&next.to_text()).expect("the text reads back"),
            None => file.expect("nothing new, so there was a file").clone(),
        }
    }

    /// Solves the wires of `net` alone. The others are open for the next build, which says so.
    fn solved_only(&self, file: Option<&PinFile>, net: &str) -> PinFile {
        let only = self.with(|input| {
            items_of(
                input.design,
                input.layout,
                input.footprints,
                &[net.to_owned()].into(),
            )
        });
        let answer = self.ask(file, &Ask::Solve(Bounds::Only(only.clone())));
        assert!(
            answer.conflicts.iter().all(|c| !only.contains(&c.item)),
            "{:?}",
            answer.conflicts
        );
        let next = self.pinned(file, &answer);
        assert_eq!(self.ask(Some(&next), &Ask::Build).state, State::Stale);
        next
    }

    /// The board without any pins, as it was laid before there were any.
    fn unpinned(&self) -> Board {
        let mut board = self.board();
        lay_copper(
            &self.design,
            &mut board,
            &self.layout,
            &self.footprints,
            &self.options,
            &self.router,
            ZONE_MIN_WIDTH,
            &mut self.pours.borrow_mut(),
            None,
        );
        board
    }
}

fn all() -> Ask {
    Ask::Solve(Bounds::All)
}

fn wires(file: &PinFile) -> Pins<Wire> {
    file.claims()[0].read().expect("wires")
}

fn copper(board: &Board) -> BTreeSet<String> {
    let items = board.copper.iter().map(|c| format!("{c:?}"));
    items.chain(board.vias.iter().map(|v| format!("{v:?}"))).collect()
}

/// The wires that differ, of those in both.
fn changed(before: &Pins<Wire>, after: &Pins<Wire>) -> Vec<String> {
    let both = after
        .items
        .iter()
        .filter(|(name, _)| before.items.contains_key(*name));
    both.filter(|(name, pin)| before.items.get(*name).map(|b| &b.result) != Some(&pin.result))
        .map(|(name, _)| name.clone())
        .collect()
}

/// Three nets side by side, each over the width of the board.
fn three() -> Case {
    Case::new()
        .part("a1", 5, 8)
        .part("a2", 50, 8)
        .part("b1", 5, 20)
        .part("b2", 50, 20)
        .part("c1", 5, 32)
        .part("c2", 50, 32)
        .net("na", &["a1.a", "a2.a"])
        .net("nb", &["b1.a", "b2.a"])
        .net("nc", &["c1.a", "c2.a"])
}

#[test]
fn the_board_from_the_pins_is_the_board_without_them() {
    for case in [
        three(),
        three()
            .net("gnd", &["a1.b", "a2.b", "b1.b", "b2.b", "c1.b", "c2.b"])
            .poured("gnd"),
    ] {
        let file = case.solved(None, &all());
        let pins = wires(&file);
        let (board, laid) = case.with(|input| lay(input, &pins));
        let LaidCopper { poured, routed, .. } = laid;
        assert!(poured.is_empty() && routed.is_empty(), "{poured:?} {routed:?}");
        assert_eq!(copper(&board), copper(&case.unpinned()));
    }
}

#[test]
fn a_build_reuses_the_pins_and_solves_nothing_by_itself() {
    let case = three();
    assert_eq!(case.ask(None, &Ask::Build).state, State::Provisional);
    let file = case.solved(None, &all());
    assert_eq!(case.ask(Some(&file), &Ask::Build).state, State::Reused);

    let moved = three().moved("b2", 50, 23);
    let stale = moved.ask(Some(&file), &Ask::Build);
    assert_eq!(stale.state, State::Stale);
    // The wires that still fit are drawn, the one that lost its end is not.
    let (board, ..) = moved.with(|input| lay(input, &stale.result));
    let nets: BTreeSet<Option<String>> = board.copper.iter().map(|c| c.net.clone()).collect();
    assert_eq!(nets, [Some("na".to_owned()), Some("nc".to_owned())].into());
}

#[test]
fn a_moved_part_reroutes_its_own_wires_only() {
    let file = three().solved(None, &all());
    let moved = three().moved("b2", 50, 23);
    let next = moved.solved(Some(&file), &all());
    assert_eq!(changed(&wires(&file), &wires(&next)), ["b1.a -> b2.a"]);
}

#[test]
fn a_part_put_on_a_wire_moves_that_wire_only() {
    let file = three().solved(None, &all());
    let more = three().part("x", 28, 20);
    let next = more.solved(Some(&file), &all());
    let touched = changed(&wires(&file), &wires(&next));
    assert!(touched.iter().all(|name| name == "b1.a -> b2.a"), "{touched:?}");
}

#[test]
fn an_area_put_on_a_wire_moves_that_wire_only() {
    let mut case = three();
    let file = case.solved(None, &all());
    let before = wires(&file);
    let wire = before.items["b1.a -> b2.a"].result.clone().expect("routed");
    let texts: Vec<String> = wire.into();
    let on: Vec<Point2> = texts[0]
        .split(' ')
        .filter_map(|word| word.split_once(','))
        .map(|(x, y)| {
            let nm = |v: &str| Nm((v.parse::<f64>().expect("a number") * 1e6) as i64);
            Point2::new(nm(x), nm(y))
        })
        .collect();
    let (a, b) = (on[0], on[on.len() - 1]);
    let area = |copper: bool| KeepoutSpec {
        instance: Path::root(),
        shape: ZoneShape::Rect {
            center: Point2::new(Nm(a.x.0.midpoint(b.x.0)), Nm(a.y.0.midpoint(b.y.0))),
            width: mm(1),
            height: mm(1),
        },
        layers: vec![ZoneLayer::Top, ZoneLayer::Bottom],
        copper,
        vias: true,
        parts: false,
        span: S,
    };
    // Vias alone are none of a wire's business that has none.
    case.layout.keepouts = vec![area(false)];
    assert!(changed(&before, &wires(&case.solved(Some(&file), &all()))).is_empty());
    case.layout.keepouts = vec![area(true)];
    let after = wires(&case.solved(Some(&file), &all()));
    assert_eq!(changed(&before, &after), ["b1.a -> b2.a"]);
}

#[test]
fn a_relation_put_on_pinned_tracks_moves_what_breaks_it_only() {
    let track = |name: &str, from: &str, to: &str| {
        let node = |pin: &str| TrackNode {
            name: pin.to_owned(),
            pos: NodePos::Pad {
                part: p(pin.split_once('.').expect("a pin of a part").0),
                pin: p(pin),
            },
            grid: None,
            angle: None,
            width: None,
            via: None,
            via_size: None,
            via_style: None,
            span: S,
        };
        Arc::new(TrackSpec {
            path: p(name),
            instance: Path::root(),
            nodes: vec![node(from), node(to)],
            spans: vec![TrackSpanSpec {
                mode: SpanMode::Auto,
                width: None,
                span: S,
            }],
            width: Some(Nm(200_000)),
            profile: None,
            clearance: None,
            layer: TrackLayer::Top,
            net: None,
            cut: None,
            span: S,
        })
    };
    let mut case = three();
    case.layout.tracks = vec![
        track("ta", "a1.a", "a2.a"),
        track("tb", "b1.a", "b2.a"),
        track("tc", "c1.a", "c2.a"),
    ];
    let file = case.solved(None, &all());
    let relation = |rule: TrackRule| TrackRelation {
        rule,
        between: None,
        within: None,
        span: S,
        scope: Path::root(),
    };
    let apart = |min: Nm| {
        relation(TrackRule::Placed(LayoutRule::Gap {
            a: RuleEnd::Track(p("ta")),
            b: RuleEnd::Track(p("tb")),
            bound: LengthBound::AtLeast(min),
        }))
    };
    let off = relation(TrackRule::Placed(LayoutRule::Region {
        what: RuleEnd::Track(p("tb")),
        area: ZoneShape::Rect {
            center: Point2::new(mm(28), mm(20)),
            width: mm(4),
            height: mm(4),
        },
        margin: Nm::ZERO,
        outside: true,
    }));
    // One that holds already leaves the pins as they are.
    case.layout.track_relations = vec![apart(mm(5))];
    let kept = case.solved(Some(&file), &all());
    assert_eq!(changed(&wires(&file), &wires(&kept)), Vec::<String>::new());
    case.layout.track_relations.push(off);
    let next = case.solved(Some(&kept), &all());
    assert_eq!(changed(&wires(&kept), &wires(&next)), ["tb: b1.a -> b2.a"]);
    let again = case.solved(Some(&next), &all());
    assert_eq!(changed(&wires(&next), &wires(&again)), Vec::<String>::new());
}

#[test]
fn a_new_pin_of_a_net_leaves_its_links_alone() {
    let file = three().solved(None, &all());
    let more = Case::new()
        .part("a1", 5, 8)
        .part("a2", 50, 8)
        .part("b1", 5, 20)
        .part("b2", 50, 20)
        .part("c1", 5, 32)
        .part("c2", 50, 32)
        .part("b3", 28, 26)
        .net("na", &["a1.a", "a2.a"])
        .net("nb", &["b1.a", "b2.a", "b3.a"])
        .net("nc", &["c1.a", "c2.a"]);
    let next = more.solved(Some(&file), &all());
    let (before, after) = (wires(&file), wires(&next));
    assert_eq!(changed(&before, &after), Vec::<String>::new());
    assert!(before.items.keys().all(|name| after.items.contains_key(name)));
    assert_eq!(after.items.len(), 4);
}

#[test]
fn asking_for_some_nets_leaves_the_others_as_they_are() {
    let case = three().moved("a2", 50, 11).moved("c2", 50, 29);
    let file = three().solved(None, &all());
    let next = case.solved_only(Some(&file), "na");
    let (before, after) = (wires(&file), wires(&next));
    assert_eq!(changed(&before, &after), ["a1.a -> a2.a"]);
    // The other net still has the wire of where its part was: kept in the lock, not on the board.
    let (board, ..) = case.with(|input| lay(input, &after));
    assert!(board.copper.iter().all(|c| c.net.as_deref() != Some("nc")));
}

#[test]
fn important_nets_first_and_the_rest_around_them() {
    let case = three();
    let first = case.solved_only(None, "nb");
    let rest = case.solved(Some(&first), &all());
    let laid = |file: &PinFile| {
        wires(file)
            .items
            .get("b1.a -> b2.a")
            .and_then(|p| p.result.clone())
    };
    assert!(laid(&first).is_some());
    assert_eq!(laid(&first), laid(&rest));
    assert!(wires(&rest).items.values().all(|p| p.result.is_some()));
}

#[test]
fn fresh_gives_what_no_history_gives() {
    let from_nothing = three().solved(None, &all());
    let detour = three().part("x", 28, 20).solved(None, &all());
    let fresh = three().solved(Some(&detour), &Ask::Fresh(Bounds::All));
    assert_eq!(wires(&fresh), wires(&from_nothing));
    assert_eq!(fresh.to_text(), from_nothing.to_text());
}

#[test]
fn a_wire_somebody_put_through_a_pad_is_found_and_routed_again() {
    let case = three().part("x", 28, 14).net("nx", &["x.a", "x.b"]);
    let file = case.solved(None, &all());
    let good = wires(&file);
    // From its own start by way of the part `x` to its own end.
    let mut broken = good.clone();
    let pin = broken.items.get_mut("b1.a -> b2.a").expect("the wire");
    let texts: Vec<String> = pin.result.clone().expect("routed").into();
    let words: Vec<&str> = texts[0].split(' ').collect();
    let bent = format!(
        "{} {} {} 28,14 {}",
        words[0],
        words[1],
        words[2],
        words[words.len() - 1]
    );
    pin.result = Some(Wire::try_from(vec![bent]).expect("the bent wire"));
    let mut edited = file.clone();
    edited.pin(
        RouteSolver::ID,
        "Default",
        &case.ask(Some(&file), &Ask::Build).inputs.expect("a hash"),
        &broken,
    );

    assert_eq!(case.ask(Some(&edited), &Ask::Build).state, State::Stale);
    let again = case.solved(Some(&edited), &all());
    let others = changed(&good, &wires(&again));
    assert!(others.iter().all(|name| name == "b1.a -> b2.a"), "{others:?}");
}

#[test]
fn the_text_of_a_wire_is_exact() {
    let texts = vec![
        "L1: 0.25 1.2,3 4.5,3 0.3 4.5,-6.000001".to_owned(),
        "L2: 0.3 4.5,-6.000001 7,8".to_owned(),
    ];
    let wire = Wire::try_from(texts.clone()).expect("a wire");
    assert_eq!(wire.vias(), 1);
    assert_eq!(Vec::<String>::from(wire), texts);
    for wrong in [
        "",
        "L1",
        "L1: 1,2 3,4",
        "L1: 0.25",
        "L1: 0 1,2 3,4",
        "L1: 0.25 1,x",
    ] {
        assert!(Wire::try_from(vec![wrong.to_owned()]).is_err(), "{wrong}");
    }
}

#[test]
fn copper_that_the_source_draws_is_an_input_of_the_wires() {
    let case = three();
    let inputs = |copper: Vec<CopperItem>| {
        let board = Board {
            copper,
            ..case.board()
        };
        case.with(|input| {
            RouteSolver.inputs(&RouteInput {
                board: &board,
                ..*input
            })
        })
    };
    let area = |x| CopperItem {
        layer: 0,
        net: None,
        by: LaidBy::Artwork(0),
        geometry: CopperGeometry::Track {
            points: vec![Point2::new(mm(x), mm(1)), Point2::new(mm(x), mm(5))],
            width: mm(1),
        },
    };
    assert_ne!(inputs(Vec::new()).finish(), inputs(vec![area(20)]).finish());
    assert_ne!(inputs(vec![area(20)]).finish(), inputs(vec![area(21)]).finish());
}

#[test]
fn another_order_of_the_presses_is_another_input() {
    let case = Case::new();
    let (stack, _) = library::rigid_flex4();
    let of = |presses: Vec<zap_geom::stack::Span>| {
        let mut stack = stack.clone();
        stack.lamination.presses = presses;
        let mut board = Board::rectangle(mm(60), mm(40), stack.stackup().clone());
        let area = Shape::rect(Point2::ORIGIN, Point2::new(mm(60), mm(40))).expect("a rectangle");
        board.regions.regions = vec![Region::new("board", stack, area)];
        case.with(|input| {
            RouteSolver
                .inputs(&RouteInput {
                    board: &board,
                    ..*input
                })
                .finish()
        })
    };
    let span = zap_geom::stack::Span::new;
    assert_ne!(of(vec![span(0, 2), span(0, 3)]), of(vec![span(1, 3), span(0, 3)]));
}

/// Two copies of a module with three parts and two nets. The second lies beside the raster of the router.
fn channels() -> Case {
    let mut case = Case::new();
    let module = ComponentDef::new("M");
    case.design.define_component(module).expect("M");
    for m in ["m1", "m2"] {
        case.design.instantiate(p(m), "M", S).expect("module");
        for (part, x, y) in [("u", 0, 0), ("v", 10, 3), ("w", 5, 9)] {
            case = case.part(&format!("{m}.{part}"), x, y);
        }
        let pin = |part: &str, pin: &str| format!("{m}.{part}.{pin}");
        case = case
            .net(
                &format!("{m}.n"),
                &[&pin("u", "a"), &pin("w", "b"), &pin("v", "a")],
            )
            .net(&format!("{m}.k"), &[&pin("u", "b"), &pin("w", "a")]);
    }
    let at = |x: i64, y: i64| Placed::at(Point2::new(Nm(x), Nm(y)), S);
    case.placed.insert(p("m1"), at(8_000_000, 10_000_000));
    case.placed.insert(p("m2"), at(34_370_000, 15_230_000));
    case
}

/// The wires inside the copy `m`, carried back to its own frame.
fn own(case: &Case, file: &PinFile, m: &str) -> BTreeMap<String, Vec<String>> {
    let back = Placements::from_placed(&case.placed)
        .frame(&p(m))
        .and_then(|f| f.inverse())
        .expect("frame");
    let pins = wires(file);
    let inside = pins.items.iter().filter(|(name, _)| name.starts_with(m));
    inside
        .map(|(name, pin)| {
            let wire = pin
                .result
                .as_ref()
                .and_then(|w| w.carried(&back))
                .expect("routed");
            (name.replace(m, "m"), wire.into())
        })
        .collect()
}

#[test]
fn the_copies_of_a_module_have_the_wires_of_the_first() {
    let case = channels();
    let file = case.solved(None, &all());
    assert_eq!(own(&case, &file, "m1").len(), 3);
    assert_eq!(own(&case, &file, "m1"), own(&case, &file, "m2"));

    // Turned, and mirrored: a two-pin part has its pads at the mirror image.
    let mut other = channels();
    let m2 = other.placed.get_mut(&p("m2")).expect("m2");
    m2.rotation = zap_base::num::Angle(90_000_000);
    let turned = other.solved(None, &all());
    assert_eq!(own(&other, &turned, "m1"), own(&other, &turned, "m2"));

    // Something in the way of one copy: that wire goes around it, the others stay alike.
    let blocked = channels().part("x", 38, 21);
    let file = blocked.solved(None, &all());
    let (one, two) = (own(&blocked, &file, "m1"), own(&blocked, &file, "m2"));
    assert_eq!(one, own(&case, &case.solved(None, &all()), "m1"));
    assert!(one.iter().any(|(name, wire)| two.get(name) == Some(wire)));
    assert_eq!(blocked.ask(Some(&file), &Ask::Build).state, State::Reused);
}
