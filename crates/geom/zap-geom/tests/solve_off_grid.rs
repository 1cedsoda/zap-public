//! Geometry whose solution is not on the nanometer grid: the write-back rounds it, and solving the stored
//! result again must change nothing. Also the constraint semantics the review found wrong.

// Helpers outside `#[test]` functions unwrap and panic on fixtures that are wrong by construction.
#![allow(clippy::unwrap_used, clippy::panic)]

use proptest::prelude::*;
use zap_base::diag::{FileId, Span};
use zap_base::num::{Angle, Nm, Point2};
use zap_geom::sketch::{
    AnchorRole, Circle, Constraint, ConstraintKind, Dir, Entity, Line, Point, Polygon, Ref, Segment, Sketch,
    Target,
};
use zap_geom::solve::{Solution, SolveOptions, SolveResult, codes, solve};

const MM: i64 = 1_000_000;

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * MM), Nm(y * MM))
}

fn nm(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

struct Build {
    sketch: Sketch,
    next: u32,
}

impl Build {
    fn new() -> Build {
        Build {
            sketch: Sketch::new(),
            next: 0,
        }
    }

    fn add(&mut self, name: &str, entity: Entity) -> &mut Build {
        self.next += 10;
        self.sketch
            .add(name, entity, Span::new(FileId(0), self.next, self.next + 1))
            .unwrap();
        self
    }

    fn c(&mut self, kind: ConstraintKind) {
        self.next += 10;
        let s = Span::new(FileId(0), self.next, self.next + 1);
        self.sketch.constrain(Constraint::new(kind, s));
    }

    fn solve(&self) -> SolveResult {
        assert!(self.sketch.validate().is_empty(), "{:?}", self.sketch.validate());
        solve(&self.sketch, &Solution::new(), &SolveOptions::default())
    }
}

fn e(name: &str) -> Ref {
    Ref::entity(name)
}

fn a(name: &str, role: AnchorRole) -> Ref {
    Ref::anchor(name, role)
}

fn no_errors(r: &SolveResult) {
    let errors: Vec<_> = r.diagnostics.errors().collect();
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(r.is_solved(), "{:?}", r.subsystems);
}

fn at(r: &SolveResult, name: &str) -> Point2 {
    match r.entity(name) {
        Some(Entity::Point(x)) => x.at,
        other => panic!("{name}: {other:?}"),
    }
}

fn ends(r: &SolveResult, name: &str) -> (Point2, Point2) {
    match r.entity(name) {
        Some(Entity::Segment(s)) => (s.start, s.end),
        other => panic!("{name}: {other:?}"),
    }
}

/// Solves again from the result and asserts that nothing moves and nothing iterates.
fn resolves_unchanged(b: &Build, first: &SolveResult) {
    let again = solve(&b.sketch, &first.solution, &SolveOptions::default());
    no_errors(&again);
    assert_eq!(again.solution, first.solution);
    assert!(
        again.subsystems.iter().all(|s| s.iterations == 0),
        "{:?}",
        again.subsystems
    );
}

/// An equilateral triangle with a horizontal base: the apex is at an irrational height.
fn triangle() -> Build {
    let mut b = Build::new();
    b.add("ab", Entity::Segment(Segment::new(p(0, 0), p(10, 0))))
        .add("bc", Entity::Segment(Segment::new(p(10, 0), p(5, 8))))
        .add("ca", Entity::Segment(Segment::new(p(5, 8), p(0, 0))));
    b.c(ConstraintKind::At {
        point: a("ab", AnchorRole::Start),
        at: p(0, 0),
    });
    b.c(ConstraintKind::Horizontal(e("ab")));
    for (x, y) in [("ab", "bc"), ("bc", "ca"), ("ca", "ab")] {
        b.c(ConstraintKind::Coincident(
            a(x, AnchorRole::End),
            a(y, AnchorRole::Start),
        ));
    }
    for s in ["ab", "bc", "ca"] {
        b.c(ConstraintKind::Length {
            of: e(s),
            value: Target::Equal(Nm(10 * MM)),
        });
    }
    b
}

#[test]
fn an_off_grid_solution_solves_again_without_moving() {
    let b = triangle();
    let r = b.solve();
    no_errors(&r);
    let (_, apex) = ends(&r, "bc");
    // 10 mm · sin 60° = 8.660254037… mm
    assert_eq!(apex, nm(5 * MM, 8_660_254));
    resolves_unchanged(&b, &r);
}

#[test]
fn fixing_a_rounded_solution_is_no_conflict() {
    let solved = triangle().solve();
    let mut b = Build::new();
    for s in ["ab", "bc", "ca"] {
        b.add(s, solved.entity(s).unwrap().clone());
    }
    for s in ["ab", "bc", "ca"] {
        b.c(ConstraintKind::Fixed(e(s)));
        b.c(ConstraintKind::Length {
            of: e(s),
            value: Target::Equal(Nm(10 * MM)),
        });
    }
    b.c(ConstraintKind::Coincident(
        a("bc", AnchorRole::End),
        a("ca", AnchorRole::Start),
    ));
    let r = b.solve();
    no_errors(&r);
    assert!(!r.diagnostics.iter().any(|d| d.code == codes::CONFLICT));
}

#[test]
fn pinning_the_through_point_of_a_line_slides_it_without_turning() {
    let mut b = Build::new();
    b.add(
        "l",
        Entity::Line(Line {
            through: p(0, 0),
            dir: Dir::EAST,
        }),
    );
    b.c(ConstraintKind::At {
        point: a("l", AnchorRole::Origin),
        at: p(5, 0),
    });
    let r = b.solve();
    no_errors(&r);
    assert_eq!(
        r.entity("l"),
        Some(&Entity::Line(Line {
            through: p(5, 0),
            dir: Dir::EAST,
        }))
    );
    // The slide is no degree of freedom; the direction and the offset across are.
    let dof = r.dof.iter().find(|d| d.name == "l").unwrap();
    assert_eq!(dof.remaining, Some(1));
}

#[test]
fn clearance_to_a_circle_pushes_a_point_out_of_the_disc() {
    let mut b = Build::new();
    b.add(
        "pad",
        Entity::Circle(Circle {
            center: p(0, 0),
            radius: Nm(MM),
        }),
    )
    .add("via", Entity::Point(Point { at: nm(0, 100_000) }));
    b.c(ConstraintKind::Fixed(e("pad")));
    b.c(ConstraintKind::Clearance {
        a: e("via"),
        b: e("pad"),
        value: Target::AtLeast(Nm(200_000)),
    });
    let r = b.solve();
    no_errors(&r);
    let v = at(&r, "via");
    let d2 = i128::from(v.x.0).pow(2) + i128::from(v.y.0).pow(2);
    assert!(d2 >= i128::from(1_200_000 - 1i64).pow(2), "{v:?}");
}

#[test]
fn a_point_on_an_outline_stays_on_the_chosen_edge() {
    let square = Polygon::new(vec![p(0, 0), p(10, 0), p(10, 10), p(0, 10)]);
    let mut b = Build::new();
    b.add("sq", Entity::Polygon(square)).add(
        "q",
        Entity::Point(Point {
            at: nm(10_500_000, -3 * MM),
        }),
    );
    b.c(ConstraintKind::Fixed(e("sq")));
    b.c(ConstraintKind::On {
        point: e("q"),
        curve: e("sq"),
    });
    let r = b.solve();
    no_errors(&r);
    let q = at(&r, "q");
    // The nearest point of the outline is its corner; the carrier lines of both edges would allow points
    // outside the square.
    assert!((q.x.0 - 10 * MM).abs() <= 1 && q.y.0.abs() <= 1, "{q:?}");
}

#[test]
fn an_angle_bound_compares_the_directed_angle_as_a_number() {
    let mut b = Build::new();
    let back = Segment::new(p(0, 0), p(-100, -2));
    b.add("east", Entity::Segment(Segment::new(p(0, 0), p(10, 0))))
        .add("back", Entity::Segment(back));
    // The measure is about −178.9°, which is at most 170°.
    b.c(ConstraintKind::Angle {
        a: e("east"),
        b: e("back"),
        value: Target::AtMost(Angle(170_000_000)),
    });
    let r = b.solve();
    no_errors(&r);
    assert_eq!(ends(&r, "back"), (back.start, back.end));
    assert!(r.subsystems.iter().all(|s| s.iterations == 0));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// A point at an off-grid distance and direction from a pinned point: the result is within the
    /// rounding of the target, and the stored result solves again unchanged.
    #[test]
    fn distances_off_the_grid_round_trip(
        ax in -50_000_000i64..50_000_000,
        ay in -50_000_000i64..50_000_000,
        dx in -20_000_000i64..20_000_000,
        dy in -20_000_000i64..20_000_000,
        dist in 1_000i64..30_000_000,
    ) {
        prop_assume!(dx.abs() + dy.abs() > 10_000);
        let mut b = Build::new();
        b.add("a", Entity::Point(Point { at: nm(ax, ay) }))
            .add("b", Entity::Point(Point { at: nm(ax + dx, ay + dy) }));
        b.c(ConstraintKind::At { point: e("a"), at: nm(ax, ay) });
        b.c(ConstraintKind::Dist { a: e("a"), b: e("b"), value: Target::Equal(Nm(dist)) });
        let r = b.solve();
        no_errors(&r);
        let q = at(&r, "b");
        let got = ((q.x.0 - ax) as f64).hypot((q.y.0 - ay) as f64);
        prop_assert!((got - dist as f64).abs() <= 1.0, "{got} vs {dist}");
        resolves_unchanged(&b, &r);
    }
}

#[test]
fn a_point_on_an_arc_lands_on_the_arc_not_on_its_missing_part() {
    use zap_geom::sketch::Arc;
    let mut b = Build::new();
    // A quarter arc of radius 5 mm in the first quadrant; the point starts beside its missing part.
    b.add(
        "arc",
        Entity::Arc(Arc {
            center: nm(0, 0),
            radius: Nm(5 * MM),
            start: zap_base::num::Angle(0),
            sweep: zap_base::num::Angle(90_000_000),
        }),
    );
    b.add(
        "q",
        Entity::Point(Point {
            at: nm(-4 * MM, -3 * MM),
        }),
    );
    b.c(ConstraintKind::Fixed(e("arc")));
    b.c(ConstraintKind::On {
        point: e("q"),
        curve: e("arc"),
    });
    let r = b.solve();
    no_errors(&r);
    let q = at(&r, "q");
    let radius = ((q.x.0 as f64).powi(2) + (q.y.0 as f64).powi(2)).sqrt();
    assert!((radius - 5e6).abs() < 2.0, "{q:?}");
    // Within the sweep: the first quadrant (an end at most).
    assert!(q.x.0 >= -2 && q.y.0 >= -2, "{q:?}");
}
