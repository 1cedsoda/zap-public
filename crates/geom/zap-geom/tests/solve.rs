// Helpers outside `#[test]` functions unwrap and panic on fixtures that are wrong by construction.
#![allow(clippy::unwrap_used, clippy::panic)]

use zap_base::diag::{FileId, Severity, Span};
use zap_base::num::{Angle, Nm, Point2, Vec2};
use zap_geom::sketch::{
    AnchorRole, Axis, Circle, Constraint, ConstraintKind, Dir, Entity, Line, Pattern, Point, Rect, Ref,
    Segment, Sketch, Target,
};
use zap_geom::solve::{EntityDof, Solution, SolveOptions, SolveResult, Status, codes, solve};

const MM: i64 = 1_000_000;

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * MM), Nm(y * MM))
}

fn span(start: u32) -> Span {
    Span::new(FileId(0), start, start + 1)
}

fn point(x: i64, y: i64) -> Entity {
    Entity::Point(Point { at: p(x, y) })
}

fn seg(a: Point2, b: Point2) -> Entity {
    Entity::Segment(Segment::new(a, b))
}

fn mm(v: i64) -> Target<Nm> {
    Target::Equal(Nm(v * MM))
}

fn e(name: &str) -> Ref {
    Ref::entity(name)
}

fn a(name: &str, role: AnchorRole) -> Ref {
    Ref::anchor(name, role)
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
        self.sketch.add(name, entity, span(self.next)).unwrap();
        self
    }

    /// Adds a constraint and returns its span.
    fn c(&mut self, kind: ConstraintKind) -> Span {
        self.next += 10;
        let s = span(self.next);
        self.sketch.constrain(Constraint::new(kind, s));
        s
    }

    fn solve(&self) -> SolveResult {
        assert!(self.sketch.validate().is_empty(), "{:?}", self.sketch.validate());
        solve(&self.sketch, &Solution::new(), &SolveOptions::default())
    }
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

fn circle(r: &SolveResult, name: &str) -> Circle {
    match r.entity(name) {
        Some(Entity::Circle(c)) => *c,
        other => panic!("{name}: {other:?}"),
    }
}

fn codes_of(r: &SolveResult) -> Vec<&'static str> {
    r.diagnostics.iter().map(|d| d.code.as_str()).collect()
}

fn no_errors(r: &SolveResult) {
    let errors: Vec<_> = r.diagnostics.errors().collect();
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(r.is_solved(), "{:?}", r.subsystems);
}

fn rectangle() -> Build {
    let mut b = Build::new();
    b.add("ab", seg(p(0, 0), p(38, 1)))
        .add("bc", seg(p(37, 2), p(39, 22)))
        .add("cd", seg(p(39, 21), p(1, 19)))
        .add("da", seg(p(2, 18), p(0, 1)));
    for (x, y) in [("ab", "bc"), ("bc", "cd"), ("cd", "da"), ("da", "ab")] {
        b.c(ConstraintKind::Coincident(
            a(x, AnchorRole::End),
            a(y, AnchorRole::Start),
        ));
    }
    b.c(ConstraintKind::Horizontal(e("ab")));
    b.c(ConstraintKind::Horizontal(e("cd")));
    b.c(ConstraintKind::Vertical(e("bc")));
    b.c(ConstraintKind::Vertical(e("da")));
    b.c(ConstraintKind::Length {
        of: e("ab"),
        value: mm(40),
    });
    b.c(ConstraintKind::Length {
        of: e("bc"),
        value: mm(20),
    });
    b.c(ConstraintKind::Fixed(a("ab", AnchorRole::Start)));
    b
}

#[test]
fn rectangle_with_dimensions() {
    let r = rectangle().solve();
    no_errors(&r);
    assert_eq!(ends(&r, "ab"), (p(0, 0), p(40, 0)));
    assert_eq!(ends(&r, "bc"), (p(40, 0), p(40, 20)));
    assert_eq!(ends(&r, "cd"), (p(40, 20), p(0, 20)));
    assert_eq!(ends(&r, "da"), (p(0, 20), p(0, 0)));
    assert_eq!(r.subsystems.len(), 1);
    assert_eq!(r.subsystems[0].dof, 0);
    assert!(r.dof.iter().all(|d| d.remaining == Some(0)), "{:?}", r.dof);
    assert!(!codes_of(&r).contains(&codes::UNDER_CONSTRAINED.as_str()));
}

#[test]
fn symmetric_points_about_a_fixed_axis() {
    let mut b = Build::new();
    b.add(
        "axis",
        Entity::Line(Line {
            through: p(0, 0),
            dir: Dir::NORTH,
        }),
    )
    .add("l", point(-4, 2))
    .add("r", point(6, 1));
    b.c(ConstraintKind::Fixed(e("axis")));
    b.c(ConstraintKind::At {
        point: e("l"),
        at: p(-5, 3),
    });
    b.c(ConstraintKind::Symmetric {
        a: e("l"),
        b: e("r"),
        about: e("axis"),
    });
    let r = b.solve();
    no_errors(&r);
    assert_eq!(at(&r, "l"), p(-5, 3));
    assert_eq!(at(&r, "r"), p(5, 3));
    assert_eq!(r.entity("axis"), b.sketch.get("axis").map(|s| &s.entity));
}

#[test]
fn circle_tangent_to_a_line_moves_only_what_it_must() {
    let mut b = Build::new();
    b.add(
        "ground",
        Entity::Line(Line {
            through: p(0, 0),
            dir: Dir::EAST,
        }),
    )
    .add(
        "c",
        Entity::Circle(Circle {
            center: p(3, 7),
            radius: Nm(5 * MM),
        }),
    );
    b.c(ConstraintKind::Fixed(e("ground")));
    b.c(ConstraintKind::Tangent(e("ground"), e("c")));
    b.c(ConstraintKind::Radius {
        of: e("c"),
        value: mm(5),
    });
    let r = b.solve();
    no_errors(&r);
    let c = circle(&r, "c");
    assert_eq!(c.center, p(3, 5));
    assert_eq!(c.radius, Nm(5 * MM));
    // The center can still slide along the line.
    let dof = r.dof.iter().find(|d| d.name == "c").unwrap();
    assert_eq!(dof.remaining, Some(1));
}

#[test]
fn distance_chain_on_a_common_line() {
    let mut b = Build::new();
    b.add("p0", point(0, 0))
        .add("p1", point(9, 1))
        .add("p2", point(21, -1))
        .add("p3", point(29, 2));
    b.c(ConstraintKind::Fixed(e("p0")));
    for (x, y) in [("p0", "p1"), ("p1", "p2"), ("p2", "p3")] {
        b.c(ConstraintKind::Dist {
            a: e(x),
            b: e(y),
            value: mm(10),
        });
    }
    b.c(ConstraintKind::Align {
        axis: Axis::Y,
        refs: vec![e("p0"), e("p1"), e("p2"), e("p3")],
    });
    let r = b.solve();
    no_errors(&r);
    assert_eq!(at(&r, "p1"), p(10, 0));
    assert_eq!(at(&r, "p2"), p(20, 0));
    assert_eq!(at(&r, "p3"), p(30, 0));
}

#[test]
fn linear_and_circular_patterns() {
    let mut b = Build::new();
    let ring = |x: i64, y: i64, r: i64| {
        Entity::Circle(Circle {
            center: p(x, y),
            radius: Nm(r * MM),
        })
    };
    b.add("c0", ring(0, 0, 1))
        .add("c1", ring(4, 1, 2))
        .add("c2", ring(11, 0, 1));
    b.add("q0", point(10, 0))
        .add("q1", point(1, 9))
        .add("q2", point(-9, 1));
    b.c(ConstraintKind::Fixed(e("c0")));
    b.c(ConstraintKind::Fixed(e("q0")));
    b.c(ConstraintKind::Pattern {
        items: vec![e("c0"), e("c1"), e("c2")],
        pattern: Pattern::Linear {
            step: Vec2::new(Nm(5 * MM), Nm(0)),
        },
    });
    b.c(ConstraintKind::Pattern {
        items: vec![e("q0"), e("q1"), e("q2")],
        pattern: Pattern::Circular {
            center: Ref::point(p(0, 0)),
            step: Angle::RIGHT,
        },
    });
    let r = b.solve();
    no_errors(&r);
    assert_eq!(
        circle(&r, "c1"),
        Circle {
            center: p(5, 0),
            radius: Nm(MM)
        }
    );
    assert_eq!(
        circle(&r, "c2"),
        Circle {
            center: p(10, 0),
            radius: Nm(MM)
        }
    );
    assert_eq!(at(&r, "q1"), p(0, 10));
    assert_eq!(at(&r, "q2"), p(-10, 0));
    assert_eq!(r.subsystems.len(), 2, "two independent patterns");
}

#[test]
fn unrelated_geometry_does_not_move() {
    let mut b = rectangle();
    let odd = Point2::new(Nm(123_456_789), Nm(-987_654_321));
    b.add("loose", Entity::Point(Point { at: odd }));
    b.add("tag", Entity::Rect(Rect::new(p(70, 70), Nm(3 * MM), Nm(MM))));
    b.add("half", point(50, 50)).add("anchor", point(60, 60));
    b.c(ConstraintKind::Fixed(e("anchor")));
    b.c(ConstraintKind::DistX {
        a: e("anchor"),
        b: e("half"),
        value: mm(-7),
    });
    // The previous solution moved `tag`; the solve keeps that, not the sketch's value.
    let mut previous = Solution::from_sketch(&b.sketch);
    let moved_tag = Entity::Rect(Rect::new(p(71, 72), Nm(3 * MM), Nm(MM)));
    previous.entities.insert("tag".into(), moved_tag.clone());
    let r = solve(&b.sketch, &previous, &SolveOptions::default());
    no_errors(&r);
    assert_eq!(at(&r, "loose"), odd);
    assert_eq!(r.entity("tag"), Some(&moved_tag));
    // Only x is constrained; y keeps its value exactly.
    assert_eq!(at(&r, "half"), p(53, 50));
    assert_eq!(ends(&r, "ab"), (p(0, 0), p(40, 0)));
}

#[test]
fn conflicting_dimensions_are_reported_with_both_constraints() {
    let mut b = Build::new();
    b.add("a", point(0, 0)).add("b", point(12, 0));
    b.c(ConstraintKind::Fixed(e("a")));
    let first = b.c(ConstraintKind::Dist {
        a: e("a"),
        b: e("b"),
        value: mm(10),
    });
    b.c(ConstraintKind::DistY {
        a: e("a"),
        b: e("b"),
        value: mm(0),
    });
    let second = b.c(ConstraintKind::Dist {
        a: e("a"),
        b: e("b"),
        value: mm(20),
    });
    let r = b.solve();
    assert!(!r.is_solved());
    assert_eq!(r.subsystems[0].status, Status::Conflict);
    let conflicts: Vec<_> = r
        .diagnostics
        .iter()
        .filter(|d| d.code == codes::CONFLICT)
        .collect();
    assert_eq!(conflicts.len(), 1, "{:#?}", r.diagnostics);
    let d = conflicts[0];
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.span, first);
    let labelled: Vec<Span> = d.labels.iter().map(|l| l.span).collect();
    assert_eq!(
        labelled,
        vec![second],
        "only the two distances, not the consistent dist_y"
    );
    // A failed subsystem keeps its start values.
    assert_eq!(at(&r, "b"), p(12, 0));
}

#[test]
fn redundant_equation_is_reported() {
    let mut b = Build::new();
    b.add("a", point(0, 0)).add("b", point(9, 0));
    b.c(ConstraintKind::Fixed(e("a")));
    b.c(ConstraintKind::Dist {
        a: e("a"),
        b: e("b"),
        value: mm(10),
    });
    let again = b.c(ConstraintKind::Dist {
        a: e("a"),
        b: e("b"),
        value: mm(10),
    });
    let r = b.solve();
    no_errors(&r);
    assert_eq!(at(&r, "b"), p(10, 0));
    let red: Vec<_> = r
        .diagnostics
        .iter()
        .filter(|d| d.code == codes::REDUNDANT)
        .collect();
    assert_eq!(red.len(), 1, "{:#?}", r.diagnostics);
    assert_eq!(red[0].span, again);
}

#[test]
fn under_constrained_entities_report_their_freedoms() {
    let mut b = Build::new();
    b.add("o", point(0, 0))
        .add("p", point(1, 1))
        .add("s", seg(p(5, 5), p(6, 6)));
    b.c(ConstraintKind::Fixed(e("o")));
    b.c(ConstraintKind::DistX {
        a: e("o"),
        b: e("p"),
        value: mm(3),
    });
    let r = b.solve();
    no_errors(&r);
    let dof = |n: &str| r.dof.iter().find(|d| d.name == n).cloned().unwrap();
    assert_eq!(
        dof("o"),
        EntityDof {
            name: "o".into(),
            total: 2,
            remaining: Some(0)
        }
    );
    assert_eq!(dof("p").remaining, Some(1));
    assert_eq!(dof("s").remaining, Some(4));
    let infos: Vec<_> = r
        .diagnostics
        .iter()
        .filter(|d| d.code == codes::UNDER_CONSTRAINED)
        .map(|d| (d.severity, d.path.clone()))
        .collect();
    assert_eq!(
        infos,
        vec![
            (Severity::Info, Some("p".to_string())),
            (Severity::Info, Some("s".to_string()))
        ]
    );
    assert_eq!(at(&r, "p"), p(3, 1));
}

#[test]
fn inequalities_hold_without_moving_satisfied_geometry() {
    let mut b = Build::new();
    b.add("a", point(0, 0))
        .add("b", point(8, 0))
        .add("c", point(0, 2));
    b.c(ConstraintKind::Fixed(e("a")));
    b.c(ConstraintKind::Dist {
        a: e("a"),
        b: e("b"),
        value: Target::AtMost(Nm(5 * MM)),
    });
    b.c(ConstraintKind::Dist {
        a: e("a"),
        b: e("c"),
        value: Target::AtLeast(Nm(MM)),
    });
    let r = b.solve();
    no_errors(&r);
    let bx = at(&r, "b");
    assert!((bx.x.0 - 5 * MM).abs() <= 1 && bx.y.0 == 0, "{bx:?}");
    assert_eq!(at(&r, "c"), p(0, 2));
}

#[test]
fn unsupported_constraints_are_left_out_with_a_warning() {
    let mut b = Build::new();
    b.add("r", Entity::Rect(Rect::new(p(0, 0), Nm(2 * MM), Nm(MM))))
        .add("q", point(5, 5));
    b.c(ConstraintKind::Dist {
        a: e("r"),
        b: e("q"),
        value: mm(1),
    });
    let r = b.solve();
    assert_eq!(codes_of(&r).first(), Some(&codes::UNSUPPORTED.as_str()));
    assert_eq!(at(&r, "q"), p(5, 5));
}

#[test]
fn solving_is_deterministic() {
    let b = rectangle();
    let one = b.solve();
    let two = b.solve();
    assert_eq!(one, two);
    assert_eq!(format!("{one:?}"), format!("{two:?}"));
    // Solving the solution again changes nothing.
    let again = solve(&b.sketch, &one.solution, &SolveOptions::default());
    assert_eq!(again.solution, one.solution);
    assert!(again.subsystems.iter().all(|s| s.iterations == 0));
}

#[test]
fn a_soft_objective_pulls_only_as_far_as_the_constraints_allow() {
    let mut b = Build::new();
    b.add("a", point(0, 0)).add("b", point(20, 3));
    b.c(ConstraintKind::Fixed(e("a")));
    b.c(ConstraintKind::Dist {
        a: e("a"),
        b: e("b"),
        value: Target::AtLeast(Nm(10 * MM)),
    });
    // Without the soft objective nothing forces `b` to move.
    let plain = b.solve();
    no_errors(&plain);
    assert_eq!(at(&plain, "b"), p(20, 3));
    let options = SolveOptions {
        soft: vec![zap_geom::solve::Soft {
            kind: ConstraintKind::Dist {
                a: e("a"),
                b: e("b"),
                value: Target::AtMost(Nm::ZERO),
            },
            weight: 1,
        }],
        ..SolveOptions::default()
    };
    let pulled = solve(&b.sketch, &Solution::new(), &options);
    no_errors(&pulled);
    let q = at(&pulled, "b");
    let d = ((q.x.0 as f64).powi(2) + (q.y.0 as f64).powi(2)).sqrt();
    assert!((d - 10.0 * MM as f64).abs() <= 2.0, "|ab| = {d} nm");
    assert_eq!(
        pulled,
        solve(&b.sketch, &Solution::new(), &options),
        "deterministic"
    );
}
