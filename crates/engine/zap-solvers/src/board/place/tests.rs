use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};
use zap_geom::board::Footprints;
use zap_model::{
    BoardLayout, ComponentDef, Design, KeepoutSpec, LayoutConstraint, LayoutRule, LengthBound, OutlineSpec,
    Path, PlaceAnchor, Placed, PortType, RoomSpec, RuleEnd, ZoneLayer, ZoneShape,
};

use super::{PlaceInput, PlaceSolver, Spot, place};
use crate::board::PlaceOptions;
use crate::solver::{Ask, Bounds, Budget, PinFile, Pins, Request, Solver, State, run};

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

/// Two-pin parts, some at stated places, some held near another part.
#[derive(Clone)]
struct Case {
    design: Design,
    placed: BTreeMap<Path, Placed>,
    layout: BoardLayout,
    footprints: Footprints,
    options: PlaceOptions,
}

impl Case {
    fn new(parts: &[&str]) -> Case {
        let mut design = Design::new();
        let part = ComponentDef::new("R").part();
        design
            .define_component(part.port("a", PortType::Net).port("b", PortType::Net))
            .expect("R");
        design.define_component(ComponentDef::new("Top")).expect("Top");
        design.instantiate(Path::root(), "Top", S).expect("top");
        for name in parts {
            design.instantiate(p(name), "R", S).expect("part");
        }
        Case {
            design,
            placed: BTreeMap::new(),
            layout: BoardLayout::default(),
            footprints: Footprints::default(),
            options: PlaceOptions::default(),
        }
    }

    /// A part that something is held near stays locked.
    fn at(mut self, part: &str, x: i64, y: i64) -> Case {
        let locked = self.placed.get(&p(part)).is_some_and(|at| at.locked);
        let at = Placed::at(Point2::new(mm(x), mm(y)), S);
        self.placed.insert(p(part), Placed { locked, ..at });
        self
    }

    fn near(mut self, part: &str, to: &str, within: i64) -> Case {
        if let Some(host) = self.placed.get_mut(&p(to)) {
            host.locked = true;
        }
        let end = |part: &str| RuleEnd::Parts {
            of: p(part),
            parts: vec![p(part)],
        };
        self.layout.constraints.push(LayoutConstraint {
            rule: LayoutRule::Gap {
                a: end(part),
                b: end(to),
                bound: LengthBound::AtMost(mm(within)),
            },
            span: S,
            scope: Path::root(),
        });
        self
    }

    fn apart(mut self, a: &str, b: &str, bound: LengthBound) -> Case {
        let rule = LayoutRule::Dist {
            a: PlaceAnchor::Center(p(a)),
            b: PlaceAnchor::Center(p(b)),
            axis: None,
            bound,
        };
        self.layout.constraints.push(LayoutConstraint {
            rule,
            span: S,
            scope: Path::root(),
        });
        self
    }

    fn input(&self) -> PlaceInput<'_> {
        PlaceInput {
            design: &self.design,
            placed: &self.placed,
            layout: &self.layout,
            affinities: &[],
            footprints: &self.footprints,
            options: &self.options,
        }
    }

    fn ask(&self, file: Option<&PinFile>, ask: &Ask) -> crate::solver::Answer<Spot> {
        let request = Request {
            user: "Default",
            ask,
            frozen: false,
            budget: Budget::default(),
        };
        run(&PlaceSolver, &self.input(), file, request)
    }

    fn pinned(&self, file: Option<&PinFile>) -> PinFile {
        let answer = self.ask(file, &Ask::Build);
        assert!(answer.conflicts.is_empty(), "{:?}", answer.conflicts);
        let next = answer
            .pinned(file, PlaceSolver::ID, "Default")
            .expect("something to pin");
        // As the next build reads it.
        PinFile::from_text(&next.to_text()).expect("the text reads back")
    }

    fn spots(&self, file: &PinFile) -> BTreeMap<String, Point2> {
        let pins: Pins<Spot> = file.claims()[0].read().expect("spots");
        let board = place(&self.input(), &pins).placements;
        let parts = self.design.instances().keys().filter(|p| !p.is_root());
        parts
            .map(|path| (path.to_string(), board.get(path).expect("a place").position))
            .collect()
    }
}

/// The parts whose position differs, of those in both.
fn moved(before: &BTreeMap<String, Point2>, after: &BTreeMap<String, Point2>) -> Vec<String> {
    let both = after.iter().filter(|(name, _)| before.contains_key(*name));
    both.filter(|(name, at)| before.get(*name) != Some(at))
        .map(|(name, _)| name.clone())
        .collect()
}

fn base() -> Case {
    Case::new(&["c1", "c2", "c3", "r1", "r2", "r3", "u1", "u2"])
        .at("u1", 0, 0)
        .at("u2", 40, 0)
        .near("c1", "u1", 4)
        .near("c2", "u1", 4)
        .near("c3", "u2", 4)
}

#[test]
fn the_pinned_place_is_the_solved_one() {
    let case = base();
    let answer = case.ask(None, &Ask::Build);
    assert_eq!(answer.state, State::Solved);
    let plain = crate::board::solve_layout(
        &case.design,
        &zap_geom::board::Placements::from_placed(&case.placed),
        &case.layout,
        &case.footprints,
        None,
        &case.options,
    );
    let board = place(&case.input(), &answer.result).placements;
    for part in ["c1", "c2", "c3"] {
        assert_eq!(board.get(&p(part)), plain.placements.get(&p(part)), "{part}");
    }
    let file = case.pinned(None);
    assert_eq!(case.ask(Some(&file), &Ask::Build).state, State::Reused);
}

/// `c1` is stated 20 mm from `u1` and shall be within 4 mm of it: the rule is broken, and neither moves. `c3` is open.
#[test]
fn a_stated_part_stays() {
    let mut case = base().at("c1", 20, 0);
    for part in case.placed.values_mut() {
        part.locked = false;
    }
    let answer = case.ask(None, &Ask::Build);
    let placements = place(&case.input(), &answer.result).placements;
    for (part, stated) in &case.placed {
        assert_eq!(
            placements.get(part).map(|p| p.position),
            Some(stated.position),
            "{part}"
        );
    }
}
#[test]
fn a_new_part_moves_no_other() {
    let file = base().pinned(None);
    let before = base().spots(&file);
    // By name it comes first: a grid laid out anew would shift every loose part.
    let grown = Case::new(&["a0", "c1", "c2", "c3", "r1", "r2", "r3", "u1", "u2"]);
    let grown = Case {
        design: grown.design,
        ..base()
    };
    let after = grown.spots(&grown.pinned(Some(&file)));
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!(moved(&before, &after), Vec::<String>::new());
}

#[test]
fn a_part_that_moves_takes_only_what_is_tied_to_it() {
    let file = base().pinned(None);
    let before = base().spots(&file);
    let shifted = base().at("u2", 60, 10);
    let after = shifted.spots(&shifted.pinned(Some(&file)));
    assert_eq!(moved(&before, &after), ["c3", "u2"]);
}

#[test]
fn a_changed_rule_moves_its_part() {
    let file = base().pinned(None);
    let before = base().spots(&file);
    let far = base().apart("c1", "u1", LengthBound::AtLeast(mm(5)));
    let after = far.spots(&far.pinned(Some(&file)));
    assert!(
        moved(&before, &after).iter().all(|m| m == "c1"),
        "{:?}",
        moved(&before, &after)
    );
}

/// `file` as an older version of the solver would have written it: other hashes for the same input.
fn older(file: &PinFile) -> PinFile {
    let mut table: toml::Table = file.to_text().parse().expect("toml");
    table["version"] = toml::Value::Integer(1);
    for claim in table["pinned"].as_array_mut().expect("claims") {
        claim["inputs"] = toml::Value::String("of another version".to_owned());
        for (_, item) in claim["items"].as_table_mut().expect("items") {
            item["asked"] = toml::Value::String("of another version".to_owned());
        }
    }
    PinFile::from_text(&table.to_string()).expect("pins")
}

#[test]
fn a_new_version_of_the_solver_moves_only_what_no_longer_fits() {
    // Places that the rules allow and that solving from nothing does not give.
    let mut pins: Pins<Spot> = base().pinned(None).claims()[0].read().expect("spots");
    let c1 = pins
        .items
        .get_mut("c1")
        .and_then(|p| p.result.as_mut())
        .expect("c1");
    c1.0 = Point2::new(Nm(-c1.0.x.0), Nm(-c1.0.y.0));
    let judged = PlaceSolver.verify(&base().input(), &pins);
    assert!(judged.is_empty(), "the other side of u1 is as good: {judged:?}");
    let mut file = PinFile::new(PlaceSolver::ID);
    file.pin(
        PlaceSolver::ID,
        "Default",
        &crate::solver::InputHash::unsettled(),
        &pins,
    );
    let file = older(&file);

    let answer = base().ask(Some(&file), &Ask::Build);
    assert_eq!(answer.state, State::Solved);
    assert_eq!(answer.changed, BTreeSet::new());
    let next = answer
        .pinned(Some(&file), PlaceSolver::ID, "Default")
        .expect("pins");
    assert_eq!(next.version, PlaceSolver::ID.version);
    assert_eq!(base().ask(Some(&next), &Ask::Build).state, State::Reused);

    // One whose rule no longer holds there goes, and only it.
    let away = base().at("u2", 60, 10);
    let answer = away.ask(Some(&file), &Ask::Build);
    assert_eq!(answer.changed, BTreeSet::from(["c3".to_owned()]));
}

#[test]
fn an_area_moves_only_the_part_it_is_about() {
    let square = |at: Point2, size: i64| {
        let corner = |x: i64, y: i64| Point2::new(Nm(at.x.0 + x * size / 2), Nm(at.y.0 + y * size / 2));
        ZoneShape::Polygon(vec![corner(-1, -1), corner(1, -1), corner(1, 1), corner(-1, 1)])
    };
    let mut case = base();
    let before = case.pinned(None);
    let at = case.spots(&before);
    let moved = |case: &Case| moved(&at, &case.spots(&case.pinned(Some(&before))));
    case.layout.rooms = vec![RoomSpec {
        subject: p("c1"),
        instance: Path::root(),
        shape: square(at["c1"], 20_000_000),
        span: S,
    }];
    assert!(moved(&case).is_empty(), "it is in its room");
    case.layout.rooms.clear();
    case.layout.keepouts = vec![KeepoutSpec {
        instance: Path::root(),
        shape: square(at["c1"], 200_000),
        layers: vec![ZoneLayer::Top],
        copper: false,
        vias: false,
        parts: true,
        span: S,
    }];
    assert_eq!(moved(&case), ["c1"]);
}

#[test]
fn a_loose_part_goes_only_when_its_place_is_taken() {
    let file = base().pinned(None);
    let before = base().spots(&file);
    let taken = before["r2"];
    let mut case = base();
    case.placed.insert(p("u2"), Placed::at(taken, S));
    let after = case.spots(&case.pinned(Some(&file)));
    let gone = moved(&before, &after);
    assert!(gone.contains(&"r2".to_owned()), "{gone:?}");
    assert!(
        !gone.contains(&"c1".to_owned()) && !gone.contains(&"c2".to_owned()),
        "{gone:?}"
    );
}

#[test]
fn fresh_gives_the_first_result_again() {
    let first = base().pinned(None);
    let other = base().at("u1", 5, 20).pinned(Some(&first));
    let fresh = base().ask(Some(&other), &Ask::Fresh(Bounds::All));
    let again = fresh.pinned(None, PlaceSolver::ID, "Default").expect("pins");
    assert_eq!(again, first);
}

#[test]
fn rules_that_cannot_hold_are_pinned_as_unsolved() {
    let case = base().apart("c1", "u1", LengthBound::AtLeast(mm(9)));
    let file = case.pinned(None);
    let pins: Pins<Spot> = file.claims()[0].read().expect("spots");
    let unsolved: Vec<&String> = pins
        .items
        .iter()
        .filter(|(_, p)| p.unsolved.is_some())
        .map(|(n, _)| n)
        .collect();
    assert_eq!(unsolved, ["c1"]);
    assert_eq!(case.ask(Some(&file), &Ask::Build).state, State::Reused);
    let said = place(&case.input(), &pins).solution.diagnostics;
    assert!(
        said.iter().any(|d| d.code.as_str() == "solve.conflict"),
        "{said:?}"
    );
}

/// The sketch measures from the circle inside a pad, a rule from its edge: at a corner the two differ.
#[test]
fn a_rule_that_a_pinned_place_keeps_is_no_conflict() {
    use zap_geom::board::{Placement, Placements, relation::Judge};
    let case = Case::new(&["c1", "u1"]).at("u1", 0, 0).near("c1", "u1", 4);
    let rule = &case.layout.constraints[0];
    let holds = |placements: &Placements| {
        let judge = Judge::new(&case.design, &case.footprints, placements);
        judge.judge(rule).expect("both are on the board").holds
    };
    let mut stricter = 0;
    for step in 0..200 {
        let spot = Point2::new(Nm(step * 50_000), Nm(step * 50_000));
        let mut placements = Placements::from_placed(&case.placed);
        placements.place(p("c1"), Placement::at(spot));
        let options = PlaceOptions {
            held: BTreeSet::from([p("c1"), p("u1")]),
            ..case.options.clone()
        };
        let stated = Placements::from_placed(&case.placed);
        let sketch = crate::board::solve_layout(
            &case.design,
            &stated,
            &case.layout,
            &case.footprints,
            Some(&placements),
            &options,
        );
        let pins = Pins {
            items: BTreeMap::from([(
                "c1".to_owned(),
                crate::solver::Pin::solved(String::new(), Spot(spot)),
            )]),
            ..Pins::default()
        };
        let laid = place(&case.input(), &pins);
        let conflict = |found: &[zap_base::diag::Diagnostic]| {
            found.iter().any(|d| d.code == zap_geom::solve::codes::CONFLICT)
        };
        if holds(&laid.placements) {
            assert!(
                !conflict(&laid.solution.diagnostics),
                "{:?}",
                laid.solution.diagnostics
            );
            stricter += usize::from(conflict(&sketch.diagnostics));
        }
    }
    assert!(stricter > 0, "no place where the sketch is stricter");
}

#[test]
fn parts_nobody_asked_for_stay_even_if_rules_break() {
    let file = base().pinned(None);
    let before = base().spots(&file);
    let shifted = base().at("u2", 60, 10).at("u1", 0, 30);
    let ask = Ask::Solve(Bounds::Only(BTreeSet::from(["c3".to_owned()])));
    let answer = shifted.ask(Some(&file), &ask);
    let next = answer
        .pinned(Some(&file), PlaceSolver::ID, "Default")
        .expect("pins");
    let after = shifted.spots(&next);
    assert_eq!(moved(&before, &after), ["c3", "u1", "u2"]);
}

#[test]
fn a_position_is_written_exactly() {
    for at in [(12_500_000, 3_000_000), (-1, 1), (0, -2_000_001)] {
        let spot = Spot(Point2::new(Nm(at.0), Nm(at.1)));
        let text = String::from(spot);
        assert_eq!(Spot::try_from(text.clone()), Ok(spot), "{text}");
    }
    assert_eq!(
        String::from(Spot(Point2::new(Nm(12_500_000), mm(3)))),
        "12.5mm, 3mm"
    );
    assert!(Spot::try_from("12.5, 3".to_owned()).is_err());
}

/// `c1` to `c3` belong to `u1`, nothing else is said about them.
fn drawn() -> Case {
    let mut case = Case::new(&["c1", "c2", "c3", "r1", "u1", "u2"])
        .at("u1", 0, 0)
        .at("u2", 40, 0);
    for part in ["c1", "c2", "c3"] {
        case.options.soft.push(crate::board::SoftTerm::Attract {
            a: PlaceAnchor::Center(p(part)),
            b: PlaceAnchor::Center(p("u1")),
            weight: 1,
        });
    }
    case
}

#[test]
fn a_loose_part_lies_beside_what_it_belongs_to_and_on_nothing() {
    let case = drawn();
    let file = case.pinned(None);
    let spots = case.spots(&file);
    let far = |part: &str| {
        let at = spots[part];
        (at.x.0 as f64).hypot(at.y.0 as f64)
    };
    for part in ["c1", "c2", "c3"] {
        assert!(far(part) < 10e6, "{part} lies {} nm away", far(part));
    }
    assert!(far("r1") > far("c1"), "nothing pulls r1");
    let pins: Pins<Spot> = file.claims()[0].read().expect("spots");
    let board = place(&case.input(), &pins).placements;
    let all: BTreeSet<Path> = case
        .design
        .instances()
        .keys()
        .filter(|q| !q.is_root())
        .cloned()
        .collect();
    let hit = crate::board::layout::in_the_way(&case.design, &board, &case.footprints, &all);
    assert!(hit.is_empty(), "{hit:?}");
}

#[test]
fn a_bound_of_a_purpose_moves_a_loose_part_that_no_longer_meets_it() {
    let file = drawn().pinned(None);
    let before = drawn().spots(&file);
    let mut asked = drawn();
    // It belongs to the other one now, and says how close.
    asked.options.soft.retain(|t| {
        let crate::board::SoftTerm::Attract { a, .. } = t;
        *a.instance() != p("c1")
    });
    asked.options.soft.push(crate::board::SoftTerm::Attract {
        a: PlaceAnchor::Center(p("c1")),
        b: PlaceAnchor::Center(p("u2")),
        weight: 1,
    });
    let rule = LayoutRule::Dist {
        a: PlaceAnchor::Center(p("c1")),
        b: PlaceAnchor::Center(p("u2")),
        axis: None,
        bound: LengthBound::AtMost(mm(8)),
    };
    let constraint = LayoutConstraint {
        rule,
        span: S,
        scope: Path::root(),
    };
    asked.layout.implied.push((constraint, 0));
    let after = asked.spots(&asked.pinned(Some(&file)));
    assert_eq!(moved(&before, &after), ["c1"]);
    assert!(
        (after["c1"].x.0 - 40_000_000).abs() < 8_000_000,
        "{:?}",
        after["c1"]
    );
}

fn outline(width: i64, height: i64) -> Option<(OutlineSpec, Span)> {
    let of = OutlineSpec::Rect {
        center: Point2::new(mm(50), mm(20)),
        width: mm(width),
        height: mm(height),
        radius: Nm(0),
    };
    Some((of, S))
}

fn all_inside(spots: &BTreeMap<String, Point2>, width: i64, height: i64) -> bool {
    spots
        .values()
        .all(|at| (at.x.0 - mm(50).0).abs() < mm(width).0 / 2 && (at.y.0 - mm(20).0).abs() < mm(height).0 / 2)
}

#[test]
fn loose_parts_go_inside_a_stated_outline() {
    let mut case = Case::new(&["a", "b", "c", "d", "e", "f"]);
    case.layout.outline = outline(20, 16);
    let first = case.pinned(None);
    assert!(
        all_inside(&case.spots(&first), 20, 16),
        "{:?}",
        case.spots(&first)
    );

    // Smaller, but large enough: only what lies over the edge goes elsewhere.
    let before = case.spots(&first);
    case.layout.outline = outline(14, 12);
    let second = case.pinned(Some(&first));
    let after = case.spots(&second);
    assert!(all_inside(&after, 14, 12), "{after:?}");
    for path in moved(&before, &after) {
        let at = before[&path];
        let near_edge = (at.x.0 - mm(50).0).abs() > mm(4).0 || (at.y.0 - mm(20).0).abs() > mm(3).0;
        assert!(near_edge, "{path} moved from {at:?}");
    }
}

/// A person can put a part beside the board; what belongs to it stays on it.
#[test]
fn what_belongs_to_a_part_outside_the_outline_stays_inside() {
    let mut case = drawn();
    case.layout.outline = outline(30, 30);
    let mut spots = case.spots(&case.pinned(None));
    // Both are stated, beside the board.
    spots.retain(|part, _| !part.starts_with('u'));
    assert!(all_inside(&spots, 30, 30), "{spots:?}");
}
