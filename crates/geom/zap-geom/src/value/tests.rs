use proptest::prelude::*;
use zap_base::abi;
use zap_base::num::{Bound, Limits, Nm, Point2, Rational, Vec2};

use super::sketch::Relation;
use super::*;
use crate::poly::{BoolOp, Join, Shape as Poly};
use crate::solve::codes;

const MM: i64 = 1_000_000;

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

fn mm(x: i64, y: i64) -> Point2 {
    p(x * MM, y * MM)
}

fn rect(w: i64, h: i64, at: Point2) -> Region {
    Region::rect(at, Nm(w * MM / 2), Nm(h * MM / 2), Nm::ZERO).unwrap()
}

fn disk(d: i64, at: Point2) -> Region {
    Region::circle(at, Nm(d * MM / 2)).unwrap()
}

fn exact(n: i64) -> Bound {
    Bound::from(n)
}

fn milli(n: i64) -> Bound {
    Bound::Exact(Rational::new(i128::from(n), 1000).unwrap())
}

fn holds(bound: Bound, value: f64) {
    let range = bound.enclosure();
    assert!(range.contains(value), "{value} is not in {range:?}");
    assert!(range.width() <= value.abs() * 1e-2, "{range:?} is wide");
}

// ---- curves ------------------------------------------------------------------------------------------------------------

#[test]
fn lengths_are_exact_where_they_are_rational() {
    let line = Curve::segment(mm(0, 0), mm(3, 4)).unwrap();
    assert_eq!(line.length(), exact(5 * MM));
    let diagonal = Curve::segment(mm(0, 0), mm(1, 1)).unwrap();
    assert!(!diagonal.length().is_exact());
    holds(diagonal.length(), 1e6 * std::f64::consts::SQRT_2);
    let quarter = Curve::arc(mm(1, 0), mm(0, 1), mm(0, 0)).unwrap();
    holds(quarter.length(), 1e6 * std::f64::consts::FRAC_PI_2);
}

#[test]
fn the_end_of_an_arc_moves_onto_its_circle() {
    let arc = Curve::arc(mm(2, 0), mm(0, 7), mm(0, 0)).unwrap();
    assert_eq!(arc.end(), mm(0, 2));
    assert_eq!(arc.center(), Some(mm(0, 0)));
    assert!(Curve::arc(mm(1, 0), mm(0, 0), mm(0, 0)).is_err());
}

#[test]
fn points_on_curves() {
    let line = Curve::segment(mm(0, 0), mm(4, 0)).unwrap();
    assert_eq!(
        line.at(&Bound::Exact(Rational::new(1, 4).unwrap())).unwrap(),
        mm(1, 0)
    );
    assert!(line.at(&exact(2)).is_err());
    let half = Curve::arc(mm(1, 0), mm(-1, 0), mm(0, 0)).unwrap();
    assert_eq!(
        half.at(&Bound::Exact(Rational::new(1, 2).unwrap())).unwrap(),
        mm(0, 1)
    );
    assert_eq!(half.normal().unwrap(), Vec2::new(Nm(-MM), Nm(0)));
    assert_eq!(line.normal().unwrap(), Vec2::new(Nm(0), Nm(MM)));
}

#[test]
fn a_spline_goes_through_its_points() {
    let points = [mm(0, 0), mm(1, 1), mm(2, 0), mm(4, 3)];
    let spline = Curve::spline(&points).unwrap();
    let chords = spline.flatten().unwrap();
    assert!(points.iter().all(|p| chords.contains(p)));
    assert_eq!(spline.slack(), TOLERANCE);
    assert_eq!(
        Curve::spline(&points[..2]).unwrap(),
        Curve::polyline(&points[..2]).unwrap()
    );
}

// ---- areas --------------------------------------------------------------------------------------------------------------

#[test]
fn areas_of_polygons_are_exact_and_of_arcs_known_closely() {
    assert_eq!(rect(4, 2, mm(0, 0)).area().unwrap(), exact(8 * MM * MM));
    let disk = disk(2, mm(5, 5));
    holds(disk.area().unwrap(), 1e12 * std::f64::consts::PI);
    assert_eq!(disk.centroid().unwrap(), mm(5, 5));
    let round = Region::rect(mm(0, 0), Nm(2 * MM), Nm(MM), Nm(MM)).unwrap();
    holds(round.area().unwrap(), 1e12 * (4.0 + std::f64::consts::PI));
    // The short sides are all corner.
    assert_eq!(round.outlines()[0].segments().len(), 6);
}

#[test]
fn set_operations_are_those_of_the_polygon_kernel() {
    let shapes = [
        rect(4, 2, mm(0, 0)),
        rect(2, 2, mm(4, 0)),
        disk(3, mm(1, 1)),
        Region::slot(mm(-2, -2), mm(3, 1), Nm(400_000)).unwrap(),
        Region::polygon(&[mm(0, 0), mm(5, 1), mm(2, 4)]).unwrap(),
    ];
    for a in &shapes {
        for b in &shapes {
            for op in [BoolOp::Union, BoolOp::Difference, BoolOp::Intersection] {
                let ours = a.boolean(b, op).unwrap();
                let kernel = a.shape().unwrap().boolean(&b.shape().unwrap(), op);
                assert_eq!(ours.shape().unwrap(), kernel);
            }
        }
        for by in [300_000, -300_000] {
            let ours = a.offset(Nm(by)).unwrap();
            let kernel = a.shape().unwrap().offset(Nm(by), Join::Round, TOLERANCE).unwrap();
            assert_eq!(ours.shape().unwrap(), kernel);
        }
    }
    let all: Vec<&Region> = shapes.iter().collect();
    let kernel: Vec<Poly> = shapes.iter().map(|s| s.shape().unwrap()).collect();
    assert_eq!(
        Region::union(&all).unwrap().shape().unwrap(),
        Poly::union_all(&kernel)
    );
}

#[test]
fn a_measure_of_chords_says_how_far_it_may_be_off() {
    let plate = rect(10, 10, mm(0, 0))
        .boolean(&disk(4, mm(0, 0)), BoolOp::Difference)
        .unwrap();
    assert_eq!(plate.slack(), TOLERANCE);
    holds(plate.area().unwrap(), 1e12 * (100.0 - 4.0 * std::f64::consts::PI));
    let grown = rect(4, 2, mm(0, 0)).offset(Nm(MM)).unwrap();
    holds(grown.area().unwrap(), 1e12 * (20.0 + std::f64::consts::PI));
    let band = rect(4, 2, mm(0, 0)).outline(Nm(MM / 2)).unwrap();
    assert_eq!(band.area().unwrap(), exact(5 * MM * MM));
}

#[test]
fn a_closed_curve_encloses_an_area_whichever_way_it_runs() {
    let half = Curve::arc(mm(1, 0), mm(-1, 0), mm(0, 0)).unwrap();
    let area = Region::closed(&half).unwrap();
    assert_eq!(area, Region::closed(&half.reversed()).unwrap());
    holds(area.area().unwrap(), 1e12 * std::f64::consts::FRAC_PI_2);
    let back = Curve::polyline(&[mm(0, 0), mm(1, 1)]).unwrap();
    assert!(Region::closed(&back).is_err());
}

#[test]
fn points_inside_an_area_with_arcs() {
    let ring = Region::from_outlines(vec![
        disk(10, mm(0, 0)).boundary().unwrap(),
        disk(4, mm(0, 0)).boundary().unwrap(),
    ])
    .unwrap();
    // The boundary counts, on the arc and not only on its chords.
    for inside in [
        mm(3, 0),
        mm(-3, 0),
        mm(0, 4),
        mm(5, 0),
        mm(0, 2),
        p(3 * MM, 4 * MM),
        p(-3 * MM, -4 * MM),
    ] {
        assert!(ring.contains(inside), "{inside:?}");
    }
    for outside in [
        mm(0, 0),
        mm(1, 1),
        mm(4, 4),
        mm(6, 0),
        mm(-9, 0),
        p(3 * MM + 3, 4 * MM + 3),
    ] {
        assert!(!ring.contains(outside), "{outside:?}");
    }
}

#[test]
fn a_fillet_keeps_arcs_between_long_edges() {
    let round = rect(4, 2, mm(0, 0)).fillet(Nm(MM / 2)).unwrap();
    assert_eq!(
        round,
        Region::rect(mm(0, 0), Nm(2 * MM), Nm(MM), Nm(MM / 2)).unwrap()
    );
    let tight = rect(4, 2, mm(0, 0)).fillet(Nm(2 * MM)).unwrap();
    assert!(tight.is_empty());
}

// ---- transforms ----------------------------------------------------------------------------------------------------------

#[test]
fn quarter_turns_and_mirrors_are_exact() {
    let shape = Region::slot(mm(1, 1), mm(4, 2), Nm(300_001)).unwrap();
    let turn = Motion::Rotate {
        turn: Turn::degrees(&exact(90)),
        about: mm(1, 0),
    };
    let mut turned = shape.clone();
    for _ in 0..4 {
        turned = turned.map(&turn).unwrap();
    }
    assert_eq!(turned, shape);
    let mirror = Motion::Mirror(Axis::Y);
    assert_eq!(mirror.point(mm(1, 2)).unwrap(), mm(-1, 2));
    assert_eq!(shape.map(&mirror).unwrap().map(&mirror).unwrap(), shape);
}

#[test]
fn other_turns_are_symmetric() {
    let at = |deg: i64| {
        let turn = Turn::degrees(&exact(deg));
        turn.vector(Vec2::new(Nm(1_234_567), Nm(0))).unwrap()
    };
    for deg in 1..90 {
        let (a, b, c) = (at(deg), at(90 - deg), at(deg + 180));
        assert_eq!((a.x, a.y), (b.y, b.x));
        assert_eq!((a.x.0, a.y.0), (-c.x.0, -c.y.0));
    }
}

// ---- distances -------------------------------------------------------------------------------------------------------------

#[test]
fn gaps_between_shapes() {
    let a = rect(2, 2, mm(0, 0));
    let gap = |b: &Region| distance(Shape::Region(&a), Shape::Region(b)).unwrap();
    assert_eq!(gap(&rect(2, 2, mm(5, 0))), exact(3 * MM));
    assert_eq!(gap(&rect(2, 2, mm(5, 6))), exact(5 * MM));
    assert_eq!(gap(&rect(2, 2, mm(2, 0))), Bound::ZERO);
    assert_eq!(gap(&rect(1, 1, mm(0, 0))), Bound::ZERO);
    holds(gap(&disk(2, mm(5, 0))), 3e6);
    let (x, y) = (disk(2, mm(0, 0)), disk(4, mm(6, 8)));
    holds(distance(Shape::Region(&x), Shape::Region(&y)).unwrap(), 7e6);
    let point = distance(Shape::Point(mm(0, 0)), Shape::Point(mm(3, 4))).unwrap();
    assert_eq!(point, exact(5 * MM));
}

// ---- patterns ----------------------------------------------------------------------------------------------------------------

#[test]
fn pattern_points_are_rounded_each_on_its_own() {
    let third = Bound::Exact(Rational::new(1, 3000).unwrap());
    let row = Pattern::axis(4, &third, &Turn::degrees(&exact(0)), Point2::ORIGIN).unwrap();
    let xs: Vec<i64> = row.points().iter().map(|(_, p)| p.x.0).collect();
    assert_eq!(xs, [0, 333_333, 666_667, 1_000_000]);
}

#[test]
fn clipping_keeps_keys_and_filling_counts_the_edge() {
    let grid = Pattern::grid((&milli(1), &milli(1)), (3, 3), Point2::ORIGIN).unwrap();
    let kept = grid.clip(&rect(2, 2, mm(2, 2)));
    let keys: Vec<Lattice> = kept.points().iter().map(|(k, _)| k.clone()).collect();
    assert_eq!(keys, [vec![1, 1], vec![1, 2], vec![2, 1], vec![2, 2]]);
    let filled = Pattern::fill((&milli(1), &milli(1)), &rect(2, 2, mm(0, 0)), Point2::ORIGIN).unwrap();
    assert_eq!(filled.points().len(), 9);
    assert_eq!(filled.points()[0], (vec![-1, -1], mm(-1, -1)));
    let circle = Pattern::fill((&milli(1), &milli(1)), &disk(10, mm(0, 0)), Point2::ORIGIN).unwrap();
    assert_eq!(circle.points().len(), 81);
}

#[test]
fn a_closed_curve_has_its_start_once() {
    let ring = rect(2, 2, mm(0, 0)).boundary().unwrap();
    assert_eq!(
        ring.spread(4).unwrap(),
        [mm(-1, -1), mm(1, -1), mm(1, 1), mm(-1, 1)]
    );
    assert_eq!(ring.count(2e6).unwrap(), 4);
    let line = Curve::segment(mm(0, 0), mm(6, 0)).unwrap();
    assert_eq!(line.count(2e6).unwrap(), 4);
    assert_eq!(line.count(4e6).unwrap(), 2);
}

#[test]
fn a_bolt_circle_is_symmetric() {
    let bolts = Pattern::polar(mm(0, 0), &milli(10), 6, &exact(0)).unwrap();
    let points: Vec<Point2> = bolts.points().iter().map(|(_, p)| *p).collect();
    for p in &points {
        assert!(points.contains(&Point2::new(Nm(-p.x.0), p.y)));
        assert!(points.contains(&Point2::new(p.x, Nm(-p.y.0))));
    }
}

// ---- solids, boxes and cuts ----------------------------------------------------------------------------------------------------

#[test]
fn a_prism_moves_with_its_profile() {
    // The profile lies right of the middle, so that a turn over shows.
    let profile = |x: i64| rect(2, 2, mm(x, 1));
    let along_y =
        |x, from: i64, to: i64| Solid::prism(Axis::Y, profile(x), Nm(from * MM), Nm(to * MM)).unwrap();
    let along_x =
        |x, from: i64, to: i64| Solid::prism(Axis::X, profile(x), Nm(from * MM), Nm(to * MM)).unwrap();
    let solid = along_y(3, 4, 6);
    let turn = |degrees: i64| Motion::Rotate {
        turn: Turn::degrees(&exact(degrees)),
        about: mm(0, 0),
    };
    let by = Motion::Translate(Vec2::new(Nm(MM), Nm(2 * MM)));
    assert_eq!(solid.map(&by).unwrap(), along_y(4, 6, 8));
    // A quarter turn takes (x, y) to (-y, x).
    assert_eq!(solid.map(&turn(90)).unwrap(), along_x(3, -6, -4));
    assert_eq!(solid.map(&turn(180)).unwrap(), along_y(-3, -6, -4));
    assert_eq!(solid.map(&Motion::Mirror(Axis::X)).unwrap(), along_y(3, -6, -4));
    assert_eq!(solid.map(&Motion::Mirror(Axis::Y)).unwrap(), along_y(-3, 4, 6));
    assert!(solid.map(&turn(45)).is_err());
    let up = Solid::prism(Axis::Y, rect(2, 2, mm(3, 3)), Nm(4 * MM), Nm(6 * MM)).unwrap();
    assert_eq!(solid.raised(Nm(2 * MM)).unwrap(), up);
}

#[test]
fn bounds_are_the_box_around_all_areas() {
    let all = Region::bounds(&[&disk(2, mm(-4, 0)), &rect(2, 6, mm(3, 1))], Nm(MM)).unwrap();
    assert_eq!(all, Region::between(mm(-6, -3), mm(5, 5)).unwrap());
    assert!(Region::bounds(&[], Nm::ZERO).is_err());
}

#[test]
fn a_curve_keeps_what_is_outside() {
    let line = Curve::segment(mm(-5, 0), mm(5, 0)).unwrap();
    let part = |a, b| Curve::segment(mm(a, 0), mm(b, 0)).unwrap();
    let (left, right) = (rect(2, 2, mm(-2, 0)), rect(2, 2, mm(3, 0)));
    let parts = line.cut(&[&left, &right], 0.0).unwrap();
    assert_eq!(parts, [part(-5, -3), part(-1, 2), part(4, 5)]);
    assert_eq!(
        line.cut(&[&left, &right], 1.5e6).unwrap(),
        [part(-5, -3), part(-1, 2)]
    );
    // The edge of an area is not inside of it.
    assert_eq!(
        line.cut(&[&rect(4, 2, mm(0, 1))], 0.0).unwrap(),
        std::slice::from_ref(&line)
    );
    // Areas that touch leave nothing between them.
    let (left, right) = (rect(6, 2, mm(-2, 0)), rect(4, 2, mm(3, 0)));
    assert_eq!(line.cut(&[&left, &right], 0.0).unwrap(), []);
}

#[test]
fn a_closed_curve_may_be_cut_beside_its_start() {
    let ring = rect(10, 10, mm(0, 0)).boundary().unwrap();
    let parts = ring.cut(&[&rect(2, 2, mm(5, 0))], 0.0).unwrap();
    let [part] = parts.as_slice() else {
        panic!("{parts:?}");
    };
    assert_eq!((part.start(), part.end()), (mm(5, 1), mm(5, -1)));
    assert_eq!(part.length(), exact(38 * MM));
    assert_eq!(
        ring.cut(&[&rect(2, 2, mm(9, 0))], 0.0).unwrap(),
        std::slice::from_ref(&ring)
    );
    assert_eq!(ring.cut(&[&rect(12, 12, mm(0, 0))], 0.0).unwrap(), []);
}
// ---- the plain values of the ABI ------------------------------------------------------------------------------------------------

#[test]
fn values_cross_the_abi() {
    let ring = Region::from_outlines(vec![
        disk(10, mm(0, 0)).boundary().unwrap(),
        rect(2, 2, mm(0, 0)).boundary().unwrap(),
    ])
    .unwrap();
    assert_eq!(Region::try_from(&abi::Region::from(&ring)).unwrap(), ring);
    let curve = Curve::arc(mm(1, 0), mm(0, 1), mm(0, 0)).unwrap();
    assert_eq!(Curve::try_from(&abi::Curve::from(&curve)).unwrap(), curve);
    let solid = Solid::extrude(ring, Nm(MM)).unwrap();
    assert_eq!(
        Solid::try_from(&abi::Solid::try_from(&solid).unwrap()).unwrap(),
        solid
    );
    let solid = Solid::prism(Axis::Y, rect(2, 1, mm(3, 1)), Nm(MM), Nm(-MM)).unwrap();
    assert_eq!(
        Solid::try_from(&abi::Solid::try_from(&solid).unwrap()).unwrap(),
        solid
    );
    let broken = abi::Curve {
        start: mm(1, 0),
        segments: vec![abi::Segment::Arc {
            end: mm(0, 2),
            center: mm(0, 0),
            ccw: true,
        }],
        closed: false,
    };
    assert!(Curve::try_from(&broken).is_err());
}

// ---- sketches ------------------------------------------------------------------------------------------------------------------------

fn relation(kind: &str, subjects: &[(usize, &str)], bounds: Option<Limits>) -> Relation {
    let subject = |(at, member): &(usize, &str)| {
        Written::Entity(
            *at,
            member
                .split('.')
                .filter(|m| !m.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    };
    Relation {
        kind: kind.to_owned(),
        subjects: subjects.iter().map(subject).collect(),
        bounds,
        area: None,
        axis: None,
        arrangement: None,
        pitch: None,
        foreign: None,
    }
}

fn eq(thousandths: i64) -> Option<Limits> {
    Some(Limits::point(milli(thousandths)))
}

/// A rectangle of four segments beside a hole that no relation names.
fn frame(width: i64) -> Problem {
    let line = |a, b| Entity::Curve(Curve::segment(a, b).unwrap());
    Problem {
        entities: vec![
            ("base".to_owned(), line(mm(0, 0), mm(10, 0))),
            ("right".to_owned(), line(mm(10, 0), mm(10, 5))),
            ("top".to_owned(), line(mm(10, 5), mm(0, 5))),
            ("left".to_owned(), line(mm(0, 5), mm(0, 0))),
            ("hole".to_owned(), Entity::Region(disk(3, mm(4, 2)))),
        ],
        relations: vec![
            relation("fixed", &[(0, "start")], None),
            relation("horizontal", &[(0, "")], None),
            relation("vertical", &[(1, "")], None),
            relation("horizontal", &[(2, "")], None),
            relation("vertical", &[(3, "")], None),
            relation("coincident", &[(0, "end"), (1, "start")], None),
            relation("coincident", &[(1, "end"), (2, "start")], None),
            relation("coincident", &[(2, "end"), (3, "start")], None),
            relation("coincident", &[(3, "end"), (0, "start")], None),
            relation("dist", &[(0, "start"), (0, "end")], eq(width)),
        ],
    }
}

fn curve(solved: &SolvedSketch, at: usize) -> &Curve {
    match &solved.entities[at].1 {
        Entity::Curve(c) => c,
        other => panic!("{other:?} is no curve"),
    }
}

#[test]
fn a_sketch_solves_again_with_least_change() {
    let first = solve_sketch(&frame(10), None);
    assert_eq!(first.troubles, []);
    assert_eq!(first.entities, frame(10).entities);
    // A wider base moves the right side and leaves the left one, the height and the hole to the nanometre.
    let wider = solve_sketch(&frame(12), Some(&first.solution));
    assert_eq!(wider.troubles, []);
    assert_eq!(
        (curve(&wider, 0).start(), curve(&wider, 0).end()),
        (mm(0, 0), mm(12, 0))
    );
    assert_eq!(
        (curve(&wider, 1).start(), curve(&wider, 1).end()),
        (mm(12, 0), mm(12, 5))
    );
    assert_eq!(wider.entities[3], first.entities[3]);
    assert_eq!(wider.entities[4], first.entities[4]);
    // From its own solution nothing moves at all.
    let again = solve_sketch(&frame(12), Some(&wider.solution));
    assert_eq!(again, wider);
}

#[test]
fn a_range_moves_an_entity_only_into_it() {
    let mut problem = frame(10);
    problem.relations.pop();
    let within = Limits::new(milli(8), milli(12));
    problem
        .relations
        .push(relation("dist", &[(0, "start"), (0, "end")], Some(within)));
    assert_eq!(solve_sketch(&problem, None).entities, problem.entities);
}

#[test]
fn a_conflict_names_its_last_relation() {
    let mut problem = frame(10);
    problem
        .relations
        .push(relation("dist_x", &[(0, "start"), (0, "end")], eq(12)));
    let solved = solve_sketch(&problem, None);
    let [trouble] = solved.troubles.as_slice() else {
        panic!("{:?}", solved.troubles);
    };
    assert_eq!((trouble.code, trouble.relation), (codes::CONFLICT, Some(10)));
    assert!(trouble.others.contains(&9));
    assert_eq!(solved.entities, problem.entities);
}

#[test]
fn what_the_solver_cannot_express_is_said() {
    let spline = Curve::spline(&[mm(0, 0), mm(1, 1), mm(2, 0)]).unwrap();
    let problem = Problem {
        entities: vec![("s".to_owned(), Entity::Curve(spline))],
        relations: vec![relation("fixed", &[(0, "start")], None)],
    };
    let solved = solve_sketch(&problem, None);
    assert_eq!(solved.troubles[0].code, codes::UNSUPPORTED);
    assert_eq!(solved.entities, problem.entities);
}

#[test]
fn shapes_survive_the_solver() {
    let shapes = [
        (disk(3, mm(1, 1)), "center"),
        (rect(4, 2, mm(1, 1)), "center"),
        (
            Region::rect(mm(1, 1), Nm(2 * MM), Nm(MM), Nm(200_000)).unwrap(),
            "center",
        ),
        (Region::slot(mm(0, 0), mm(3, 0), Nm(500_000)).unwrap(), "center"),
        // Of a polygon the solver knows its sides.
        (
            Region::polygon(&[mm(0, 0), mm(5, 0), mm(5, 4), mm(0, 4)]).unwrap(),
            "bottom.start",
        ),
    ];
    for (shape, member) in shapes {
        let start = shape.centroid().unwrap();
        let held = if member == "center" { start } else { mm(0, 0) };
        let mut by = relation("coincident", &[(0, member)], None);
        by.subjects
            .push(Written::Constant(Entity::Point(p(held.x.0 + MM, held.y.0))));
        let problem = Problem {
            entities: vec![("a".to_owned(), Entity::Region(shape.clone()))],
            relations: vec![by],
        };
        let solved = solve_sketch(&problem, None);
        assert_eq!(solved.troubles, [], "{shape:?}");
        let Entity::Region(moved) = &solved.entities[0].1 else {
            panic!("no region")
        };
        if member == "center" {
            let there = moved.centroid().unwrap();
            assert!((there.x.0 - start.x.0 - MM).abs() <= 2, "{shape:?}: {there:?}");
        } else {
            // Which corner the outline starts at is free, and so is a turn about the one that is held.
            assert!(
                moved.outlines()[0].segments().iter().any(|s| s.end() == mm(1, 0)),
                "{moved:?}"
            );
        }
        assert_eq!(
            moved.outlines()[0].segments().len(),
            shape.outlines()[0].segments().len()
        );
    }
}

// ---- laws ------------------------------------------------------------------------------------------------------------------------------

fn coordinate() -> impl Strategy<Value = i64> {
    -5_000_000i64..5_000_000
}

prop_compose! {
    fn any_region()(x in coordinate(), y in coordinate(), w in 100_000i64..4_000_000, h in 100_000i64..4_000_000,
                    kind in 0..4, part in 1i64..100) -> Region {
        let at = p(x, y);
        match kind {
            0 => Region::rect(at, Nm(w), Nm(h), Nm::ZERO).unwrap(),
            1 => Region::rect(at, Nm(w), Nm(h), Nm(w.min(h) * part / 100)).unwrap(),
            2 => Region::circle(at, Nm(w)).unwrap(),
            _ => Region::slot(at, p(x + w, y - h), Nm(h / 2 + 1)).unwrap(),
        }
    }
}

proptest! {
    #[test]
    fn inclusion_and_exclusion(a in any_region(), b in any_region()) {
        let both = a.boolean(&b, BoolOp::Intersection).unwrap();
        let any = a.boolean(&b, BoolOp::Union).unwrap();
        let sum = a.area().unwrap().add(&b.area().unwrap()).enclosure();
        let other = both.area().unwrap().add(&any.area().unwrap()).enclosure();
        prop_assert!(!sum.intersect(&other).is_empty(), "{sum:?} {other:?}");
    }

    #[test]
    fn containment_agrees_with_the_chords(a in any_region(), x in coordinate(), y in coordinate()) {
        let point = p(x, y);
        let shape = a.shape().unwrap();
        // Between an arc and its chord only the exact area decides.
        if shape.contains(point) {
            prop_assert!(a.contains(point));
        } else if !shape.grow(Nm(2 * TOLERANCE.0), Nm(100)).unwrap().contains(point) {
            prop_assert!(!a.contains(point));
        }
    }

    #[test]
    fn distances_agree_with_growing(a in any_region(), b in any_region()) {
        let gap = distance(Shape::Region(&a), Shape::Region(&b)).unwrap();
        let back = distance(Shape::Region(&b), Shape::Region(&a)).unwrap();
        prop_assert!((gap.to_f64() - back.to_f64()).abs() <= 5.0);
        let (near, far) = (gap.to_f64() as i64 - 5_000, gap.to_f64() as i64 + 5_000);
        let b = b.shape().unwrap();
        prop_assert!(a.offset(Nm(far)).unwrap().shape().unwrap().overlaps(&b));
        prop_assert!(near <= 0 || !a.offset(Nm(near)).unwrap().shape().unwrap().overlaps(&b));
    }

    #[test]
    fn motions_keep_the_area(a in any_region(), deg in 0i64..360) {
        let turn = Motion::Rotate { turn: Turn::degrees(&exact(deg)), about: p(17, -5) };
        let moved = a.map(&turn).unwrap().map(&Motion::Mirror(Axis::X)).unwrap();
        prop_assert!(!moved.area().unwrap().enclosure().intersect(&a.area().unwrap().enclosure()).is_empty());
    }

    #[test]
    fn a_clipped_grid_has_the_points_of_the_filled_one(a in any_region()) {
        let pitch = milli(1);
        let all = Pattern::grid((&pitch, &pitch), (12, 12), p(-6 * MM, -6 * MM)).unwrap();
        let filled = Pattern::fill((&pitch, &pitch), &a, p(-6 * MM, -6 * MM)).unwrap();
        for point in all.clip(&a).points() {
            prop_assert!(filled.points().contains(point));
        }
    }
}
