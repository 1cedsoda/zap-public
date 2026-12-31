// Helpers outside `#[test]` functions unwrap and panic on fixtures that are wrong by construction.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;

use crate::sketch::{
    AnchorRole, AnchorValue, Arc, Circle, Compass, CornerSel, Dir, EdgePart, EdgeSel, Ellipse, Entity, Line,
    Point, Polygon, Polyline, Ray, Rect, Ref, RoundRect, Segment, Sketch, Slot, TextBox,
};
use zap_base::diag::{FileId, Span};
use zap_base::num::{Angle, Decimal, Nm, Point2};

use super::{Ctx, Ent, Fail, Sym, anchor, const_ent, const_value, mirrored_of};
use crate::solve::ad::{Ad, P};
use crate::solve::model::{Model, params};

/// A point in micrometers, so coordinates are not whole millimeters.
fn um(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1000), Nm(y * 1000))
}

fn len_um(v: i64) -> Nm {
    Nm(v * 1000)
}

fn deg(d: i64) -> Angle {
    Angle(d * 1_000_000)
}

fn rect(cx: i64, cy: i64, w: i64, h: i64, rot: i64, mirrored: bool) -> Rect {
    Rect {
        center: um(cx, cy),
        width: len_um(w),
        height: len_um(h),
        rotation: deg(rot),
        mirrored,
    }
}

/// One entity of every kind, turned and placed off the axes so that no anchor coincides with another.
pub(crate) fn zoo() -> Vec<(&'static str, Entity)> {
    vec![
        ("point", Entity::Point(Point { at: um(3200, -1700) })),
        (
            "segment",
            Entity::Segment(Segment::new(um(1000, 2000), um(7300, 5100))),
        ),
        (
            "line",
            Entity::Line(Line {
                through: um(1000, 2000),
                dir: Dir::new(3, 1).unwrap(),
            }),
        ),
        (
            "ray",
            Entity::Ray(Ray {
                origin: um(-2000, 1000),
                dir: Dir::new(-1, 4).unwrap(),
            }),
        ),
        (
            "circle",
            Entity::Circle(Circle {
                center: um(2000, 3000),
                radius: len_um(4500),
            }),
        ),
        (
            "arc",
            Entity::Arc(Arc {
                center: um(1000, -1000),
                radius: len_um(3000),
                start: deg(30),
                sweep: deg(100),
            }),
        ),
        (
            "arc_over_zero",
            Entity::Arc(Arc {
                center: um(-500, 700),
                radius: len_um(2500),
                start: deg(300),
                sweep: deg(120),
            }),
        ),
        (
            "ellipse",
            Entity::Ellipse(Ellipse {
                center: um(2000, 1000),
                rx: len_um(5000),
                ry: len_um(2000),
                rotation: deg(25),
            }),
        ),
        (
            "polyline",
            Entity::Polyline(Polyline {
                points: vec![um(0, 0), um(3000, 1000), um(5000, 4000), um(4500, 7000)],
            }),
        ),
        (
            "polygon",
            Entity::Polygon(Polygon {
                outer: vec![um(0, 0), um(6000, 0), um(7000, 4000), um(1000, 5000)],
                holes: vec![vec![um(2000, 1000), um(3000, 1000), um(3000, 2000)]],
            }),
        ),
        ("rect", Entity::Rect(rect(3000, 2000, 8000, 5000, 20, false))),
        (
            "rect_mirrored",
            Entity::Rect(rect(-1000, 2500, 6000, 3000, 35, true)),
        ),
        (
            "round_rect",
            Entity::RoundRect(RoundRect {
                rect: rect(1000, -2000, 10000, 6000, 15, false),
                radius: len_um(1500),
            }),
        ),
        (
            "round_rect_mirrored",
            Entity::RoundRect(RoundRect {
                rect: rect(500, 1500, 9000, 7000, 50, true),
                radius: len_um(2000),
            }),
        ),
        (
            "slot",
            Entity::Slot(Slot {
                center: um(1000, 1000),
                length: len_um(12000),
                width: len_um(4000),
                rotation: deg(40),
            }),
        ),
        (
            "text",
            Entity::TextBox(TextBox {
                rect: rect(-3000, 4000, 7000, 2000, 10, false),
                text: "x".to_string(),
            }),
        ),
        (
            "text_mirrored",
            Entity::TextBox(TextBox {
                rect: rect(4000, -3000, 5000, 3000, 70, true),
                text: "y".to_string(),
            }),
        ),
    ]
}

fn quarter(t: i128) -> Decimal {
    Decimal::try_new(t, 2).unwrap()
}

/// Every anchor role worth asking for, with the indices the zoo's polygons and chains have.
fn roles() -> Vec<AnchorRole> {
    use AnchorRole as R;
    let parts = [
        None,
        Some(EdgePart::Start),
        Some(EdgePart::End),
        Some(EdgePart::Mid),
        Some(EdgePart::At(quarter(25))),
        Some(EdgePart::Dir),
        Some(EdgePart::Normal),
    ];
    let mut sels = vec![EdgeSel::Top, EdgeSel::Bottom, EdgeSel::Left, EdgeSel::Right];
    sels.extend((0..5).map(EdgeSel::Index));
    sels.extend((0..4).map(|index| EdgeSel::Hole { hole: 0, index }));
    let mut out = vec![
        R::Center,
        R::Origin,
        R::AxisX,
        R::AxisY,
        R::Centroid,
        R::Start,
        R::End,
        R::Mid,
        R::At(quarter(0)),
        R::At(quarter(25)),
        R::At(quarter(100)),
        R::Dir,
        R::Normal,
        R::AtAngle(deg(30)),
        R::AtAngle(deg(90)),
        R::AtAngle(deg(-135)),
        R::Tangent(deg(30)),
        R::Tangent(deg(180)),
        R::Corner(CornerSel::Ne),
        R::Corner(CornerSel::Nw),
        R::Corner(CornerSel::Se),
        R::Corner(CornerSel::Sw),
    ];
    out.extend((0..4).map(R::Quadrant));
    out.extend((0..5).map(|i| R::Corner(CornerSel::Index(i))));
    out.extend((0..4).map(|index| R::Corner(CornerSel::Hole { hole: 0, index })));
    out.extend((0..5).map(R::Vertex));
    for sel in sels {
        for part in parts {
            out.push(R::Edge(sel, part));
        }
    }
    out
}

fn mm(n: Nm) -> f64 {
    n.0 as f64 / 1e6
}

fn pt_of(p: Point2) -> (f64, f64) {
    (mm(p.x), mm(p.y))
}

fn unit_of(d: Dir) -> (f64, f64) {
    let (x, y) = (d.dx() as f64, d.dy() as f64);
    let n = x.hypot(y);
    (x / n, y / n)
}

fn near(a: (f64, f64), b: &P, tol: f64) -> bool {
    (a.0 - b.x.v).abs() <= tol && (a.1 - b.y.v).abs() <= tol
}

/// Whether the solver's anchor is the sketch's, up to the sketch's rounding to whole nanometers.
fn agrees(sketch: &AnchorValue, sym: &Sym) -> bool {
    // A nanometer, and what a direction between points rounded to nanometers is off by.
    let (tol, dir_tol) = (1.5e-6, 1e-6);
    match (sketch, sym) {
        (AnchorValue::Point(p), Sym::Point(q)) => near(pt_of(*p), q, tol),
        (AnchorValue::Dir(d), Sym::Dir(u)) => near(unit_of(*d), u, dir_tol),
        (AnchorValue::Line(l), Sym::Line { p, u }) => {
            near(pt_of(l.through), p, tol) && near(unit_of(l.dir), u, dir_tol)
        }
        (AnchorValue::Segment(s), Sym::Segment { a, b }) => {
            near(pt_of(s.start), a, tol) && near(pt_of(s.end), b, tol)
        }
        _ => false,
    }
}

/// Anchors the solver has no smooth form for, where the sketch has one.
fn without_smooth_form(e: &Entity, role: &AnchorRole) -> bool {
    use AnchorRole as R;
    match e {
        Entity::Polyline(_) => matches!(role, R::Center | R::Centroid | R::Mid),
        Entity::Polygon(_) => matches!(role, R::Center | R::Centroid),
        // The ends of a slot's half circles are no anchors of the solver.
        Entity::Slot(_) => matches!(role, R::Edge(EdgeSel::Left | EdgeSel::Right, _)),
        _ => false,
    }
}

#[test]
fn anchors_match_the_sketch() {
    let mut compared = 0;
    let mut missing = Vec::new();
    let mut wrong = Vec::new();
    for (name, e) in zoo() {
        let ent = const_ent(&e);
        for role in roles() {
            let sketch = e.anchor(&role);
            let sym = anchor(&ent, &role);
            match (&sketch, &sym) {
                (Ok(v), Some(s)) => {
                    if !agrees(v, s) {
                        wrong.push(format!("{name}.{role}: sketch {v:?}, solver {s:?}"));
                    }
                    compared += 1;
                }
                (Ok(_), None) if !without_smooth_form(&e, &role) => missing.push(format!("{name}.{role}")),
                (Err(_), Some(s)) => {
                    wrong.push(format!("{name}.{role}: no anchor in the sketch, solver {s:?}"))
                }
                _ => {}
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(missing.is_empty(), "anchors the solver lacks: {missing:#?}");
    assert!(compared > 300, "only {compared} anchors compared");
}

/// The values of a symbolic result, flattened.
fn flat(s: &Sym) -> Vec<Ad> {
    match s {
        Sym::Point(p) | Sym::Dir(p) => vec![p.x.clone(), p.y.clone()],
        Sym::Line { p: a, u: b } | Sym::Segment { a, b } => {
            vec![a.x.clone(), a.y.clone(), b.x.clone(), b.y.clone()]
        }
        Sym::Ent(e) => e.p.clone(),
    }
}

/// `e` with parameter `i` as the unknown `i`, or with every parameter constant and `k` moved by `h`.
fn ent_with(e: &Entity, var: bool, k: Option<(usize, f64)>) -> Ent {
    let p = params(e);
    Ent {
        kind: e.kind(),
        p: p.vals
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let v = match k {
                    Some((j, h)) if j == i => v + h,
                    _ => v,
                };
                if var { Ad::var(i as u32, v) } else { Ad::c(v) }
            })
            .collect(),
        slots: p.slots,
        rings: p.rings,
        mirrored: mirrored_of(e),
    }
}

fn grad(a: &Ad, i: usize) -> f64 {
    a.d.iter()
        .find(|(v, _)| *v as usize == i)
        .map_or(0.0, |(_, g)| *g)
}

/// Checks the analytic gradient of every value `f` computes from an entity against central differences.
fn check_gradients(what: &str, e: &Entity, f: &dyn Fn(&Ent) -> Option<Vec<Ad>>) {
    let h = 1e-6;
    let Some(exact) = f(&ent_with(e, true, None)) else {
        return;
    };
    for i in 0..params(e).vals.len() {
        let (Some(hi), Some(lo)) = (
            f(&ent_with(e, false, Some((i, h)))),
            f(&ent_with(e, false, Some((i, -h)))),
        ) else {
            panic!("{what}: lost its value when parameter {i} moved");
        };
        for (k, a) in exact.iter().enumerate() {
            let fd = (hi[k].v - lo[k].v) / (2.0 * h);
            let g = grad(a, i);
            assert!(
                (fd - g).abs() <= 1e-6 * (1.0 + g.abs()),
                "{what}: value {k}, d/dp{i} = {g}, finite difference {fd}"
            );
        }
    }
}

#[test]
fn anchor_gradients_match_finite_differences() {
    for (name, e) in zoo() {
        for role in roles() {
            let what = format!("{name}.{role}");
            check_gradients(&what, &e, &|ent| anchor(ent, &role).map(|s| flat(&s)));
        }
        let whole = |ent: &Ent| {
            let s = Sym::Ent(ent.clone());
            let mut v = Vec::new();
            v.extend(s.length());
            if let Some((c, r)) = s.round() {
                v.extend([c.x, c.y, r]);
            }
            for q in s.vertices().unwrap_or_default() {
                v.extend([q.x, q.y]);
            }
            if let Some((c, hw, hh, ux, uy)) = ent.frame() {
                v.extend([c.x, c.y, hw, hh, ux.x, ux.y, uy.x, uy.y]);
            }
            Some(v)
        };
        check_gradients(name, &e, &whole);
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9
}

fn by_name(name: &str) -> Entity {
    zoo()
        .into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, e)| e)
        .unwrap()
}

fn sym(name: &str) -> Sym {
    Sym::Ent(const_ent(&by_name(name)))
}

fn pts(v: &[P]) -> Vec<(f64, f64)> {
    v.iter().map(|p| (p.x.v, p.y.v)).collect()
}

#[test]
fn lengths_of_segments_arcs_and_chains() {
    let l = sym("segment").length().unwrap().v;
    assert!(close(l, 6.3f64.hypot(3.1)), "{l}");
    let arc = sym("arc").length().unwrap().v;
    assert!(close(arc, 3.0 * 100f64.to_radians()), "{arc}");
    let chain = sym("polyline").length().unwrap().v;
    let want = 3f64.hypot(1.0) + 2f64.hypot(3.0) + 0.5f64.hypot(3.0);
    assert!(close(chain, want), "{chain}");
    assert!(sym("circle").length().is_none());
    assert!(sym("rect").length().is_none());
    let edge = Sym::Segment {
        a: P::c(1.0, 1.0),
        b: P::c(4.0, 5.0),
    };
    assert!(close(edge.length().unwrap().v, 5.0));
}

#[test]
fn vertices_outlines_and_samples() {
    let poly = sym("polygon");
    assert_eq!(
        pts(&poly.vertices().unwrap()),
        vec![(0.0, 0.0), (6.0, 0.0), (7.0, 4.0), (1.0, 5.0)]
    );
    assert!(poly.is_closed());
    // Outer ring closed (4 edges) and the hole closed (3 edges).
    let edges = poly.outline_edges().unwrap();
    assert_eq!(edges.len(), 7);
    assert_eq!(
        pts(&[edges[3].0.clone(), edges[3].1.clone()]),
        vec![(1.0, 5.0), (0.0, 0.0)]
    );
    assert_eq!(
        pts(&[edges[6].0.clone(), edges[6].1.clone()]),
        vec![(3.0, 2.0), (2.0, 1.0)]
    );

    let chain = sym("polyline");
    assert!(!chain.is_closed());
    let edges = chain.outline_edges().unwrap();
    assert_eq!(edges.len(), 3);
    assert_eq!(
        pts(&[edges[2].0.clone(), edges[2].1.clone()]),
        vec![(5.0, 4.0), (4.5, 7.0)]
    );

    // A sharp rectangle's sides run counterclockwise from the lower left corner.
    let r = Sym::Ent(const_ent(&Entity::Rect(rect(0, 0, 4000, 2000, 0, false))));
    let edges = r.outline_edges().unwrap();
    let corners: Vec<(f64, f64)> = edges.iter().map(|(a, _)| (a.x.v, a.y.v)).collect();
    assert_eq!(corners, vec![(-2.0, -1.0), (2.0, -1.0), (2.0, 1.0), (-2.0, 1.0)]);
    assert!(r.is_closed());
    let samples = r.samples().unwrap();
    assert_eq!(samples.len(), 4);
    assert!(samples.iter().all(|(_, m)| close(m.v, 0.0)));
    // A rounded rectangle has no straight outline for `on`.
    assert!(sym("round_rect").outline_edges().is_none());
    assert!(sym("text").outline_edges().is_some());
    assert!(sym("circle").outline_edges().is_none());

    let c = sym("circle").samples().unwrap();
    assert_eq!(c.len(), 1);
    assert!(close(c[0].0.x.v, 2.0) && close(c[0].0.y.v, 3.0) && close(c[0].1.v, 4.5));
    let p = sym("point").samples().unwrap();
    assert!(close(p[0].0.x.v, 3.2) && close(p[0].1.v, 0.0));
    assert!(sym("line").samples().is_none());
    assert!(sym("ellipse").vertices().is_none());
    assert!(sym("slot").is_closed() && !sym("segment").is_closed());
}

#[test]
fn slot_frame_is_its_enclosing_rectangle() {
    let s = const_ent(&by_name("slot"));
    let (c, hw, hh, ux, uy) = s.frame().unwrap();
    assert!(close(c.x.v, 1.0) && close(c.y.v, 1.0));
    assert!(close(hw.v, 6.0) && close(hh.v, 2.0));
    let r = 40f64.to_radians();
    assert!(close(ux.x.v, r.cos()) && close(ux.y.v, r.sin()));
    assert!(close(uy.x.v, -r.sin()) && close(uy.y.v, r.cos()));
    let (k, half) = s.slot_parts();
    assert!(close(k.v, 4.0) && close(half.v, 2.0));
    assert!(const_ent(&by_name("circle")).frame().is_none());
    // A mirrored frame's y axis is clockwise from its x axis.
    let m = const_ent(&by_name("rect_mirrored"));
    let (_, _, _, ux, uy) = m.frame().unwrap();
    assert!(close(ux.cross(&uy).v, -1.0));
}

#[test]
fn literal_values_are_constants() {
    let Sym::Point(p) = const_value(&AnchorValue::Point(um(1500, -2000))) else {
        panic!()
    };
    assert!(close(p.x.v, 1.5) && close(p.y.v, -2.0) && p.x.d.is_empty());
    let Sym::Dir(u) = const_value(&AnchorValue::Dir(Dir::new(-3, 4).unwrap())) else {
        panic!()
    };
    assert!(close(u.x.v, -0.6) && close(u.y.v, 0.8));
    let line = Line {
        through: um(1000, 1000),
        dir: Dir::new(0, -7).unwrap(),
    };
    let Sym::Line { p, u } = const_value(&AnchorValue::Line(line)) else {
        panic!()
    };
    assert!(close(p.x.v, 1.0) && close(u.x.v, 0.0) && close(u.y.v, -1.0));
    let s = Segment::new(um(0, 1000), um(2000, 3000));
    let Sym::Segment { a, b } = const_value(&AnchorValue::Segment(s)) else {
        panic!()
    };
    assert!(close(a.y.v, 1.0) && close(b.x.v, 2.0) && close(b.y.v, 3.0));
}

#[test]
fn references_resolve_against_moving_and_fixed_geometry() {
    let mut sketch = Sketch::new();
    let ents = [
        ("r", by_name("rect")),
        ("f", by_name("rect_mirrored")),
        ("p", Entity::Point(Point { at: um(1000, 1000) })),
        ("q", Entity::Point(Point { at: um(3000, 4000) })),
        ("s", Entity::Segment(Segment::new(um(0, 0), um(10000, 0)))),
    ];
    for (i, (name, e)) in ents.into_iter().enumerate() {
        let at = 10 * i as u32;
        sketch.add(name, e, Span::new(FileId(0), at, at + 1)).unwrap();
    }
    let fixed = |n: &str| matches!(n, "f" | "q" | "s");
    let m = Model::build(&sketch, &BTreeMap::new(), &fixed);
    let x = m.x0();
    let cx = Ctx {
        m: &m,
        x: &x,
        by_param: false,
    };
    let unsupported = |r: Ref| matches!(cx.resolve(&r), Err(Fail::Unsupported(_)));
    let bbox = |n: &str| Ref::anchor(n, AnchorRole::BBox(Compass::N));
    // A non-smooth anchor: only on fixed geometry, as the sketch has it.
    assert!(unsupported(bbox("r")));
    let Ok(Sym::Point(top)) = cx.resolve(&bbox("f")) else {
        panic!()
    };
    let Ok(AnchorValue::Point(want)) = sketch.anchor("f", &AnchorRole::BBox(Compass::N)) else {
        panic!()
    };
    assert!(near(pt_of(want), &top, 1e-9));
    // Anchors the sketch does not have, and entities it does not have.
    assert_eq!(
        cx.resolve(&Ref::anchor("r", AnchorRole::Vertex(9))).err(),
        Some(Fail::Unresolved)
    );
    assert_eq!(
        cx.resolve(&Ref::anchor("nope", AnchorRole::Center)).err(),
        Some(Fail::Unresolved)
    );
    assert_eq!(cx.resolve(&Ref::entity("nope")).err(), Some(Fail::Unresolved));
    // Derived references: only between fixed entities.
    let project = |a: &str| Ref::Project {
        point: Box::new(Ref::entity(a)),
        onto: Box::new(Ref::entity("s")),
    };
    let Ok(Sym::Point(foot)) = cx.resolve(&project("q")) else {
        panic!()
    };
    assert!(close(foot.x.v, 3.0) && close(foot.y.v, 0.0) && foot.x.d.is_empty());
    assert!(unsupported(project("p")));
    assert_eq!(cx.resolve(&project("nope")).err(), Some(Fail::Unresolved));
    // Moving entities carry their unknowns; fixed ones are constants unless differentiated by parameter.
    let Ok(Sym::Ent(p)) = cx.resolve(&Ref::entity("p")) else {
        panic!()
    };
    assert_eq!(p.p[0].d.len(), 1);
    let Ok(Sym::Ent(q)) = cx.resolve(&Ref::entity("q")) else {
        panic!()
    };
    assert!(q.p.iter().all(|a| a.d.is_empty()));
    let by_param = Ctx { by_param: true, ..cx };
    let Ok(Sym::Ent(q)) = by_param.resolve(&Ref::entity("q")) else {
        panic!()
    };
    let base = m.ents[m.index["q"]].base as u32;
    assert_eq!(q.p[1].d, vec![(base + 1, 1.0)]);
    let Ok(Sym::Ent(f)) = cx.resolve(&Ref::entity("f")) else {
        panic!()
    };
    assert!(f.mirrored && close(f.a(2).v, 6.0));
}
