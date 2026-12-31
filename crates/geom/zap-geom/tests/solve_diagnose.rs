//! Status and diagnosis: conflicts (minimal sets, budget, what each constraint misses by), no
//! convergence, redundancy, degrees of freedom, driven values, and the side choices made at the start.

// Helpers outside `#[test]` functions unwrap and panic on fixtures that are wrong by construction.
#![allow(clippy::unwrap_used, clippy::panic)]

use zap_base::diag::{Diagnostic, FileId, Severity, Span};
use zap_base::num::{Angle, Decimal, Nm, Point2};
use zap_geom::sketch::{
    AnchorRole, Axis, Circle, Constraint, ConstraintKind as K, Dir, Entity, Line, Point, Ref, Segment,
    Sketch, Target,
};
use zap_geom::solve::{DimValue, Solution, SolveOptions, SolveResult, Status, codes, solve};

const MM: i64 = 1_000_000;

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * MM), Nm(y * MM))
}

fn point(x: i64, y: i64) -> Entity {
    Entity::Point(Point { at: p(x, y) })
}

fn seg(a: Point2, b: Point2) -> Entity {
    Entity::Segment(Segment::new(a, b))
}

fn line(through: Point2, dir: Dir) -> Entity {
    Entity::Line(Line { through, dir })
}

fn circle(x: i64, y: i64, r: i64) -> Entity {
    Entity::Circle(Circle {
        center: p(x, y),
        radius: Nm(r * MM),
    })
}

fn mm(v: i64) -> Target<Nm> {
    Target::Equal(Nm(v * MM))
}

fn e(name: &str) -> Ref {
    Ref::entity(name)
}

struct Build {
    sketch: Sketch,
    next: u32,
    options: SolveOptions,
}

impl Build {
    fn new() -> Build {
        Build {
            sketch: Sketch::new(),
            next: 0,
            options: SolveOptions::default(),
        }
    }

    fn add(&mut self, name: &str, entity: Entity) -> &mut Build {
        self.next += 10;
        self.sketch
            .add(name, entity, Span::new(FileId(0), self.next, self.next + 1))
            .unwrap();
        self
    }

    fn c(&mut self, kind: K) -> Span {
        self.next += 10;
        let s = Span::new(FileId(0), self.next, self.next + 1);
        self.sketch.constrain(Constraint::new(kind, s));
        s
    }

    fn solve(&self) -> SolveResult {
        solve(&self.sketch, &Solution::new(), &self.options)
    }
}

fn at(r: &SolveResult, name: &str) -> Point2 {
    match r.entity(name) {
        Some(Entity::Point(x)) => x.at,
        other => panic!("{name}: {other:?}"),
    }
}

fn with_code(r: &SolveResult, code: zap_base::diag::Code) -> Vec<&Diagnostic> {
    r.diagnostics.iter().filter(|d| d.code == code).collect()
}

fn the(r: &SolveResult, code: zap_base::diag::Code) -> &Diagnostic {
    let found = with_code(r, code);
    assert_eq!(found.len(), 1, "{:#?}", r.diagnostics);
    found[0]
}

fn hints(d: &Diagnostic) -> String {
    d.hints.join(" | ")
}

#[test]
fn constraints_between_fixed_geometry_are_judged_once() {
    let mut b = Build::new();
    b.add("a", point(0, 0))
        .add("b", point(12, 0))
        .add("s", seg(p(0, 0), p(4, 3)));
    b.c(K::Fixed(e("a")));
    b.c(K::Fixed(e("b")));
    b.c(K::Fixed(e("s")));
    let dist = b.c(K::Dist {
        a: e("a"),
        b: e("b"),
        value: mm(10),
    });
    let flat = b.c(K::Horizontal(e("s")));
    let r = b.solve();
    let conflicts = with_code(&r, codes::CONFLICT);
    assert_eq!(conflicts.len(), 2, "{:#?}", r.diagnostics);
    assert_eq!(conflicts[0].span, dist);
    assert_eq!(conflicts[0].message, "`dist` cannot hold");
    assert!(conflicts[0].labels.is_empty());
    let h = hints(conflicts[0]);
    assert!(h.contains("`dist` misses by 2.000000 mm"), "{h}");
    assert!(h.contains("does not move"), "{h}");
    // An angular miss has no unit.
    assert_eq!(conflicts[1].span, flat);
    let h = hints(conflicts[1]);
    assert!(h.contains("`horizontal` misses by 0.600000000 |"), "{h}");
    // A constraint that holds between fixed geometry is no conflict.
    let mut ok = Build::new();
    ok.add("a", point(0, 0)).add("b", point(10, 0));
    ok.c(K::Fixed(e("a")));
    ok.c(K::Fixed(e("b")));
    ok.c(K::Dist {
        a: e("a"),
        b: e("b"),
        value: mm(10),
    });
    assert!(ok.solve().diagnostics.is_empty());
}

#[test]
fn a_conflict_names_each_constraint_with_its_worst_miss() {
    let mut b = Build::new();
    b.add("a", point(0, 0)).add("b", point(1, 1));
    b.c(K::Fixed(e("a")));
    let together = b.c(K::Coincident(e("a"), e("b")));
    let there = b.c(K::At {
        point: e("b"),
        at: p(4, 3),
    });
    let r = b.solve();
    assert_eq!(r.subsystems[0].status, Status::Conflict);
    let d = the(&r, codes::CONFLICT);
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.span, together);
    assert_eq!(
        d.message,
        "these 2 constraints cannot all hold: `coincident`, `at`"
    );
    // At the compromise (2, 1.5) both miss by (2, 1.5); the worse row, the first, is reported.
    assert!(hints(d).contains("`coincident` misses by 2.000000 mm"), "{d:#?}");
    assert!(!hints(d).contains("may not be minimal"), "{d:#?}");
    assert_eq!(d.labels.len(), 1);
    assert_eq!(d.labels[0].span, there);
    assert_eq!(d.labels[0].message, "`at` is involved and misses by 2.000000 mm");
    // A failed subsystem keeps its start values, and nothing is known of its freedoms.
    assert_eq!(at(&r, "b"), p(1, 1));
    assert_eq!(r.subsystems[0].dof, 0);
    let dof_b = r.dof.iter().find(|d| d.name == "b").unwrap();
    assert_eq!(dof_b.remaining, None);

    // The worse row the second one: (1.5, 2).
    let mut b = Build::new();
    b.add("a", point(0, 0)).add("b", point(1, 1));
    b.c(K::Fixed(e("a")));
    b.c(K::Coincident(e("a"), e("b")));
    b.c(K::At {
        point: e("b"),
        at: p(3, 4),
    });
    let r = b.solve();
    let d = the(&r, codes::CONFLICT);
    assert!(hints(d).contains("`coincident` misses by 2.000000 mm"), "{d:#?}");
    assert_eq!(d.labels[0].message, "`at` is involved and misses by 2.000000 mm");
}

#[test]
fn constraints_that_are_met_without_the_culprit_are_dropped_from_the_conflict() {
    let mut b = Build::new();
    b.add("o", point(0, 0)).add("b", point(3, 0));
    b.c(K::Fixed(e("o")));
    b.c(K::DistX {
        a: e("o"),
        b: e("b"),
        value: mm(3),
    });
    let culprit = b.c(K::Dist {
        a: e("b"),
        b: e("b"),
        value: mm(5),
    });
    let r = b.solve();
    assert_eq!(r.subsystems[0].status, Status::Conflict);
    let d = the(&r, codes::CONFLICT);
    assert_eq!(d.span, culprit);
    assert_eq!(d.message, "`dist` cannot hold");
    assert!(d.labels.is_empty(), "{d:#?}");
    assert!(hints(d).contains("misses by 5.000000 mm"), "{d:#?}");
}

#[test]
fn the_conflict_search_stops_at_its_budget() {
    let mut b = Build::new();
    b.add("a", point(0, 0)).add("b", point(12, 0));
    b.c(K::Fixed(e("a")));
    for v in [10, 20, 30] {
        b.c(K::Dist {
            a: e("a"),
            b: e("b"),
            value: mm(v),
        });
    }
    b.options.max_conflict_tests = 1;
    let r = b.solve();
    assert_eq!(r.subsystems[0].status, Status::Conflict);
    let d = the(&r, codes::CONFLICT);
    assert!(
        hints(d).contains("the search stopped after 1 tests, so the set may not be minimal"),
        "{d:#?}"
    );
    b.options.max_conflict_tests = 24;
    let r = b.solve();
    assert!(!hints(the(&r, codes::CONFLICT)).contains("may not be minimal"));
}

#[test]
fn running_out_of_iterations_is_no_conflict() {
    let mut b = Build::new();
    b.add("a", point(0, 0))
        .add("b", point(1, 7))
        .add("c", point(9, 1));
    b.c(K::Fixed(e("a")));
    let first = b.c(K::Dist {
        a: e("a"),
        b: e("b"),
        value: mm(10),
    });
    b.c(K::Dist {
        a: e("b"),
        b: e("c"),
        value: mm(10),
    });
    b.c(K::Dist {
        a: e("a"),
        b: e("c"),
        value: mm(10),
    });
    b.options.max_iterations = 1;
    let r = b.solve();
    assert_eq!(r.subsystems[0].status, Status::NoConvergence);
    assert_eq!(r.subsystems[0].iterations, 1);
    assert!(with_code(&r, codes::CONFLICT).is_empty());
    let d = the(&r, codes::NO_CONVERGENCE);
    assert_eq!(d.span, first);
    assert_eq!(d.message, "the constraints were not met within 1 iterations");
    assert!(!d.labels.is_empty() && d.labels.len() <= 3);
    assert!(
        d.labels
            .iter()
            .all(|l| l.message.contains("still misses by") && l.message.ends_with(" mm")),
        "{d:#?}"
    );
    assert_eq!(at(&r, "b"), p(1, 7));
    // With the default budget the same sketch solves.
    b.options.max_iterations = 100;
    let r = b.solve();
    assert!(r.is_solved(), "{:#?}", r.diagnostics);
    assert!(r.subsystems[0].iterations > 1);
}

/// A fixed point and a free one, made coincident `n` times: `2 n` equations.
fn repeated(n: usize) -> (Build, Span) {
    let mut b = Build::new();
    b.add("a", point(0, 0)).add("b", point(1, 0));
    b.c(K::Fixed(e("a")));
    let first = b.c(K::Coincident(e("a"), e("b")));
    for _ in 1..n {
        b.c(K::Coincident(e("a"), e("b")));
    }
    (b, first)
}

#[test]
fn redundancy_is_looked_for_up_to_two_hundred_equations() {
    let (b, first) = repeated(100);
    let r = b.solve();
    assert!(r.is_solved());
    assert_eq!(at(&r, "b"), p(0, 0));
    let found = with_code(&r, codes::REDUNDANT);
    // Each copy once, though both of its rows are implied.
    assert_eq!(found.len(), 99);
    let d = found[0];
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(d.message, "`coincident` is already implied by `coincident`");
    assert_eq!(d.labels.len(), 1);
    assert_eq!(d.labels[0].span, first);
    assert!(with_code(&r, codes::REDUNDANCY_SKIPPED).is_empty());

    // 202 equations: skipped, said once at the first constraint.
    let (b, first) = repeated(101);
    let r = b.solve();
    assert!(with_code(&r, codes::REDUNDANT).is_empty());
    let d = the(&r, codes::REDUNDANCY_SKIPPED);
    assert_eq!(d.severity, Severity::Info);
    assert_eq!(d.span, first);
    assert!(
        d.message.contains("has 202 equations, more than 200"),
        "{}",
        d.message
    );
}

#[test]
fn a_constraint_implied_only_by_itself_is_not_redundant() {
    let mut b = Build::new();
    b.add("a", point(0, 0)).add("b", point(2, 0));
    b.c(K::Fixed(e("a")));
    // (a − b) − (b − a) and (b − a) − (a − b): two rows of one constraint, one implying the other.
    b.c(K::Distribute {
        axis: Axis::X,
        refs: vec![e("a"), e("b"), e("a"), e("b")],
    });
    let r = b.solve();
    assert!(r.is_solved(), "{:#?}", r.diagnostics);
    assert!(with_code(&r, codes::REDUNDANT).is_empty(), "{:#?}", r.diagnostics);
    assert_eq!(at(&r, "b"), p(0, 0));
}

#[test]
fn nearly_parallel_equations_are_not_redundant() {
    let mut b = Build::new();
    b.add("a", point(0, 0))
        .add("g", line(p(0, 0), Dir::new(1, -2).unwrap()))
        .add("b", point(3, -6));
    b.c(K::Fixed(e("a")));
    b.c(K::Fixed(e("g")));
    let x = |b: &mut Build| {
        b.c(K::DistX {
            a: e("a"),
            b: e("b"),
            value: mm(3),
        })
    };
    x(&mut b);
    // Its gradient (2, 1) / √5 is not that of `dist_x`, (1, 0), though not far from it.
    b.c(K::On {
        point: e("b"),
        curve: e("g"),
    });
    let again = x(&mut b);
    let r = b.solve();
    assert!(r.is_solved(), "{:#?}", r.diagnostics);
    let d = the(&r, codes::REDUNDANT);
    assert_eq!(d.span, again);
    assert_eq!(d.message, "`dist_x` is already implied by `dist_x`");
}

#[test]
fn degrees_of_freedom_of_lines_and_inequalities() {
    let mut b = Build::new();
    b.add("q", point(5, 5))
        .add("m", line(p(1, 2), Dir::new(1, 1).unwrap()))
        .add("l", line(p(3, 4), Dir::new(2, 1).unwrap()))
        .add("u", point(0, 0))
        .add("v", point(3, 1));
    let flat = b.c(K::Horizontal(e("l")));
    let order = b.c(K::Order {
        axis: Axis::X,
        refs: vec![e("u"), e("v")],
    });
    let r = b.solve();
    assert!(r.is_solved(), "{:#?}", r.diagnostics);
    let left = |n: &str| r.dof.iter().find(|d| d.name == n).unwrap().remaining;
    // A horizontal line keeps its height; sliding along itself is no freedom.
    assert_eq!(left("l"), Some(1));
    // A free line: its offset and its angle.
    assert_eq!(left("m"), Some(2));
    // Met inequalities take no freedom.
    assert_eq!((left("u"), left("v")), (Some(2), Some(2)));
    let sub = |c: Span| {
        let i = b.sketch.constraints().iter().position(|k| k.span == c).unwrap();
        r.subsystems.iter().find(|s| s.constraints.contains(&i)).unwrap()
    };
    assert_eq!(sub(flat).dof, 1);
    assert_eq!(sub(flat).entities, vec!["l".to_string()]);
    // Only the x coordinates take part in the order.
    assert_eq!(sub(order).dof, 2);
    assert_eq!(sub(order).entities, vec!["u".to_string(), "v".to_string()]);
    assert_eq!(sub(order).constraints, vec![1]);
    let info: Vec<&str> = with_code(&r, codes::UNDER_CONSTRAINED)
        .iter()
        .map(|d| d.message.as_str())
        .collect();
    assert!(
        info.contains(&"`l` has 1 of 2 degrees of freedom left"),
        "{info:?}"
    );
    assert!(
        info.contains(&"`q` has 2 of 2 degrees of freedom left"),
        "{info:?}"
    );
}

#[test]
fn driven_dimensions_report_their_measure() {
    let mut b = Build::new();
    b.add("s", seg(p(0, 0), p(3, 4)))
        .add("t", seg(p(0, 0), p(2, 0)))
        .add("x", seg(p(0, 0), p(1, 0)));
    b.c(K::Fixed(e("s")));
    b.c(K::Fixed(e("t")));
    b.c(K::Fixed(e("x")));
    let length = b.c(K::Length {
        of: e("s"),
        value: Target::Driven,
    });
    b.c(K::Ratio {
        a: e("s"),
        b: e("t"),
        value: Target::Driven,
    });
    b.c(K::Angle {
        a: e("x"),
        b: e("t"),
        value: Target::Driven,
    });
    let r = b.solve();
    assert!(r.diagnostics.is_empty(), "{:#?}", r.diagnostics);
    let ci = b
        .sketch
        .constraints()
        .iter()
        .position(|k| k.span == length)
        .unwrap();
    let values: Vec<(usize, DimValue)> = r.driven.iter().map(|d| (d.constraint, d.value.clone())).collect();
    assert_eq!(
        values,
        vec![
            (ci, DimValue::Length(Nm(5 * MM))),
            (
                ci + 1,
                DimValue::Ratio(Decimal::try_new(2_500_000_000, 9).unwrap())
            ),
            (ci + 2, DimValue::Angle(Angle(0))),
        ]
    );
}

#[test]
fn a_circle_centered_on_a_line_becomes_tangent_on_its_left() {
    let mut b = Build::new();
    b.add("g", line(p(0, 0), Dir::EAST)).add("c", circle(3, 0, 2));
    b.c(K::Fixed(e("g")));
    b.c(K::Tangent(e("g"), e("c")));
    b.c(K::Radius {
        of: e("c"),
        value: mm(2),
    });
    let r = b.solve();
    assert!(r.is_solved(), "{:#?}", r.diagnostics);
    match r.entity("c") {
        Some(Entity::Circle(c)) => assert_eq!(c.center, p(3, 2)),
        other => panic!("{other:?}"),
    }
}

#[test]
fn tangent_circles_stay_inside_when_they_start_inside() {
    let mut b = Build::new();
    b.add("big", circle(0, 0, 10)).add("small", circle(3, 0, 2));
    b.c(K::Fixed(e("big")));
    b.c(K::Radius {
        of: e("small"),
        value: mm(2),
    });
    b.c(K::DistY {
        a: Ref::anchor("big", AnchorRole::Center),
        b: Ref::anchor("small", AnchorRole::Center),
        value: mm(0),
    });
    b.c(K::Tangent(e("big"), e("small")));
    let r = b.solve();
    assert!(r.is_solved(), "{:#?}", r.diagnostics);
    match r.entity("small") {
        Some(Entity::Circle(c)) => assert_eq!(c.center, p(8, 0)),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_steep_turn_converges_through_rejected_steps() {
    let mut b = Build::new();
    b.add("x", line(p(0, 0), Dir::EAST))
        .add("s", seg(p(0, 0), Point2::new(Nm(10 * MM), Nm(100_000))));
    b.c(K::Fixed(e("x")));
    b.c(K::Fixed(Ref::anchor("s", AnchorRole::Start)));
    b.c(K::Length {
        of: e("s"),
        value: mm(10),
    });
    b.c(K::Angle {
        a: e("x"),
        b: e("s"),
        value: Target::Equal(Angle(170_000_000)),
    });
    let r = b.solve();
    assert!(r.is_solved(), "{:#?}", r.diagnostics);
    let end = match r.entity("s") {
        Some(Entity::Segment(s)) => s.end,
        other => panic!("{other:?}"),
    };
    let a = 170f64.to_radians();
    let want = (10.0 * a.cos() * 1e6, 10.0 * a.sin() * 1e6);
    assert!(
        (end.x.0 as f64 - want.0).abs() <= 1.0 && (end.y.0 as f64 - want.1).abs() <= 1.0,
        "{end:?}"
    );
}

#[test]
fn solution_from_sketch_has_every_entity() {
    let mut b = Build::new();
    b.add("a", point(1, 2)).add("s", seg(p(0, 0), p(1, 1)));
    let s = Solution::from_sketch(&b.sketch);
    assert_eq!(s.entities.len(), 2);
    assert_eq!(s.get("a"), Some(&point(1, 2)));
    assert_eq!(s.get("s"), Some(&seg(p(0, 0), p(1, 1))));
}
