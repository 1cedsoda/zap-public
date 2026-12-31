//! Constraints as residual rows. An equation contributes rows `r(x) = 0`, an inequality rows `g(x) <= 0`.
//! Where a constraint has several smooth forms (the side of a tangent, the separating axis of two shapes,
//! the side of a line) the form is chosen once, at the start values, and kept for the whole solve, so the
//! iteration sees one smooth function and the choice is deterministic.

use std::collections::BTreeMap;

use crate::sketch::{Axis, ConstraintKind, EntityKind, Pattern, Ref, Target};
use zap_base::num::{Angle, Decimal, Nm, math};

use crate::solve::ParamValue;
use crate::solve::ad::{Ad, P};
use crate::solve::model::{Slot, ang_f, len_f};
use crate::solve::sym::{Ctx, Ent, Fail, Sym, dec_f, unsupported};

#[cfg(test)]
mod tests;

/// Tolerance the iteration drives a length residual to, in millimeters (0.1 nm, below the rounding to
/// whole nanometers). Whether stored geometry already meets a row is judged more loosely, by what the
/// rounding can leave (`engine::Solver::accepts`).
const TOL_LEN: f64 = 1e-7;
/// The same for an angular or unitless residual (radians, sines, ratios).
const TOL_ANG: f64 = 1e-10;

#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub(crate) ad: Ad,
    pub(crate) ineq: bool,
    pub(crate) unit: Unit,
    pub(crate) tol: f64,
}

impl Row {
    /// The violation: an equation's value, the positive part of an inequality.
    pub(crate) fn residual(&self) -> f64 {
        if self.ineq { self.ad.v.max(0.0) } else { self.ad.v }
    }

    /// Whether the row currently constrains (an inequality only when violated).
    pub(crate) fn active(&self) -> bool {
        !self.ineq || self.ad.v > 0.0
    }

    pub(crate) fn satisfied(&self) -> bool {
        self.residual().abs() <= self.tol
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Len,
    Ang,
    Ratio,
}

impl Unit {
    fn tol(self) -> f64 {
        if self == Unit::Len { TOL_LEN } else { TOL_ANG }
    }
}

/// The rows of one constraint, and the measured value of a driven dimension.
#[derive(Debug, Default)]
pub(crate) struct Out {
    pub(crate) rows: Vec<Row>,
    pub(crate) driven: Option<(f64, Unit)>,
}

impl Out {
    pub(crate) fn eq(&mut self, ad: Ad, unit: Unit) {
        self.rows.push(Row {
            ad,
            ineq: false,
            unit,
            tol: unit.tol(),
        });
    }

    fn le(&mut self, ad: Ad, unit: Unit) {
        self.rows.push(Row {
            ad,
            ineq: true,
            unit,
            tol: unit.tol(),
        });
    }

    fn eq2(&mut self, d: P) {
        self.eq(d.x, Unit::Len);
        self.eq(d.y, Unit::Len);
    }
}

/// Choices made at the start values and replayed on every later evaluation, in evaluation order.
#[derive(Clone, Debug, Default)]
pub(crate) struct Choices {
    vals: Vec<f64>,
    at: usize,
}

impl Choices {
    pub(crate) fn rewind(&mut self) {
        self.at = 0;
    }

    fn pick(&mut self, first: impl FnOnce() -> f64) -> f64 {
        let v = match self.vals.get(self.at) {
            Some(v) => *v,
            None => {
                let v = first();
                self.vals.push(v);
                v
            }
        };
        self.at += 1;
        v
    }

    /// The side `±1` of a value at the start (`+1` at zero).
    fn sign(&mut self, v: f64) -> f64 {
        self.pick(|| if v < 0.0 { -1.0 } else { 1.0 })
    }

    fn index(&mut self, first: impl FnOnce() -> usize) -> usize {
        self.pick(|| first() as f64) as usize
    }
}

/// Everything a constraint is evaluated against.
pub(crate) struct Env<'a, 'c> {
    pub(crate) cx: Ctx<'a>,
    pub(crate) params: &'a BTreeMap<String, ParamValue>,
    pub(crate) ch: &'c mut Choices,
}

impl Env<'_, '_> {
    fn res(&self, r: &Ref) -> Result<Sym, Fail> {
        self.cx.resolve(r)
    }

    fn pt(&self, r: &Ref) -> Result<P, Fail> {
        self.res(r)?.point().ok_or(Fail::Unresolved)
    }

    fn dir(&self, r: &Ref) -> Result<P, Fail> {
        self.res(r)?.dir().ok_or(Fail::Unresolved)
    }

    fn linear(&self, r: &Ref) -> Result<(P, P), Fail> {
        self.res(r)?.linear().ok_or(Fail::Unresolved)
    }

    fn round(&self, r: &Ref) -> Result<(P, Ad), Fail> {
        self.res(r)?.round().ok_or(Fail::Unresolved)
    }

    fn length(&self, r: &Ref) -> Result<Ad, Fail> {
        self.res(r)?.length().ok_or(Fail::Unresolved)
    }

    fn param(&self, name: &str, unit: Unit) -> Result<f64, Fail> {
        match (self.params.get(name), unit) {
            (Some(ParamValue::Length(n)), Unit::Len) => Ok(len_f(*n)),
            (Some(ParamValue::Angle(a)), Unit::Ang) => Ok(ang_f(*a)),
            (Some(ParamValue::Ratio(r)), Unit::Ratio) => {
                dec_f(r).ok_or_else(|| Fail::MissingParam(name.to_string()))
            }
            _ => Err(Fail::MissingParam(name.to_string())),
        }
    }

    /// Rows for `measure ⋈ target`. An angle measure is directed, in `(−180°, 180°]`: equality compares
    /// modulo a turn (`350°` is `−10°`), bounds compare on that interval as numbers, so `AtMost(170°)`
    /// holds at `−179°`.
    fn target<T>(
        &self,
        out: &mut Out,
        m: Ad,
        t: &Target<T>,
        conv: impl Fn(&T) -> Option<f64>,
        unit: Unit,
    ) -> Result<(), Fail> {
        let conv = |v: &T| conv(v).ok_or_else(|| unsupported("a value outside the range of f64"));
        let bound = |v: f64| &m - v;
        let equal = |v: f64| {
            let d = &m - v;
            if unit == Unit::Ang { d.wrap_angle() } else { d }
        };
        match t {
            Target::Equal(v) => out.eq(equal(conv(v)?), unit),
            Target::AtMost(v) => out.le(bound(conv(v)?), unit),
            Target::AtLeast(v) => out.le(-bound(conv(v)?), unit),
            Target::Between(lo, hi) => {
                out.le(-bound(conv(lo)?), unit);
                out.le(bound(conv(hi)?), unit);
            }
            Target::Param(name) => {
                let v = self.param(name, unit)?;
                out.eq(equal(v), unit);
            }
            Target::Driven => out.driven = Some((m.v, unit)),
        }
        Ok(())
    }
}

fn nm(n: &Nm) -> Option<f64> {
    Some(len_f(*n))
}

fn rad(a: &Angle) -> Option<f64> {
    Some(ang_f(*a))
}

fn ratio(d: &Decimal) -> Option<f64> {
    dec_f(d)
}

/// The distance between two operands: point–point, point–carrier line, point–circle, circle–circle
/// (the gap between the curves, negative when they overlap), line–circle (gap), and parallel lines.
/// With `signed` (a clearance) a point inside a circle is a negative gap to the disc; without it (a
/// distance) it is the distance to the curve.
fn distance(a: &Sym, b: &Sym, signed: bool) -> Result<Ad, Fail> {
    if let (Some(p), Some(q)) = (a.point(), b.point()) {
        return Ok(q.sub(&p).norm());
    }
    for (x, y) in [(a, b), (b, a)] {
        if let Some(q) = x.point() {
            if let Some((p, u)) = y.linear() {
                return Ok(u.cross(&q.sub(&p)).abs());
            }
            if let Some((c, r)) = y.circle() {
                let gap = q.sub(&c).norm() - r;
                return Ok(if signed { gap } else { gap.abs() });
            }
            // An arc: the distance to its curve where `q` faces it, else to its nearer end.
            if let (Some((c, r, s, w)), Some(covers)) = (y.arc(), y.arc_covers(&q)) {
                if covers {
                    return Ok((q.sub(&c).norm() - r).abs());
                }
                let ends = [
                    c.add(&P::polar(&s).scale(&r)),
                    c.add(&P::polar(&(s + w)).scale(&r)),
                ];
                let (d0, d1) = (q.sub(&ends[0]).norm(), q.sub(&ends[1]).norm());
                return Ok(if d0.v <= d1.v { d0 } else { d1 });
            }
        }
    }
    if a.arc().is_some() || b.arc().is_some() {
        return Err(unsupported("a distance to an arc from anything but a point"));
    }
    if let (Some((c1, r1)), Some((c2, r2))) = (a.circle(), b.circle()) {
        return Ok(c2.sub(&c1).norm() - r1 - r2);
    }
    for (x, y) in [(a, b), (b, a)] {
        if let (Some((p, u)), Some((c, r))) = (x.linear(), y.circle()) {
            return Ok(u.cross(&c.sub(&p)).abs() - r);
        }
    }
    if let (Some((p, u)), Some((q, _))) = (a.linear(), b.linear()) {
        return Ok(u.cross(&q.sub(&p)).abs());
    }
    Err(unsupported("a distance between these operands"))
}

/// Distance from `q` to the segment `a b`, at the current values (for choosing a piece).
fn seg_dist(q: &P, a: &P, b: &P) -> f64 {
    let (dx, dy) = (b.x.v - a.x.v, b.y.v - a.y.v);
    let (qx, qy) = (q.x.v - a.x.v, q.y.v - a.y.v);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 {
        ((qx * dx + qy * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    math::hypot(qx - t * dx, qy - t * dy)
}

/// The index of the largest value; the first one on ties.
fn argmax(vals: &[f64]) -> usize {
    let mut best = 0;
    for (i, v) in vals.iter().enumerate() {
        if let Some(b) = vals.get(best)
            && *v > *b
        {
            best = i;
        }
    }
    best
}

/// `+1` for a convex counterclockwise ring, `-1` for a convex clockwise one, `0` otherwise.
fn convex_sign(pts: &[P]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let (mut pos, mut neg) = (false, false);
    for i in 0..n {
        let (Some(a), Some(b), Some(c)) = (pts.get(i), pts.get((i + 1) % n), pts.get((i + 2) % n)) else {
            return 0.0;
        };
        let (e1x, e1y) = (b.x.v - a.x.v, b.y.v - a.y.v);
        let (e2x, e2y) = (c.x.v - b.x.v, c.y.v - b.y.v);
        let z = e1x * e2y - e1y * e2x;
        pos |= z > 0.0;
        neg |= z < 0.0;
    }
    match (pos, neg) {
        (true, false) => 1.0,
        (false, true) => -1.0,
        _ => 0.0,
    }
}

/// The closed edges of a ring.
fn closed_edges(pts: &[P]) -> Vec<(P, P)> {
    let n = pts.len();
    (0..n)
        .filter_map(|i| Some((pts.get(i)?.clone(), pts.get((i + 1) % n)?.clone())))
        .collect()
}

/// A closed region for `inside` and `outside`.
enum Region {
    Circle(P, Ad),
    /// Center, half width, half height, unit axes.
    Frame(P, Ad, Ad, P, P),
    /// Center, semi-axes, unit axes.
    Ellipse(P, Ad, Ad, P, P),
    /// The ring and its orientation `±1`.
    Convex(Vec<P>, f64),
}

fn region(s: &Sym, ch: &mut Choices) -> Result<Region, Fail> {
    if let Some((c, r)) = s.circle() {
        return Ok(Region::Circle(c, r));
    }
    if s.arc().is_some() {
        return Err(unsupported("the inside of an arc (it is no closed region)"));
    }
    let e = s.ent().ok_or(Fail::Unresolved)?;
    match e.kind {
        EntityKind::Rect | EntityKind::TextBox | EntityKind::RoundRect => {
            let (c, hw, hh, ux, uy) = e.frame().ok_or(Fail::Unresolved)?;
            Ok(Region::Frame(c, hw, hh, ux, uy))
        }
        EntityKind::Ellipse => {
            let ux = P::polar(&e.a(4));
            let uy = ux.perp();
            Ok(Region::Ellipse(e.pt(0), e.a(2), e.a(3), ux, uy))
        }
        EntityKind::Polygon => {
            if e.rings.len() > 1 {
                return Err(unsupported("a region with holes"));
            }
            let pts = e.ring(0).ok_or(Fail::Unresolved)?;
            let s = ch.pick(|| convex_sign(&pts));
            if s.abs() > 0.0 {
                Ok(Region::Convex(pts, s))
            } else {
                Err(unsupported("a region that is not convex"))
            }
        }
        EntityKind::Slot => Err(unsupported("a slot as a region")),
        _ => Err(Fail::Unresolved),
    }
}

/// A convex operand for `no_overlap`.
enum Conv {
    Round(P, Ad),
    Poly(Vec<P>, bool),
}

fn conv(s: &Sym) -> Option<Conv> {
    if let Some(p) = s.point() {
        return Some(Conv::Round(p, Ad::c(0.0)));
    }
    if let Some((c, r)) = s.circle() {
        return Some(Conv::Round(c, r));
    }
    if let Some(points) = s.arc_points() {
        return Some(Conv::Poly(points, false));
    }
    Some(Conv::Poly(s.vertices()?, s.is_closed()))
}

impl Conv {
    /// Smallest and largest projection onto `u`.
    fn extent(&self, u: &P) -> (Ad, Ad) {
        match self {
            Conv::Round(c, r) => {
                let m = c.dot(u);
                (&m - r, &m + r)
            }
            Conv::Poly(pts, _) => {
                let proj: Vec<Ad> = pts.iter().map(|p| p.dot(u)).collect();
                let vals: Vec<f64> = proj.iter().map(|a| a.v).collect();
                let neg: Vec<f64> = vals.iter().map(|v| -v).collect();
                let hi = proj.get(argmax(&vals)).cloned().unwrap_or_default();
                let lo = proj.get(argmax(&neg)).cloned().unwrap_or_default();
                (lo, hi)
            }
        }
    }

    /// Edge normals: the candidate separating axes.
    fn axes(&self) -> Vec<P> {
        match self {
            Conv::Round(..) => Vec::new(),
            Conv::Poly(pts, closed) => {
                let edges = if *closed {
                    closed_edges(pts)
                } else {
                    pts.windows(2)
                        .filter_map(|w| Some((w.first()?.clone(), w.get(1)?.clone())))
                        .collect()
                };
                let mut out = Vec::new();
                for (a, b) in edges {
                    let u = b.sub(&a).unit();
                    if !*closed {
                        out.push(u.clone());
                    }
                    out.push(u.perp());
                }
                out
            }
        }
    }

    fn center(&self) -> (f64, f64) {
        match self {
            Conv::Round(c, _) => (c.x.v, c.y.v),
            Conv::Poly(pts, _) => {
                let n = pts.len().max(1) as f64;
                let sx = pts.iter().fold(0.0, |s, p| s + p.x.v);
                let sy = pts.iter().fold(0.0, |s, p| s + p.y.v);
                (sx / n, sy / n)
            }
        }
    }
}

/// `b` minus `a` along `u`: positive when `a` lies entirely before `b`.
fn gap(a: &Conv, b: &Conv, u: &P) -> Ad {
    let (_, a_hi) = a.extent(u);
    let (b_lo, _) = b.extent(u);
    b_lo - a_hi
}

/// Rows making `dst` the image of `src`: points through `tf`, lengths kept, rotations through `rot`.
fn map_onto(
    src: &Sym,
    dst: &Sym,
    tf: &dyn Fn(&P) -> P,
    rot: &dyn Fn(&Ent, usize) -> Ad,
    out: &mut Out,
) -> Result<(), Fail> {
    if let (Some(p), Some(q)) = (src.point(), dst.point()) {
        out.eq2(q.sub(&tf(&p)));
        return Ok(());
    }
    if let (Some((a0, a1)), Some((b0, b1))) = (src.segment(), dst.segment()) {
        out.eq2(b0.sub(&tf(&a0)));
        out.eq2(b1.sub(&tf(&a1)));
        return Ok(());
    }
    let (Some(a), Some(b)) = (src.ent(), dst.ent()) else {
        return Err(unsupported("a copy between these operands"));
    };
    if a.kind != b.kind || a.slots != b.slots || a.rings != b.rings {
        return Err(unsupported("a copy between entities of different shape"));
    }
    if a.kind == EntityKind::Line {
        // A line's through-point may slide along it: the image only has to lie on the copy.
        let ub = P::polar(&b.a(2));
        out.eq(ub.cross(&tf(&a.pt(0)).sub(&b.pt(0))), Unit::Len);
        out.eq(ub.cross(&P::polar(&rot(a, 2))), Unit::Ang);
        return Ok(());
    }
    let mut i = 0;
    while let Some(slot) = a.slots.get(i) {
        match slot {
            Slot::X => {
                out.eq2(b.pt(i).sub(&tf(&a.pt(i))));
                i += 2;
            }
            Slot::Y => i += 1,
            Slot::Len => {
                out.eq(b.a(i) - a.a(i), Unit::Len);
                i += 1;
            }
            Slot::Sweep => {
                out.eq(b.a(i) - a.a(i), Unit::Ang);
                i += 1;
            }
            Slot::Rot => {
                out.eq((b.a(i) - rot(a, i)).wrap_angle(), Unit::Ang);
                i += 1;
            }
        }
    }
    Ok(())
}

/// Rows keeping a reference at its start value.
fn fixed_rows(now: &Sym, then: &Sym, out: &mut Out) -> Result<(), Fail> {
    match (now, then) {
        (Sym::Point(p), Sym::Point(p0)) => out.eq2(p.sub(p0)),
        (Sym::Dir(u), Sym::Dir(u0)) => out.eq(u.cross(u0), Unit::Ang),
        (Sym::Line { p, u }, Sym::Line { p: p0, u: u0 }) => {
            out.eq(u.cross(u0), Unit::Ang);
            out.eq(u0.cross(&p.sub(p0)), Unit::Len);
        }
        (Sym::Segment { a, b }, Sym::Segment { a: a0, b: b0 }) => {
            out.eq2(a.sub(a0));
            out.eq2(b.sub(b0));
        }
        _ => return Err(unsupported("`fixed` on a derived entity that moves")),
    }
    Ok(())
}

/// Evaluates one constraint into `out`.
pub(crate) fn eval(kind: &ConstraintKind, env: &mut Env<'_, '_>, out: &mut Out) -> Result<(), Fail> {
    use ConstraintKind as K;
    match kind {
        K::Coincident(a, b) => {
            let (p, q) = (env.pt(a)?, env.pt(b)?);
            out.eq2(p.sub(&q));
        }
        K::On { point, curve } => {
            let q = env.pt(point)?;
            let c = env.res(curve)?;
            if let Some((p, u)) = c.linear() {
                out.eq(u.cross(&q.sub(&p)), Unit::Len);
            } else if let Some((cc, r)) = c.round() {
                out.eq(q.sub(&cc).norm() - r, Unit::Len);
                // On an arc, not only on its circle: the point's angle from the center stays within the
                // sweep, `0 <= wrap(angle − mid) ± sweep / 2`.
                if let Some((center, _, start, sweep)) = c.arc() {
                    let d = q.sub(&center);
                    let angle = Ad::atan2(&d.y, &d.x);
                    let mid = start + sweep.clone() * 0.5;
                    let off = (angle - mid).wrap_angle();
                    let half = sweep.abs() * 0.5;
                    out.le(off.clone() - half.clone(), Unit::Ang);
                    out.le(-off - half, Unit::Ang);
                }
            } else if let Some(edges) = c.outline_edges() {
                let i = env.ch.index(|| {
                    let d: Vec<f64> = edges.iter().map(|(a, b)| -seg_dist(&q, a, b)).collect();
                    argmax(&d)
                });
                let (a, b) = edges.get(i).ok_or(Fail::Unresolved)?;
                let u = b.sub(a).unit();
                out.eq(u.cross(&q.sub(a)), Unit::Len);
                // On the edge, not only on its carrier line: `0 <= t <= |b − a|`.
                let t = u.dot(&q.sub(a));
                out.le(-t.clone(), Unit::Len);
                out.le(t - b.sub(a).norm(), Unit::Len);
            } else {
                return Err(unsupported("a point on this kind of curve"));
            }
        }
        K::Fixed(r) => match r {
            // Whole entities are constants of the model; literal values cannot move.
            Ref::Entity(_) | Ref::Value(_) => {}
            _ => {
                let now = env.res(r)?;
                let then = env.cx.resolve_const(r)?;
                fixed_rows(&now, &then, out)?;
            }
        },
        // Whole entities lose their shape unknowns in the model; anything else has no shape to keep.
        K::Rigid(_) => {}
        K::At { point, at } => {
            let p = env.pt(point)?;
            out.eq2(p.sub(&P::c(len_f(at.x), len_f(at.y))));
        }
        K::Midpoint { point, of } => {
            let p = env.pt(point)?;
            let (a, b) = env.res(of)?.segment().ok_or(Fail::Unresolved)?;
            out.eq2(p.sub(&a.mid(&b)));
        }
        K::Concentric(a, b) => {
            let ((c1, _), (c2, _)) = (env.round(a)?, env.round(b)?);
            out.eq2(c1.sub(&c2));
        }
        K::Horizontal(r) => {
            let u = env.dir(r)?;
            out.eq(u.y, Unit::Ang);
        }
        K::Vertical(r) => {
            let u = env.dir(r)?;
            out.eq(u.x, Unit::Ang);
        }
        K::Parallel(a, b) => {
            let (u, v) = (env.dir(a)?, env.dir(b)?);
            out.eq(u.cross(&v), Unit::Ang);
        }
        K::Perpendicular(a, b) => {
            let (u, v) = (env.dir(a)?, env.dir(b)?);
            out.eq(u.dot(&v), Unit::Ang);
        }
        K::Collinear(a, b) => {
            let ((pa, ua), (pb, ub)) = (env.linear(a)?, env.linear(b)?);
            out.eq(ua.cross(&ub), Unit::Ang);
            out.eq(ua.cross(&pb.sub(&pa)), Unit::Len);
        }
        K::Tangent(a, b) => {
            let (sa, sb) = (env.res(a)?, env.res(b)?);
            let line_round = match (sa.linear(), sb.round()) {
                (Some(l), Some(c)) => Some((l, c)),
                _ => match (sb.linear(), sa.round()) {
                    (Some(l), Some(c)) => Some((l, c)),
                    _ => None,
                },
            };
            if let Some(((p, u), (c, r))) = line_round {
                let d = u.cross(&c.sub(&p));
                let s = env.ch.sign(d.v);
                out.eq(d.signed(s) - r, Unit::Len);
            } else if let (Some((c1, r1)), Some((c2, r2))) = (sa.round(), sb.round()) {
                let d = c2.sub(&c1).norm();
                let internal = env.ch.pick(|| {
                    let ext = (d.v - (r1.v + r2.v)).abs();
                    let int = (d.v - (r1.v - r2.v).abs()).abs();
                    if int < ext { 1.0 } else { 0.0 }
                });
                if internal > 0.5 {
                    let diff = &r1 - &r2;
                    let s = env.ch.sign(diff.v);
                    out.eq(d - diff.signed(s), Unit::Len);
                } else {
                    out.eq(d - r1 - r2, Unit::Len);
                }
            } else {
                return Err(unsupported("tangency between these curves"));
            }
        }
        K::Angle { a, b, value } => {
            let (u, v) = (env.dir(a)?, env.dir(b)?);
            let m = Ad::atan2(&u.cross(&v), &u.dot(&v));
            env.target(out, m, value, rad, Unit::Ang)?;
        }
        K::Dist { a, b, value } => {
            let m = distance(&env.res(a)?, &env.res(b)?, false)?;
            env.target(out, m, value, nm, Unit::Len)?;
        }
        K::Clearance { a, b, value } => {
            let m = distance(&env.res(a)?, &env.res(b)?, true)?;
            env.target(out, m, value, nm, Unit::Len)?;
        }
        K::DistX { a, b, value } => {
            let (p, q) = (env.pt(a)?, env.pt(b)?);
            env.target(out, q.x - p.x, value, nm, Unit::Len)?;
        }
        K::DistY { a, b, value } => {
            let (p, q) = (env.pt(a)?, env.pt(b)?);
            env.target(out, q.y - p.y, value, nm, Unit::Len)?;
        }
        K::Length { of, value } => {
            let m = env.length(of)?;
            env.target(out, m, value, nm, Unit::Len)?;
        }
        K::Radius { of, value } => {
            let (_, r) = env.round(of)?;
            env.target(out, r, value, nm, Unit::Len)?;
        }
        K::Diameter { of, value } => {
            let (_, r) = env.round(of)?;
            env.target(out, r * 2.0, value, nm, Unit::Len)?;
        }
        K::Equal(a, b) => {
            let (sa, sb) = (env.res(a)?, env.res(b)?);
            if let (Some((_, ra)), Some((_, rb))) = (sa.round(), sb.round()) {
                out.eq(ra - rb, Unit::Len);
            } else if let (Some(la), Some(lb)) = (sa.length(), sb.length()) {
                out.eq(la - lb, Unit::Len);
            } else {
                return Err(unsupported("`equal` between these operands"));
            }
        }
        K::Ratio { a, b, value } => {
            let (la, lb) = (env.length(a)?, env.length(b)?);
            env.target(out, la / lb, value, ratio, Unit::Ratio)?;
        }
        K::Symmetric { a, b, about } => {
            let (pa, pb) = (env.pt(a)?, env.pt(b)?);
            let (p, u) = env.linear(about)?;
            out.eq(u.dot(&pb.sub(&pa)), Unit::Len);
            out.eq(u.cross(&pa.mid(&pb).sub(&p)), Unit::Len);
        }
        K::Align { axis, refs } | K::Distribute { axis, refs } | K::Order { axis, refs } => {
            let x = *axis == Axis::X;
            let mut cs = Vec::with_capacity(refs.len());
            for r in refs {
                cs.push(env.pt(r)?.coord(x).clone());
            }
            match kind {
                K::Align { .. } => {
                    if let Some(first) = cs.first() {
                        for c in cs.iter().skip(1) {
                            out.eq(c - first, Unit::Len);
                        }
                    }
                }
                K::Distribute { .. } => {
                    for w in cs.windows(3) {
                        if let [a, b, c] = w {
                            out.eq((c - b) - (b - a), Unit::Len);
                        }
                    }
                }
                _ => {
                    for w in cs.windows(2) {
                        if let [a, b] = w {
                            out.le(a - b, Unit::Len);
                        }
                    }
                }
            }
        }
        K::Pattern { items, pattern } => {
            let mut syms = Vec::with_capacity(items.len());
            for r in items {
                syms.push(env.res(r)?);
            }
            let center = match pattern {
                Pattern::Circular { center, .. } => Some(env.pt(center)?),
                _ => None,
            };
            let Some(first) = syms.first() else {
                return Err(Fail::Unresolved);
            };
            for (k, s) in syms.iter().enumerate().skip(1) {
                let kf = k as f64;
                let turn = match pattern {
                    Pattern::Circular { step, .. } => ang_f(*step) * kf,
                    _ => 0.0,
                };
                let (cos, sin) = (Ad::c(math::cos(turn)), Ad::c(math::sin(turn)));
                let tf = |q: &P| -> P {
                    match pattern {
                        Pattern::Linear { step } => q.add(&P::c(len_f(step.x) * kf, len_f(step.y) * kf)),
                        Pattern::Circular { .. } => match &center {
                            Some(c) => c.add(&q.sub(c).rot(&cos, &sin)),
                            None => q.clone(),
                        },
                        Pattern::Matrix {
                            columns,
                            step_x,
                            step_y,
                        } => {
                            let cols = (*columns).max(1) as usize;
                            let (col, row) = ((k % cols) as f64, (k / cols) as f64);
                            q.add(&P::c(
                                len_f(step_x.x) * col + len_f(step_y.x) * row,
                                len_f(step_x.y) * col + len_f(step_y.y) * row,
                            ))
                        }
                    }
                };
                let rot = |e: &Ent, i: usize| e.a(i) + turn;
                map_onto(first, s, &tf, &rot, out)?;
            }
        }
        K::Mirror { a, b, about } => {
            let (p, u) = env.linear(about)?;
            let (sa, sb) = (env.res(a)?, env.res(b)?);
            let phi2 = Ad::atan2(&u.y, &u.x) * 2.0;
            let refl = |q: &P| -> P {
                let d = q.sub(&p);
                let k = d.dot(&u) * 2.0;
                p.add(&u.scale(&k).sub(&d))
            };
            // A mirrored arc runs counterclockwise from the image of its old end.
            let rot = |e: &Ent, i: usize| -> Ad {
                if e.kind == EntityKind::Arc {
                    &phi2 - (e.a(3) + e.a(4))
                } else {
                    &phi2 - e.a(i)
                }
            };
            map_onto(&sa, &sb, &refl, &rot, out)?;
        }
        K::Inside { what, region: reg } => {
            let w = env.res(what)?;
            let samples = w
                .samples()
                .ok_or_else(|| unsupported("`inside` for an unbounded operand"))?;
            let g = env.res(reg)?;
            match region(&g, env.ch)? {
                Region::Circle(c, r) => {
                    for (q, m) in samples {
                        out.le(q.sub(&c).norm() + m - &r, Unit::Len);
                    }
                }
                Region::Frame(c, hw, hh, ux, uy) => {
                    for (q, m) in samples {
                        let d = q.sub(&c);
                        let (lx, ly) = (d.dot(&ux), d.dot(&uy));
                        out.le(&lx + &m - &hw, Unit::Len);
                        out.le(-&lx + &m - &hw, Unit::Len);
                        out.le(&ly + &m - &hh, Unit::Len);
                        out.le(-&ly + &m - &hh, Unit::Len);
                    }
                }
                Region::Ellipse(c, rx, ry, ux, uy) => {
                    if w.round().is_some() {
                        return Err(unsupported("a circle inside an ellipse"));
                    }
                    for (q, _) in samples {
                        let d = q.sub(&c);
                        let (sx, sy) = (d.dot(&ux) / &rx, d.dot(&uy) / &ry);
                        out.le(&sx * &sx + &sy * &sy - 1.0, Unit::Ang);
                    }
                }
                Region::Convex(pts, s) => {
                    for (a, b) in closed_edges(&pts) {
                        let u = b.sub(&a).unit();
                        for (q, m) in &samples {
                            out.le(m - u.cross(&q.sub(&a)).signed(s), Unit::Len);
                        }
                    }
                }
            }
        }
        K::Outside { what, region: reg } => {
            let w = env.res(what)?;
            if w.point().is_none() && w.round().is_none() {
                return Err(unsupported("`outside` for a straight-edged shape"));
            }
            let samples = w.samples().ok_or(Fail::Unresolved)?;
            let g = env.res(reg)?;
            match region(&g, env.ch)? {
                Region::Circle(c, r) => {
                    for (q, m) in samples {
                        out.le(r.clone() + m - q.sub(&c).norm(), Unit::Len);
                    }
                }
                Region::Frame(c, hw, hh, ux, uy) => {
                    for (q, m) in samples {
                        let d = q.sub(&c);
                        let (lx, ly) = (d.dot(&ux), d.dot(&uy));
                        let sides = [&lx - &hw, -&lx - &hw, &ly - &hh, -&ly - &hh];
                        let i = env
                            .ch
                            .index(|| argmax(&sides.iter().map(|a| a.v).collect::<Vec<_>>()));
                        let side = sides.get(i).cloned().ok_or(Fail::Unresolved)?;
                        out.le(m - side, Unit::Len);
                    }
                }
                Region::Ellipse(..) => return Err(unsupported("`outside` an ellipse")),
                Region::Convex(pts, s) => {
                    let edges = closed_edges(&pts);
                    for (q, m) in samples {
                        let outward: Vec<Ad> = edges
                            .iter()
                            .map(|(a, b)| -b.sub(a).unit().cross(&q.sub(a)).signed(s))
                            .collect();
                        let i = env
                            .ch
                            .index(|| argmax(&outward.iter().map(|a| a.v).collect::<Vec<_>>()));
                        let o = outward.get(i).cloned().ok_or(Fail::Unresolved)?;
                        out.le(m - o, Unit::Len);
                    }
                }
            }
        }
        K::NoOverlap(refs) => {
            let mut shapes = Vec::with_capacity(refs.len());
            for r in refs {
                let s = env.res(r)?;
                shapes.push(conv(&s).ok_or_else(|| unsupported("`no_overlap` for this operand"))?);
            }
            for (i, a) in shapes.iter().enumerate() {
                for b in shapes.iter().skip(i + 1) {
                    let along = env.ch.pick(|| {
                        let ((ax, ay), (bx, by)) = (a.center(), b.center());
                        let (dx, dy) = (bx - ax, by - ay);
                        if math::hypot(dx, dy) > 0.0 {
                            math::atan2(dy, dx)
                        } else {
                            0.0
                        }
                    });
                    let mut axes = vec![P::c(math::cos(along), math::sin(along))];
                    axes.extend(a.axes());
                    axes.extend(b.axes());
                    let j = env.ch.index(|| {
                        let mut gaps = Vec::with_capacity(2 * axes.len());
                        for u in &axes {
                            gaps.push(gap(a, b, u).v);
                            gaps.push(gap(a, b, &u.scale_f(-1.0)).v);
                        }
                        argmax(&gaps)
                    });
                    let u = axes.get(j / 2).cloned().ok_or(Fail::Unresolved)?;
                    let u = if j % 2 == 1 { u.scale_f(-1.0) } else { u };
                    out.le(-gap(a, b, &u), Unit::Len);
                }
            }
        }
        K::SameSide { refs, of } => {
            let (p, u) = env.linear(of)?;
            let mut side: Option<f64> = None;
            for r in refs {
                let samples = env
                    .res(r)?
                    .samples()
                    .ok_or_else(|| unsupported("`same_side` for an unbounded operand"))?;
                for (q, m) in samples {
                    let d = u.cross(&q.sub(&p));
                    let s = match side {
                        Some(s) => s,
                        None => {
                            let s = env.ch.sign(d.v);
                            side = Some(s);
                            s
                        }
                    };
                    out.le(m - d.signed(s), Unit::Len);
                }
            }
        }
    }
    Ok(())
}
