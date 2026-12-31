//! The rows of every constraint kind at hand-computed configurations, each checked against central
//! differences of the same rows (so the gradient the solve uses is the residual's).

// Helpers outside `#[test]` functions unwrap and panic on fixtures that are wrong by construction.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;

use crate::sketch::{
    AnchorRole, AnchorValue, Arc, Axis, Circle, ConstraintKind as K, Dir, EdgeSel, Ellipse, Entity, Line,
    Pattern, Point, Polygon, Polyline, Rect, Ref, Segment, Sketch, Slot, Target, TextBox,
};
use zap_base::diag::{FileId, Span};
use zap_base::num::{Angle, Decimal, Nm, Point2, Vec2};

use super::{Choices, Env, Out, Row, Unit, argmax, convex_sign, eval, seg_dist};
use crate::solve::ParamValue;
use crate::solve::ad::{Ad, P};
use crate::solve::model::Model;
use crate::solve::sym::{Ctx, Fail};

const E: bool = false;
const I: bool = true;

fn nm(v: f64) -> Nm {
    Nm((v * 1e6).round() as i64)
}

fn pt(x: f64, y: f64) -> Point2 {
    Point2::new(nm(x), nm(y))
}

fn deg(d: f64) -> Angle {
    Angle((d * 1e6).round() as i64)
}

fn rad(d: f64) -> f64 {
    d.to_radians()
}

fn point(x: f64, y: f64) -> Entity {
    Entity::Point(Point { at: pt(x, y) })
}

fn seg(x1: f64, y1: f64, x2: f64, y2: f64) -> Entity {
    Entity::Segment(Segment::new(pt(x1, y1), pt(x2, y2)))
}

fn line(x: f64, y: f64, dx: i64, dy: i64) -> Entity {
    Entity::Line(Line {
        through: pt(x, y),
        dir: Dir::new(dx, dy).unwrap(),
    })
}

fn circle(x: f64, y: f64, r: f64) -> Entity {
    Entity::Circle(Circle {
        center: pt(x, y),
        radius: nm(r),
    })
}

fn arc(x: f64, y: f64, r: f64, start: f64, sweep: f64) -> Entity {
    Entity::Arc(Arc {
        center: pt(x, y),
        radius: nm(r),
        start: deg(start),
        sweep: deg(sweep),
    })
}

fn rect_of(x: f64, y: f64, w: f64, h: f64, rot: f64, mirrored: bool) -> Rect {
    Rect {
        center: pt(x, y),
        width: nm(w),
        height: nm(h),
        rotation: deg(rot),
        mirrored,
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64, rot: f64) -> Entity {
    Entity::Rect(rect_of(x, y, w, h, rot, false))
}

fn polygon(outer: &[(f64, f64)]) -> Entity {
    Entity::Polygon(Polygon::new(outer.iter().map(|&(x, y)| pt(x, y)).collect()))
}

fn polyline(points: &[(f64, f64)]) -> Entity {
    Entity::Polyline(Polyline {
        points: points.iter().map(|&(x, y)| pt(x, y)).collect(),
    })
}

fn e(name: &str) -> Ref {
    Ref::entity(name)
}

fn an(name: &str, role: AnchorRole) -> Ref {
    Ref::anchor(name, role)
}

fn vec2(x: f64, y: f64) -> Vec2 {
    Vec2::new(nm(x), nm(y))
}

/// A sketch with every entity free, and parameter values.
struct Fx {
    sketch: Sketch,
    params: BTreeMap<String, ParamValue>,
}

fn fx(ents: Vec<(&str, Entity)>) -> Fx {
    let mut sketch = Sketch::new();
    for (i, (name, ent)) in ents.into_iter().enumerate() {
        let at = 10 * i as u32;
        sketch.add(name, ent, Span::new(FileId(0), at, at + 1)).unwrap();
    }
    Fx {
        sketch,
        params: BTreeMap::new(),
    }
}

fn run(fx: &Fx, m: &Model, x: &[f64], kind: &K, ch: &mut Choices) -> Result<Out, Fail> {
    ch.rewind();
    let mut env = Env {
        cx: Ctx {
            m,
            x,
            by_param: false,
        },
        params: &fx.params,
        ch,
    };
    let mut out = Out::default();
    eval(kind, &mut env, &mut out)?;
    Ok(out)
}

impl Fx {
    fn param(mut self, name: &str, v: ParamValue) -> Fx {
        self.params.insert(name.to_string(), v);
        self
    }

    /// The rows at the start values, after checking their gradients against central differences with the
    /// choices of the start replayed.
    fn out(&self, kind: &K) -> Result<Out, Fail> {
        let m = Model::build(&self.sketch, &BTreeMap::new(), &|_| false);
        let x0 = m.x0();
        let mut ch = Choices::default();
        let out = run(self, &m, &x0, kind, &mut ch)?;
        let h = 1e-6;
        for j in 0..x0.len() {
            let at = |d: f64| {
                let mut x = x0.clone();
                x[j] += d;
                let mut c = ch.clone();
                run(self, &m, &x, kind, &mut c).unwrap()
            };
            let (hi, lo) = (at(h), at(-h));
            assert_eq!(hi.rows.len(), out.rows.len(), "{}: rows changed", kind.name());
            for (k, r) in out.rows.iter().enumerate() {
                let fd = (hi.rows[k].ad.v - lo.rows[k].ad.v) / (2.0 * h);
                let g =
                    r.ad.d
                        .iter()
                        .find(|(v, _)| *v as usize == j)
                        .map_or(0.0, |(_, g)| *g);
                assert!(
                    (fd - g).abs() <= 1e-6 * (1.0 + g.abs()),
                    "{}: row {k}, d/dx{j} = {g}, finite difference {fd}",
                    kind.name()
                );
            }
        }
        Ok(out)
    }

    fn rows(&self, kind: &K) -> Vec<(f64, bool)> {
        match self.out(kind) {
            Ok(out) => out.rows.iter().map(|r| (r.ad.v, r.ineq)).collect(),
            Err(f) => panic!("{}: {f:?}", kind.name()),
        }
    }

    fn check(&self, kind: K, want: &[(f64, bool)]) {
        let got = self.rows(&kind);
        let ok = got.len() == want.len()
            && got
                .iter()
                .zip(want)
                .all(|(g, w)| (g.0 - w.0).abs() <= 1e-9 && g.1 == w.1);
        assert!(ok, "{}: rows {got:?}, want {want:?}", kind.name());
    }

    fn unsupported(&self, kind: K) {
        match self.out(&kind) {
            Err(Fail::Unsupported(_)) => {}
            other => panic!("{}: {other:?}, want unsupported", kind.name()),
        }
    }

    fn driven(&self, kind: K) -> (f64, Unit) {
        let out = self.out(&kind).unwrap();
        assert!(out.rows.is_empty());
        out.driven.unwrap()
    }
}

fn eqs(v: &[f64]) -> Vec<(f64, bool)> {
    v.iter().map(|&v| (v, E)).collect()
}

fn ineqs(v: &[f64]) -> Vec<(f64, bool)> {
    v.iter().map(|&v| (v, I)).collect()
}

#[test]
fn position_constraints() {
    let f = fx(vec![
        ("a", point(1.0, 2.0)),
        ("b", point(4.0, 6.0)),
        ("s", seg(0.0, 0.0, 4.0, 2.0)),
        ("c1", circle(1.0, 2.0, 1.0)),
        ("c2", circle(4.0, 6.0, 2.0)),
    ]);
    f.check(K::Coincident(e("a"), e("b")), &eqs(&[-3.0, -4.0]));
    f.check(
        K::At {
            point: e("a"),
            at: pt(3.0, 5.0),
        },
        &eqs(&[-2.0, -3.0]),
    );
    f.check(
        K::Midpoint {
            point: e("a"),
            of: e("s"),
        },
        &eqs(&[-1.0, 1.0]),
    );
    f.check(K::Concentric(e("c1"), e("c2")), &eqs(&[-3.0, -4.0]));
}

#[test]
fn on_lines_circles_and_outlines() {
    let f = fx(vec![
        ("q", point(3.0, 4.0)),
        ("l", line(0.0, 1.0, 3, 4)),
        ("c", circle(0.0, 0.0, 2.0)),
        ("chain", polyline(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0)])),
        (
            "el",
            Entity::Ellipse(Ellipse {
                center: pt(0.0, 0.0),
                rx: nm(2.0),
                ry: nm(1.0),
                rotation: Angle::ZERO,
            }),
        ),
        ("beyond", point(6.0, 6.0)),
        ("below", point(1.0, -1.0)),
        ("right", point(5.0, 2.0)),
    ]);
    let on = |p: &str, c: &str| K::On {
        point: e(p),
        curve: e(c),
    };
    // u = (0.6, 0.8), q − p = (3, 3).
    f.check(on("q", "l"), &eqs(&[-0.6]));
    f.check(on("q", "c"), &eqs(&[3.0]));
    // The nearest edge is chosen, and the point is held within it.
    f.check(on("right", "chain"), &[(-1.0, E), (-2.0, I), (-2.0, I)]);
    f.check(on("beyond", "chain"), &[(-2.0, E), (-6.0, I), (2.0, I)]);
    f.check(on("below", "chain"), &[(-1.0, E), (-1.0, I), (-3.0, I)]);
    f.unsupported(on("q", "el"));
}

#[test]
fn fixed_anchors_hold_their_start() {
    let f = fx(vec![
        ("s", seg(0.0, 0.0, 3.0, 4.0)),
        // Unturned, so its edges in the sketch (whole nanometers) are exactly the solver's.
        ("r", rect(1.0, 1.0, 4.0, 2.0, 0.0)),
        ("c", circle(0.0, 0.0, 1.0)),
    ]);
    f.check(K::Fixed(an("s", AnchorRole::End)), &eqs(&[0.0, 0.0]));
    f.check(K::Fixed(an("s", AnchorRole::Dir)), &eqs(&[0.0]));
    f.check(K::Fixed(an("s", AnchorRole::AxisX)), &eqs(&[0.0, 0.0]));
    f.check(
        K::Fixed(an("r", AnchorRole::Edge(EdgeSel::Top, None))),
        &eqs(&[0.0; 4]),
    );
    f.check(K::Fixed(e("s")), &[]);
    f.check(K::Fixed(Ref::Value(AnchorValue::Point(pt(1.0, 1.0)))), &[]);
}

#[test]
fn direction_constraints() {
    let f = fx(vec![
        ("s", seg(0.0, 0.0, 3.0, 4.0)),
        ("h", seg(1.0, 1.0, 5.0, 1.0)),
        ("l", line(0.0, 0.0, 1, 0)),
        ("t", seg(1.0, 2.0, 4.0, 6.0)),
        ("r", rect(1.0, 1.0, 4.0, 2.0, 0.0)),
    ]);
    f.check(K::Horizontal(e("s")), &eqs(&[0.8]));
    f.check(K::Vertical(e("s")), &eqs(&[0.6]));
    f.check(K::Parallel(e("s"), e("h")), &eqs(&[-0.8]));
    f.check(K::Perpendicular(e("s"), e("h")), &eqs(&[0.6]));
    f.check(K::Collinear(e("l"), e("t")), &eqs(&[0.8, 2.0]));
    // An edge (a segment value) and an axis (a line value) as operands.
    let bottom = an("r", AnchorRole::Edge(EdgeSel::Bottom, None));
    f.check(K::Parallel(bottom, e("s")), &eqs(&[0.8]));
    f.check(
        K::Collinear(an("h", AnchorRole::AxisX), e("t")),
        &eqs(&[0.8, 1.0]),
    );
    let r = f.rows(&K::Horizontal(e("s")));
    assert_eq!(r.len(), 1);
    let out = f.out(&K::Horizontal(e("s"))).unwrap();
    assert_eq!(out.rows[0].unit, Unit::Ang);
    assert!((out.rows[0].tol - 1e-10).abs() <= 0.0);
    let out = f
        .out(&K::Coincident(an("s", AnchorRole::End), an("t", AnchorRole::End)))
        .unwrap();
    assert_eq!(out.rows[0].unit, Unit::Len);
    assert!((out.rows[0].tol - 1e-7).abs() <= 0.0);
}

#[test]
fn tangency_picks_the_side_and_the_kind_at_the_start() {
    let f = fx(vec![
        ("l", line(0.0, 0.0, 1, 0)),
        ("above", circle(3.0, 5.0, 2.0)),
        ("under", circle(3.0, -5.0, 2.0)),
        ("o", circle(0.0, 0.0, 2.0)),
        ("apart", circle(5.0, 0.0, 1.0)),
        ("big", circle(0.0, 0.0, 5.0)),
        ("small_in", circle(1.0, 0.0, 2.0)),
        ("big_in", circle(1.0, 0.0, 5.0)),
        ("m", line(0.0, 1.0, 1, 0)),
        ("r4", circle(0.0, 10.0, 4.0)),
        ("r05", circle(7.0, 10.0, 0.5)),
        ("r5", circle(0.0, 20.0, 5.0)),
        ("r1", circle(3.0, 20.0, 1.0)),
        ("t2", circle(0.0, 30.0, 2.0)),
        ("t1", circle(2.0, 30.0, 1.0)),
    ]);
    f.check(K::Tangent(e("l"), e("above")), &eqs(&[3.0]));
    f.check(K::Tangent(e("under"), e("l")), &eqs(&[3.0]));
    // External: |d − (r1 + r2)| = 2 < |d − |r1 − r2|| = 4.
    f.check(K::Tangent(e("o"), e("apart")), &eqs(&[2.0]));
    // Internal, either circle the larger one.
    f.check(K::Tangent(e("big"), e("small_in")), &eqs(&[-2.0]));
    f.check(K::Tangent(e("o"), e("big_in")), &eqs(&[-2.0]));
    // Nearer external (|7 − 4.5| = 2.5) than internal (|7 − 3.5| = 3.5).
    f.check(K::Tangent(e("r4"), e("r05")), &eqs(&[2.5]));
    // Nearer internal (|3 − 4| = 1) than external (|3 − 6| = 3).
    f.check(K::Tangent(e("r5"), e("r1")), &eqs(&[-1.0]));
    // A tie is external.
    f.check(K::Tangent(e("t2"), e("t1")), &eqs(&[-1.0]));
    f.unsupported(K::Tangent(e("l"), e("m")));
}

#[test]
fn angle_targets() {
    // −10°, as far as whole nanometers allow.
    let (dx, dy) = (
        nm(10f64.to_radians().cos() * 5.0),
        nm(-10f64.to_radians().sin() * 5.0),
    );
    let (dx, dy) = (dx.0 as f64 / 1e6, dy.0 as f64 / 1e6);
    let f = fx(vec![
        ("x", seg(0.0, 0.0, 1.0, 0.0)),
        ("s", seg(0.0, 0.0, 3.0, 4.0)),
        ("down", seg(0.0, 0.0, dx, dy)),
    ])
    .param("a30", ParamValue::Angle(deg(30.0)))
    .param("len", ParamValue::Length(nm(1.0)));
    let m = 0.8f64.atan2(0.6);
    let angle = |value| K::Angle {
        a: e("x"),
        b: e("s"),
        value,
    };
    f.check(angle(Target::Equal(deg(30.0))), &eqs(&[m - rad(30.0)]));
    f.check(angle(Target::AtMost(deg(30.0))), &ineqs(&[m - rad(30.0)]));
    f.check(angle(Target::AtLeast(deg(30.0))), &ineqs(&[rad(30.0) - m]));
    f.check(
        angle(Target::Between(deg(10.0), deg(40.0))),
        &ineqs(&[rad(10.0) - m, m - rad(40.0)]),
    );
    f.check(angle(Target::Param("a30".into())), &eqs(&[m - rad(30.0)]));
    let (v, unit) = f.driven(angle(Target::Driven));
    assert!((v - m).abs() <= 1e-12 && unit == Unit::Ang);
    // A parameter of the wrong kind or none at all.
    assert_eq!(
        f.out(&angle(Target::Param("len".into()))).err(),
        Some(Fail::MissingParam("len".into()))
    );
    assert_eq!(
        f.out(&angle(Target::Param("nope".into()))).err(),
        Some(Fail::MissingParam("nope".into()))
    );
    // Equality compares modulo a turn: −10° is 350°; a bound compares the number.
    let down = |value| K::Angle {
        a: e("x"),
        b: e("down"),
        value,
    };
    let r = f.rows(&down(Target::Equal(deg(350.0))));
    assert!(r[0].0.abs() <= 1e-6, "{r:?}");
    f.check(
        down(Target::AtMost(deg(350.0))),
        &ineqs(&[dy.atan2(dx) - rad(350.0)]),
    );
}

#[test]
fn distances_between_kinds_of_operands() {
    let f = fx(vec![
        ("o", point(0.0, 0.0)),
        ("p", point(3.0, 4.0)),
        ("q", point(1.0, 5.0)),
        ("q2", point(1.0, -5.0)),
        ("inner", point(3.0, 3.0)),
        ("x", line(0.0, 0.0, 1, 0)),
        ("x3", line(1.0, 3.0, 1, 0)),
        ("c", circle(3.0, 4.0, 2.0)),
        ("c0", circle(0.0, 0.0, 1.0)),
        ("c5", circle(5.0, 0.0, 2.0)),
        ("cl", circle(2.0, -4.0, 1.0)),
        ("r1", rect(0.0, 0.0, 1.0, 1.0, 0.0)),
        ("r2", rect(5.0, 0.0, 1.0, 1.0, 0.0)),
    ])
    .param("two", ParamValue::Length(nm(2.0)));
    let d = |a: &str, b: &str, value| K::Dist {
        a: e(a),
        b: e(b),
        value,
    };
    let eq = |v: f64| Target::Equal(nm(v));
    f.check(d("o", "p", eq(2.0)), &eqs(&[3.0]));
    f.check(d("o", "p", Target::Param("two".into())), &eqs(&[3.0]));
    f.check(d("q", "x", eq(0.0)), &eqs(&[5.0]));
    f.check(d("x", "q2", eq(0.0)), &eqs(&[5.0]));
    f.check(d("o", "c", eq(0.0)), &eqs(&[3.0]));
    f.check(d("inner", "c", eq(0.0)), &eqs(&[1.0]));
    f.check(d("c0", "c5", eq(0.0)), &eqs(&[2.0]));
    f.check(d("x", "cl", eq(0.0)), &eqs(&[3.0]));
    f.check(d("cl", "x", eq(0.0)), &eqs(&[3.0]));
    f.check(d("x", "x3", eq(0.0)), &eqs(&[3.0]));
    f.unsupported(d("r1", "r2", eq(0.0)));
    // A clearance is signed: a point inside the disc is a negative gap.
    f.check(
        K::Clearance {
            a: e("inner"),
            b: e("c"),
            value: Target::AtLeast(nm(0.5)),
        },
        &ineqs(&[1.5]),
    );
    f.check(
        K::DistX {
            a: e("q"),
            b: e("p"),
            value: eq(1.0),
        },
        &eqs(&[1.0]),
    );
    f.check(
        K::DistY {
            a: e("q"),
            b: e("p"),
            value: eq(1.0),
        },
        &eqs(&[-2.0]),
    );
    let (v, unit) = f.driven(d("o", "p", Target::Driven));
    assert!((v - 5.0).abs() <= 1e-12 && unit == Unit::Len);
}

#[test]
fn sizes_equal_and_ratio() {
    let f = fx(vec![
        ("s", seg(0.0, 0.0, 3.0, 4.0)),
        ("t", seg(1.0, 1.0, 3.0, 1.0)),
        ("c", circle(0.0, 0.0, 2.0)),
        ("c3", circle(0.0, 0.0, 3.0)),
        ("d", circle(5.0, 0.0, 3.0)),
        ("a", arc(0.0, 0.0, 2.0, 0.0, 90.0)),
        ("p", point(1.0, 1.0)),
        ("q", point(2.0, 2.0)),
    ])
    .param("r", ParamValue::Ratio(Decimal::try_new(15, 1).unwrap()));
    let eq = |v: f64| Target::Equal(nm(v));
    f.check(
        K::Length {
            of: e("s"),
            value: eq(2.0),
        },
        &eqs(&[3.0]),
    );
    f.check(
        K::Radius {
            of: e("c"),
            value: eq(1.0),
        },
        &eqs(&[1.0]),
    );
    f.check(
        K::Diameter {
            of: e("c3"),
            value: eq(1.0),
        },
        &eqs(&[5.0]),
    );
    f.check(K::Equal(e("c"), e("d")), &eqs(&[-1.0]));
    f.check(K::Equal(e("s"), e("t")), &eqs(&[3.0]));
    f.check(K::Equal(e("a"), e("t")), &eqs(&[core::f64::consts::PI - 2.0]));
    f.unsupported(K::Equal(e("p"), e("q")));
    let ratio = |value| K::Ratio {
        a: e("s"),
        b: e("t"),
        value,
    };
    f.check(
        ratio(Target::Equal(Decimal::try_new(15, 1).unwrap())),
        &eqs(&[1.0]),
    );
    f.check(ratio(Target::Param("r".into())), &eqs(&[1.0]));
    let (v, unit) = f.driven(ratio(Target::Driven));
    assert!((v - 2.5).abs() <= 1e-12 && unit == Unit::Ratio);
}

#[test]
fn arrangements() {
    let f = fx(vec![
        ("a", point(1.0, 2.0)),
        ("b", point(5.0, 4.0)),
        ("c", point(3.0, 7.0)),
        ("d", point(4.0, 9.0)),
        ("axis", line(0.0, 0.0, 0, 1)),
    ]);
    f.check(
        K::Symmetric {
            a: e("a"),
            b: e("b"),
            about: e("axis"),
        },
        &eqs(&[2.0, -3.0]),
    );
    let refs = || vec![e("a"), e("c"), e("d")];
    f.check(
        K::Align {
            axis: Axis::X,
            refs: refs(),
        },
        &eqs(&[2.0, 3.0]),
    );
    f.check(
        K::Align {
            axis: Axis::Y,
            refs: refs(),
        },
        &eqs(&[5.0, 7.0]),
    );
    f.check(
        K::Distribute {
            axis: Axis::X,
            refs: vec![e("a"), e("c"), e("d"), e("b")],
        },
        &eqs(&[-1.0, 0.0]),
    );
    f.check(
        K::Order {
            axis: Axis::Y,
            refs: refs(),
        },
        &ineqs(&[-5.0, -2.0]),
    );
}

#[test]
fn patterns_map_the_first_item_onto_the_others() {
    let f = fx(vec![
        ("p0", point(1.0, 1.0)),
        ("p1", point(3.0, 2.0)),
        ("p2", point(5.0, 6.0)),
        ("o", point(0.0, 0.0)),
        ("u0", point(1.0, 0.0)),
        ("u1", point(0.0, 2.0)),
        ("m0", point(0.0, 0.0)),
        ("m1", point(1.0, 0.0)),
        ("m2", point(0.0, 2.0)),
        ("m3", point(1.0, 2.5)),
        ("s0", seg(0.0, 0.0, 1.0, 0.0)),
        ("s1", seg(2.0, 0.0, 3.0, 1.0)),
        ("r0", rect(2.0, 0.0, 2.0, 1.0, 10.0)),
        ("r1", rect(0.0, 2.5, 3.0, 1.0, 110.0)),
        ("a0", arc(0.0, 0.0, 1.0, 10.0, 50.0)),
        ("a1", arc(3.0, 0.0, 1.5, 20.0, 60.0)),
        ("l0", line(0.0, 0.0, 1, 0)),
        ("l1", line(5.0, 2.0, 1, 0)),
        ("ch0", polyline(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)])),
        ("ch1", polyline(&[(2.0, 0.0), (3.0, 0.5), (3.0, 1.0)])),
        (
            "t0",
            Entity::TextBox(TextBox {
                rect: rect_of(0.0, 0.0, 1.0, 1.0, 0.0, false),
                text: "t".into(),
            }),
        ),
        (
            "g6",
            polygon(&[
                (0.0, 0.0),
                (1.0, 0.0),
                (2.0, 1.0),
                (2.0, 2.0),
                (1.0, 2.0),
                (0.0, 1.0),
            ]),
        ),
        (
            "g33",
            Entity::Polygon(Polygon {
                outer: vec![pt(0.0, 0.0), pt(4.0, 0.0), pt(0.0, 4.0)],
                holes: vec![vec![pt(1.0, 1.0), pt(2.0, 1.0), pt(1.0, 2.0)]],
            }),
        ),
    ]);
    let linear = |items: &[&str], x: f64, y: f64| K::Pattern {
        items: items.iter().map(|n| e(n)).collect(),
        pattern: Pattern::Linear { step: vec2(x, y) },
    };
    f.check(linear(&["p0", "p1", "p2"], 2.0, 1.0), &eqs(&[0.0, 0.0, 0.0, 3.0]));
    f.check(linear(&["s0", "s1"], 2.0, 0.0), &eqs(&[0.0, 0.0, 0.0, 1.0]));
    // Arc: center, radius kept, start turned (here not), sweep kept.
    f.check(
        linear(&["a0", "a1"], 2.0, 0.0),
        &eqs(&[1.0, 0.0, 0.5, rad(10.0), rad(10.0)]),
    );
    // A line only has to carry the image of the through-point.
    f.check(linear(&["l0", "l1"], 0.0, 1.0), &eqs(&[-1.0, 0.0]));
    f.check(
        linear(&["ch0", "ch1"], 2.0, 0.0),
        &eqs(&[0.0, 0.0, 0.0, 0.5, 0.0, 0.0]),
    );
    f.unsupported(linear(&["r0", "t0"], 0.0, 0.0));
    f.unsupported(linear(&["g6", "g33"], 0.0, 0.0));
    f.unsupported(linear(&["p0", "s0"], 0.0, 0.0));
    let circular = |items: &[&str]| K::Pattern {
        items: items.iter().map(|n| e(n)).collect(),
        pattern: Pattern::Circular {
            center: e("o"),
            step: deg(90.0),
        },
    };
    f.check(circular(&["u0", "u1"]), &eqs(&[0.0, 1.0]));
    // Rotation turns with the step: 110° against 10° + 90°.
    f.check(circular(&["r0", "r1"]), &eqs(&[0.0, 0.5, 1.0, 0.0, rad(10.0)]));
    let matrix = K::Pattern {
        items: ["m0", "m1", "m2", "m3"].iter().map(|n| e(n)).collect(),
        pattern: Pattern::Matrix {
            columns: 2,
            step_x: vec2(1.0, 0.0),
            step_y: vec2(0.0, 2.0),
        },
    };
    f.check(matrix, &eqs(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.5]));
    let skew = K::Pattern {
        items: ["m0", "m1", "m2", "m3"].iter().map(|n| e(n)).collect(),
        pattern: Pattern::Matrix {
            columns: 3,
            step_x: vec2(1.0, 0.5),
            step_y: vec2(0.25, 2.0),
        },
    };
    // Instance 3 is column 0, row 1: (0.25, 2); instance 2 column 2: (2, 1).
    f.check(skew, &eqs(&[0.0, -0.5, -2.0, 1.0, 0.75, 0.5]));
}

#[test]
fn mirrors_reflect_points_and_turn_rotations() {
    let f = fx(vec![
        ("axis", line(0.0, 0.0, 0, 1)),
        ("diag", line(0.0, 0.0, 1, 1)),
        ("a", point(1.0, 2.0)),
        ("b", point(-3.0, 2.0)),
        ("r0", rect(2.0, 1.0, 2.0, 1.0, 10.0)),
        ("r1", rect(-2.0, 1.0, 2.0, 1.0, 175.0)),
        ("a0", arc(2.0, 0.0, 1.0, 0.0, 90.0)),
        ("a1", arc(-2.0, 0.0, 1.0, 95.0, 90.0)),
        ("l0", line(1.0, 0.0, 0, 1)),
        ("l1", line(-2.0, 5.0, 0, 1)),
        ("d0", point(2.0, 0.0)),
        ("d1", point(0.0, 3.0)),
    ]);
    let mirror = |a: &str, b: &str, about: &str| K::Mirror {
        a: e(a),
        b: e(b),
        about: e(about),
    };
    f.check(mirror("a", "b", "axis"), &eqs(&[-2.0, 0.0]));
    f.check(mirror("d0", "d1", "diag"), &eqs(&[0.0, 1.0]));
    f.check(mirror("r0", "r1", "axis"), &eqs(&[0.0, 0.0, 0.0, 0.0, rad(5.0)]));
    // The image of an arc runs counterclockwise from the image of its end: starts at 180° − 90°.
    f.check(mirror("a0", "a1", "axis"), &eqs(&[0.0, 0.0, 0.0, rad(5.0), 0.0]));
    f.check(mirror("l0", "l1", "axis"), &eqs(&[-1.0, 0.0]));
}

#[test]
fn inside_regions() {
    let square = [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)];
    let cw: Vec<(f64, f64)> = square.iter().rev().copied().collect();
    let f = fx(vec![
        ("p", point(1.0, 0.5)),
        ("p13", point(1.0, 3.0)),
        ("p11", point(1.0, 1.0)),
        ("small", circle(1.0, 0.5, 0.5)),
        ("c11", circle(1.0, 1.0, 0.5)),
        ("disc", circle(0.0, 0.0, 3.0)),
        ("far", circle(4.0, 0.0, 1.0)),
        ("frame", rect(0.0, 0.0, 4.0, 2.0, 0.0)),
        ("turned", rect(0.0, 0.0, 4.0, 2.0, 90.0)),
        ("mirrored", Entity::Rect(rect_of(0.0, 0.0, 4.0, 2.0, 0.0, true))),
        (
            "text",
            Entity::TextBox(TextBox {
                rect: rect_of(0.0, 0.0, 4.0, 2.0, 0.0, false),
                text: "t".into(),
            }),
        ),
        (
            "el",
            Entity::Ellipse(Ellipse {
                center: pt(0.0, 0.0),
                rx: nm(4.0),
                ry: nm(2.0),
                rotation: Angle::ZERO,
            }),
        ),
        (
            "el90",
            Entity::Ellipse(Ellipse {
                center: pt(0.0, 0.0),
                rx: nm(4.0),
                ry: nm(2.0),
                rotation: deg(90.0),
            }),
        ),
        ("ep", point(2.0, 1.0)),
        ("ccw", polygon(&square)),
        ("cw", polygon(&cw)),
        (
            "ccw_flat",
            polygon(&[(0.0, 0.0), (2.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]),
        ),
        (
            "cw_flat",
            polygon(&[(0.0, 4.0), (4.0, 4.0), (4.0, 0.0), (2.0, 0.0), (0.0, 0.0)]),
        ),
        (
            "notch",
            polygon(&[(0.0, 0.0), (4.0, 0.0), (2.0, 1.0), (4.0, 4.0), (0.0, 4.0)]),
        ),
        (
            "holed",
            Entity::Polygon(Polygon {
                outer: square.iter().map(|&(x, y)| pt(x, y)).collect(),
                holes: vec![vec![pt(1.0, 1.0), pt(2.0, 1.0), pt(1.0, 2.0)]],
            }),
        ),
        (
            "slot",
            Entity::Slot(Slot {
                center: pt(0.0, 0.0),
                length: nm(6.0),
                width: nm(2.0),
                rotation: Angle::ZERO,
            }),
        ),
        ("x", line(0.0, 0.0, 1, 0)),
    ]);
    let inside = |w: &str, r: &str| K::Inside {
        what: e(w),
        region: e(r),
    };
    f.check(inside("p11", "disc"), &ineqs(&[2f64.sqrt() - 3.0]));
    f.check(inside("far", "disc"), &ineqs(&[2.0]));
    f.check(inside("p", "frame"), &ineqs(&[-1.0, -3.0, -0.5, -1.5]));
    f.check(inside("p", "text"), &ineqs(&[-1.0, -3.0, -0.5, -1.5]));
    f.check(inside("p", "turned"), &ineqs(&[-1.5, -2.5, -2.0, 0.0]));
    f.check(inside("p", "mirrored"), &ineqs(&[-1.0, -3.0, -1.5, -0.5]));
    f.check(inside("small", "frame"), &ineqs(&[-0.5, -2.5, 0.0, -1.0]));
    f.check(inside("ep", "el"), &ineqs(&[-0.5]));
    f.check(inside("ep", "el90"), &ineqs(&[0.0625]));
    f.unsupported(inside("small", "el"));
    f.check(inside("p13", "ccw"), &ineqs(&[-3.0, -3.0, -1.0, -1.0]));
    f.check(inside("p13", "cw"), &ineqs(&[-1.0, -3.0, -3.0, -1.0]));
    f.check(inside("c11", "ccw"), &ineqs(&[-0.5, -2.5, -2.5, -0.5]));
    // A straight angle keeps a ring convex, either way round.
    assert_eq!(f.rows(&inside("p13", "ccw_flat")).len(), 5);
    assert_eq!(f.rows(&inside("p13", "cw_flat")).len(), 5);
    f.unsupported(inside("p13", "notch"));
    f.unsupported(inside("p13", "holed"));
    f.unsupported(inside("p", "slot"));
    f.unsupported(inside("x", "disc"));
    assert_eq!(f.out(&inside("p", "x")).err(), Some(Fail::Unresolved));
}

#[test]
fn outside_regions_pick_the_nearest_side() {
    let f = fx(vec![
        ("disc", circle(0.0, 0.0, 3.0)),
        ("p5", point(5.0, 0.0)),
        ("c5", circle(5.0, 0.0, 1.0)),
        ("frame", rect(0.0, 0.0, 4.0, 2.0, 0.0)),
        ("right", point(5.0, 0.5)),
        ("top", point(0.5, 3.0)),
        ("bottom", point(-0.5, -4.0)),
        ("left", point(-6.0, 0.2)),
        ("ccw", polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)])),
        ("cw", polygon(&[(0.0, 4.0), (4.0, 4.0), (4.0, 0.0), (0.0, 0.0)])),
        ("east", point(6.0, 1.0)),
        (
            "el",
            Entity::Ellipse(Ellipse {
                center: pt(0.0, 0.0),
                rx: nm(4.0),
                ry: nm(2.0),
                rotation: Angle::ZERO,
            }),
        ),
        ("r", rect(9.0, 9.0, 1.0, 1.0, 0.0)),
    ]);
    let outside = |w: &str, r: &str| K::Outside {
        what: e(w),
        region: e(r),
    };
    f.check(outside("p5", "disc"), &ineqs(&[-2.0]));
    f.check(outside("c5", "disc"), &ineqs(&[-1.0]));
    f.check(outside("right", "frame"), &ineqs(&[-3.0]));
    f.check(outside("top", "frame"), &ineqs(&[-2.0]));
    f.check(outside("bottom", "frame"), &ineqs(&[-3.0]));
    f.check(outside("left", "frame"), &ineqs(&[-4.0]));
    f.check(outside("east", "ccw"), &ineqs(&[-2.0]));
    f.check(outside("east", "cw"), &ineqs(&[-2.0]));
    f.unsupported(outside("p5", "el"));
    f.unsupported(outside("r", "disc"));
}

#[test]
fn no_overlap_separates_along_the_best_axis() {
    let f = fx(vec![
        ("c0", circle(0.0, 0.0, 1.0)),
        ("c5", circle(5.0, 0.0, 2.0)),
        ("c34", circle(3.0, 4.0, 1.0)),
        ("box", rect(5.0, 1.0, 2.0, 2.0, 0.0)),
        ("c11", circle(1.0, 1.0, 1.0)),
        (
            "sq",
            polygon(&[(10.0, 3.0), (12.0, 3.0), (12.0, 5.0), (10.0, 5.0)]),
        ),
        ("o", point(0.0, 0.0)),
        ("bar", seg(3.0, -5.0, 3.5, 5.0)),
        ("flat", seg(0.0, 0.0, 4.0, 0.0)),
        ("steep", seg(6.0, 0.5, 7.0, 9.0)),
        (
            "ray",
            Entity::Ray(crate::sketch::Ray {
                origin: pt(0.0, 0.0),
                dir: Dir::EAST,
            }),
        ),
    ]);
    let apart = |names: &[&str]| K::NoOverlap(names.iter().map(|n| e(n)).collect());
    f.check(apart(&["c0", "c5"]), &ineqs(&[-2.0]));
    f.check(apart(&["c0", "c34"]), &ineqs(&[-3.0]));
    f.check(apart(&["c0", "box"]), &ineqs(&[-3.0]));
    f.check(apart(&["o", "c34"]), &ineqs(&[-4.0]));
    // Across the bar, beyond the gap of 2 along the line between the centers.
    f.check(apart(&["c0", "bar"]), &ineqs(&[1.0 - 32.5 / 100.25f64.sqrt()]));
    // Along an open shape's own direction: from x = 4 to x = 6.
    f.check(apart(&["flat", "steep"]), &ineqs(&[-2.0]));
    // Along the line between the centers, (11, 4) from (1, 1), the gap is the largest: from the circle's
    // far side to the corner (10, 3).
    let d = 10f64.hypot(3.0);
    let (ux, uy) = (10.0 / d, 3.0 / d);
    let want = (ux + uy + 1.0) - (10.0 * ux + 3.0 * uy);
    f.check(apart(&["c11", "sq"]), &ineqs(&[want]));
    // Three shapes: every pair.
    assert_eq!(f.rows(&apart(&["c0", "c5", "c34"])).len(), 3);
    f.unsupported(apart(&["c0", "ray"]));
}

#[test]
fn same_side_takes_the_side_of_the_first_sample() {
    let f = fx(vec![
        ("x", line(0.0, 0.0, 1, 0)),
        ("a", point(1.0, 2.0)),
        ("b", point(3.0, 5.0)),
        ("n", point(1.0, -2.0)),
        ("m", point(3.0, 1.0)),
        ("c", circle(2.0, 3.0, 1.0)),
        ("l", line(0.0, 1.0, 1, 1)),
    ]);
    let side = |names: &[&str]| K::SameSide {
        refs: names.iter().map(|n| e(n)).collect(),
        of: e("x"),
    };
    f.check(side(&["a", "b"]), &ineqs(&[-2.0, -5.0]));
    f.check(side(&["n", "m"]), &ineqs(&[-2.0, 1.0]));
    f.check(side(&["a", "c"]), &ineqs(&[-2.0, -2.0]));
    f.unsupported(side(&["a", "l"]));
}

#[test]
fn helpers() {
    assert_eq!(argmax(&[1.0, 3.0, 3.0, 2.0]), 1);
    assert_eq!(argmax(&[-1.0, -3.0]), 0);
    assert_eq!(argmax(&[0.0, 1.0]), 1);
    let q = P::c(1.0, 2.0);
    assert!((seg_dist(&q, &P::c(0.0, 0.0), &P::c(4.0, 0.0)) - 2.0).abs() <= 1e-12);
    assert!((seg_dist(&q, &P::c(3.0, 0.0), &P::c(5.0, 0.0)) - 8f64.sqrt()).abs() <= 1e-12);
    assert!((seg_dist(&q, &P::c(-3.0, 0.0), &P::c(-1.0, 0.0)) - 8f64.sqrt()).abs() <= 1e-12);
    assert!((seg_dist(&q, &P::c(1.0, 0.0), &P::c(1.0, 0.0)) - 2.0).abs() <= 1e-12);
    // Off the axes: q = (1, 2) against (−1, 3) → (3, 1); the foot is the middle (1, 2) itself.
    assert!(seg_dist(&q, &P::c(-1.0, 3.0), &P::c(3.0, 1.0)).abs() <= 1e-12);
    assert!((seg_dist(&P::c(2.0, 4.0), &P::c(-1.0, 3.0), &P::c(3.0, 1.0)) - 5f64.sqrt()).abs() <= 1e-12);
    let ring = |v: &[(f64, f64)]| v.iter().map(|&(x, y)| P::c(x, y)).collect::<Vec<_>>();
    assert!((convex_sign(&ring(&[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)])) - 1.0).abs() <= 0.0);
    assert!((convex_sign(&ring(&[(0.0, 0.0), (0.0, 1.0), (1.0, 0.0)])) + 1.0).abs() <= 0.0);
    let quad = [(5.0, 7.0), (9.0, 6.0), (10.0, 10.0), (6.0, 11.0)];
    assert!((convex_sign(&ring(&quad)) - 1.0).abs() <= 0.0);
    let rev: Vec<(f64, f64)> = quad.iter().rev().copied().collect();
    assert!((convex_sign(&ring(&rev)) + 1.0).abs() <= 0.0);
    let dart = [(5.0, 7.0), (9.0, 6.0), (7.0, 8.0), (6.0, 11.0)];
    assert!(convex_sign(&ring(&dart)).abs() <= 0.0);
    assert!(convex_sign(&ring(&[(0.0, 0.0), (1.0, 0.0)])).abs() <= 0.0);
    assert!(convex_sign(&ring(&[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0)])).abs() <= 0.0);
    let row = |v: f64, ineq: bool| Row {
        ad: Ad::c(v),
        ineq,
        unit: Unit::Len,
        tol: 1e-7,
    };
    assert!(row(-1.0, E).active() && row(0.0, E).active());
    assert!(row(1.0, I).active() && !row(0.0, I).active() && !row(-1.0, I).active());
    assert!((row(-1.0, I).residual()).abs() <= 0.0 && (row(-1.0, E).residual() + 1.0).abs() <= 0.0);
    assert!(row(5e-8, E).satisfied() && !row(2e-7, E).satisfied());
    assert!((Unit::Len.tol() - 1e-7).abs() <= 0.0 && (Unit::Ang.tol() - 1e-10).abs() <= 0.0);
    assert!((Unit::Ratio.tol() - 1e-10).abs() <= 0.0);
    // Choices replay in order after a rewind.
    let mut ch = Choices::default();
    assert!((ch.sign(-2.0) + 1.0).abs() <= 0.0);
    assert!((ch.sign(0.0) - 1.0).abs() <= 0.0);
    assert_eq!(ch.index(|| 3), 3);
    ch.rewind();
    assert!((ch.sign(5.0) + 1.0).abs() <= 0.0);
    assert!((ch.sign(-5.0) - 1.0).abs() <= 0.0);
    assert_eq!(ch.index(|| 7), 3);
    assert_eq!(ch.index(|| 2), 2);
}
