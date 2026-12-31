//! Symbolic geometry: entities, anchors and references evaluated at the current unknowns as
//! differentiable values. Anchors follow the definitions of `zap_geom::sketch` exactly (same corner order, same edge
//! directions, same arc parameters), only in floating point and with derivatives.

#[cfg(test)]
pub(crate) mod tests;

use crate::sketch::{
    AnchorRole, AnchorValue, CornerSel, Dir, EdgePart, EdgeSel, Entity, EntityKind, Ref, Resolved,
};
use zap_base::num::{Angle, Decimal, math};

use crate::solve::ad::{Ad, P};
use crate::solve::model::{Model, Slot, ang_f, len_f, params};

/// Why a constraint takes no part in the solve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fail {
    /// A reference does not resolve or has the wrong kind; `Sketch::validate` reports it.
    Unresolved,
    /// Valid, but the solver has no equations for it yet.
    Unsupported(String),
    /// A `param` target names no value of the right kind.
    MissingParam(String),
}

pub(crate) fn unsupported(what: impl Into<String>) -> Fail {
    Fail::Unsupported(what.into())
}

/// A whole entity as differentiable parameters (layout of `model::params`).
#[derive(Clone, Debug)]
pub(crate) struct Ent {
    pub(crate) kind: EntityKind,
    pub(crate) p: Vec<Ad>,
    pub(crate) slots: Vec<Slot>,
    pub(crate) rings: Vec<usize>,
    /// A rectangle whose own frame is mirrored (`Rect::mirrored`): its local y axis is clockwise from x.
    /// Not a parameter; the solver keeps it as it is.
    pub(crate) mirrored: bool,
}

fn mirrored_of(e: &Entity) -> bool {
    match e {
        Entity::Rect(r) | Entity::TextBox(crate::sketch::TextBox { rect: r, .. }) => r.mirrored,
        Entity::RoundRect(r) => r.rect.mirrored,
        _ => false,
    }
}

/// What a reference evaluates to. Directions and line directions are unit vectors.
#[derive(Clone, Debug)]
pub(crate) enum Sym {
    Point(P),
    Dir(P),
    Line { p: P, u: P },
    Segment { a: P, b: P },
    Ent(Ent),
}

pub(crate) fn dec_f(d: &Decimal) -> Option<f64> {
    // Rust's float parsing is correctly rounded in software, hence identical everywhere.
    d.to_string().parse::<f64>().ok()
}

fn dir_const(d: Dir) -> P {
    let (x, y) = (d.dx() as f64, d.dy() as f64);
    let n = math::hypot(x, y);
    if n > 0.0 {
        P::c(x / n, y / n)
    } else {
        P::c(1.0, 0.0)
    }
}

fn pt_const(p: zap_base::num::Point2) -> P {
    P::c(len_f(p.x), len_f(p.y))
}

/// The unit vector of a quarter turn `n`, exactly.
fn quadrant_unit(n: u8) -> Option<P> {
    match n {
        0 => Some(P::c(1.0, 0.0)),
        1 => Some(P::c(0.0, 1.0)),
        2 => Some(P::c(-1.0, 0.0)),
        3 => Some(P::c(0.0, -1.0)),
        _ => None,
    }
}

/// The unit vector at a constant angle; exact for multiples of 90°.
fn angle_unit(a: Angle) -> P {
    match a.quarter_turns() {
        Some(q) => quadrant_unit(q).unwrap_or_else(|| P::c(1.0, 0.0)),
        None => {
            let r = ang_f(a.normalized());
            P::c(math::cos(r), math::sin(r))
        }
    }
}

pub(crate) fn const_ent(e: &Entity) -> Ent {
    let p = params(e);
    Ent {
        kind: e.kind(),
        p: p.vals.into_iter().map(Ad::c).collect(),
        slots: p.slots,
        rings: p.rings,
        mirrored: mirrored_of(e),
    }
}

pub(crate) fn const_value(v: &AnchorValue) -> Sym {
    match v {
        AnchorValue::Point(p) => Sym::Point(pt_const(*p)),
        AnchorValue::Dir(d) => Sym::Dir(dir_const(*d)),
        AnchorValue::Line(l) => Sym::Line {
            p: pt_const(l.through),
            u: dir_const(l.dir),
        },
        AnchorValue::Segment(s) => Sym::Segment {
            a: pt_const(s.start),
            b: pt_const(s.end),
        },
    }
}

pub(crate) fn from_resolved(r: &Resolved) -> Sym {
    match r {
        Resolved::Value(v) => const_value(v),
        Resolved::Entity(e) => Sym::Ent(const_ent(e)),
    }
}

/// The current unknowns, for evaluating references.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ctx<'a> {
    pub(crate) m: &'a Model,
    pub(crate) x: &'a [f64],
    /// Differentiate by parameter index instead of by unknown, constants included: the gradient then
    /// tells how far a row moves when any stored value is rounded (see `engine::Solver::slack`).
    pub(crate) by_param: bool,
}

impl Ctx<'_> {
    fn param(&self, i: usize) -> Ad {
        let p0 = self.m.p0.get(i).copied().unwrap_or(0.0);
        let var = self.m.var_of.get(i).copied().flatten();
        let value = var.and_then(|v| self.x.get(v as usize).copied()).unwrap_or(p0);
        match var {
            _ if self.by_param => u32::try_from(i).map_or(Ad::c(value), |p| Ad::var(p, value)),
            Some(v) => Ad::var(v, value),
            None => Ad::c(p0),
        }
    }

    pub(crate) fn ent(&self, index: usize) -> Option<Ent> {
        let e = self.m.ents.get(index)?;
        Some(Ent {
            kind: e.kind,
            p: (e.base..e.base + e.len()).map(|i| self.param(i)).collect(),
            slots: e.slots.clone(),
            rings: e.rings.clone(),
            mirrored: mirrored_of(&e.start),
        })
    }

    fn is_fixed(&self, name: &str) -> bool {
        self.m
            .index
            .get(name)
            .and_then(|&i| self.m.ents.get(i))
            .is_some_and(|e| e.fixed)
    }

    /// The reference at the start values, as a constant.
    pub(crate) fn resolve_const(&self, r: &Ref) -> Result<Sym, Fail> {
        self.m
            .consts
            .resolve(r)
            .map(|res| from_resolved(&res))
            .map_err(|_| Fail::Unresolved)
    }

    /// The reference at the current unknowns. References into fixed geometry, and literal values, are
    /// constants; derived references (`intersect`, `project`, `nearest`, `offset`) and non-smooth anchors
    /// (`bbox`, polygon centers) are supported only on fixed geometry.
    pub(crate) fn resolve(&self, r: &Ref) -> Result<Sym, Fail> {
        match r {
            Ref::Value(v) => Ok(const_value(v)),
            Ref::Entity(name) => {
                let i = *self.m.index.get(name).ok_or(Fail::Unresolved)?;
                self.ent(i).map(Sym::Ent).ok_or(Fail::Unresolved)
            }
            Ref::Anchor { entity, role } => {
                // Anchors that do not exist are the sketch's to report.
                self.m.consts.resolve(r).map_err(|_| Fail::Unresolved)?;
                let i = *self.m.index.get(entity).ok_or(Fail::Unresolved)?;
                let e = self.ent(i).ok_or(Fail::Unresolved)?;
                match anchor(&e, role) {
                    Some(s) => Ok(s),
                    None if self.is_fixed(entity) => self.resolve_const(r),
                    None => Err(unsupported(format!(
                        "the anchor `{role}` of a {} that moves",
                        e.kind.name()
                    ))),
                }
            }
            Ref::Intersect { .. } | Ref::Project { .. } | Ref::Nearest { .. } | Ref::Offset { .. } => {
                let names = r.entity_names();
                if names.iter().any(|n| !self.m.index.contains_key(*n)) {
                    return Err(Fail::Unresolved);
                }
                if names.iter().all(|n| self.is_fixed(n)) {
                    self.resolve_const(r)
                } else {
                    Err(unsupported(format!(
                        "the derived reference `{r}` on geometry that moves"
                    )))
                }
            }
        }
    }
}

impl Ent {
    pub(crate) fn a(&self, i: usize) -> Ad {
        self.p.get(i).cloned().unwrap_or_default()
    }

    pub(crate) fn pt(&self, i: usize) -> P {
        P::new(self.a(i), self.a(i + 1))
    }

    /// The points of ring `r` (polyline: ring 0; polygon: outer ring 0, holes after).
    pub(crate) fn ring(&self, r: usize) -> Option<Vec<P>> {
        let n = *self.rings.get(r)?;
        let start: usize = self.rings.iter().take(r).sum();
        Some((0..n).map(|k| self.pt(2 * (start + k))).collect())
    }

    fn is_rect_like(&self) -> bool {
        matches!(
            self.kind,
            EntityKind::Rect | EntityKind::TextBox | EntityKind::RoundRect
        )
    }

    /// Center, half sizes and unit axes of a rectangle-like shape (a slot by its enclosing rectangle).
    pub(crate) fn frame(&self) -> Option<(P, Ad, Ad, P, P)> {
        if !(self.is_rect_like() || self.kind == EntityKind::Slot) {
            return None;
        }
        let ux = P::polar(&self.a(4));
        let uy = self.y_axis(&ux);
        Some((self.pt(0), self.a(2) * 0.5, self.a(3) * 0.5, ux, uy))
    }

    /// The unit local y axis for the unit local x axis `ux`.
    fn y_axis(&self, ux: &P) -> P {
        if self.mirrored {
            ux.perp().scale_f(-1.0)
        } else {
            ux.perp()
        }
    }

    /// `center + R(rotation) · (lx, ±ly)` for a framed shape (`−ly` when mirrored).
    fn local(&self, lx: &Ad, ly: &Ad) -> P {
        let rot = self.a(4);
        let (c, s) = (rot.cos(), rot.sin());
        let ly = if self.mirrored { -ly } else { ly.clone() };
        self.pt(0).add(&P::new(lx.clone(), ly).rot(&c, &s))
    }

    /// The corners of the enclosing rectangle in its own frame from the lower left (`sw se ne nw`):
    /// counterclockwise, clockwise when mirrored.
    fn corners(&self) -> Vec<P> {
        let (hw, hh) = (self.a(2) * 0.5, self.a(3) * 0.5);
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .iter()
            .map(|&(sx, sy)| self.local(&(&hw * sx), &(&hh * sy)))
            .collect()
    }

    /// Edge `i` of a rectangle-like shape, as `zap_geom::sketch` numbers and orients it; the straight part for a
    /// rounded rectangle.
    fn rect_edge(&self, i: usize) -> Option<(P, P)> {
        if i >= 4 {
            return None;
        }
        if self.kind == EntityKind::RoundRect {
            let (w, h) = (self.a(2) * 0.5, self.a(3) * 0.5);
            let r = self.a(5);
            let (iw, ih) = (&w - &r, &h - &r);
            let ((ax, ay), (bx, by)) = match i {
                0 => ((-&iw, -&h), (iw.clone(), -&h)),
                1 => ((w.clone(), -&ih), (w.clone(), ih.clone())),
                2 => ((iw.clone(), h.clone()), (-&iw, h.clone())),
                _ => ((-&w, ih.clone()), (-&w, -&ih)),
            };
            return Some((self.local(&ax, &ay), self.local(&bx, &by)));
        }
        let c = self.corners();
        Some((c.get(i)?.clone(), c.get((i + 1) % 4)?.clone()))
    }

    fn slot_parts(&self) -> (Ad, Ad) {
        ((self.a(2) - self.a(3)) * 0.5, self.a(3) * 0.5)
    }
}

fn point(p: P) -> Option<Sym> {
    Some(Sym::Point(p))
}

fn unit_param(t: &Decimal) -> Option<f64> {
    let v = dec_f(t)?;
    (0.0..=1.0).contains(&v).then_some(v)
}

/// Anchors of a segment, also used for edges.
fn seg_anchor(a: &P, b: &P, role: &AnchorRole) -> Option<Sym> {
    use AnchorRole as R;
    let u = || b.sub(a).unit();
    match role {
        R::Start | R::Origin => point(a.clone()),
        R::End => point(b.clone()),
        R::Mid | R::Center | R::Centroid => point(a.mid(b)),
        R::At(t) => point(a.lerp(b, unit_param(t)?)),
        R::Dir => Some(Sym::Dir(u())),
        R::Normal => Some(Sym::Dir(u().perp())),
        R::AxisX => Some(Sym::Line { p: a.clone(), u: u() }),
        R::AxisY => Some(Sym::Line {
            p: a.clone(),
            u: u().perp(),
        }),
        _ => None,
    }
}

fn edge_value(a: P, b: P, part: &Option<EdgePart>) -> Option<Sym> {
    match part {
        None => Some(Sym::Segment { a, b }),
        Some(p) => seg_anchor(&a, &b, &p.role()),
    }
}

fn axes(p: &P, u: P, role: &AnchorRole) -> Option<Sym> {
    match role {
        AnchorRole::AxisX => Some(Sym::Line { p: p.clone(), u }),
        AnchorRole::AxisY => Some(Sym::Line {
            p: p.clone(),
            u: u.perp(),
        }),
        _ => None,
    }
}

/// Anchors of circles and arcs; `arc` is `(start, sweep)`.
fn round_anchor(c: &P, r: &Ad, arc: Option<(Ad, Ad)>, role: &AnchorRole) -> Option<Sym> {
    use AnchorRole as R;
    let at = |u: P| point(c.add(&u.scale(r)));
    match (role, arc) {
        (R::Center | R::Origin | R::Centroid, _) => point(c.clone()),
        (R::Quadrant(n), _) => at(quadrant_unit(*n)?),
        (R::AtAngle(a), _) => at(angle_unit(*a)),
        (R::Tangent(a), _) => Some(Sym::Dir(angle_unit(*a).perp())),
        (R::AxisX | R::AxisY, _) => axes(c, P::c(1.0, 0.0), role),
        (R::Start | R::End, None) => at(P::c(1.0, 0.0)),
        (R::Mid, None) => at(P::c(-1.0, 0.0)),
        (R::Start, Some((s, _))) => at(P::polar(&s)),
        (R::End, Some((s, w))) => at(P::polar(&(s + w))),
        (R::Mid, Some((s, w))) => at(P::polar(&(s + w * 0.5))),
        (R::At(t), Some((s, w))) => at(P::polar(&(s + w * unit_param(t)?))),
        _ => None,
    }
}

fn corner_index(sel: &CornerSel) -> Option<usize> {
    match sel {
        CornerSel::Sw => Some(0),
        CornerSel::Se => Some(1),
        CornerSel::Ne => Some(2),
        CornerSel::Nw => Some(3),
        CornerSel::Index(i) => Some(*i),
        CornerSel::Hole { .. } => None,
    }
}

/// The anchor `role` of `e` as a differentiable value; `None` where the anchor has no smooth form here
/// (`bbox`, centers of chains and polygons) or does not exist.
pub(crate) fn anchor(e: &Ent, role: &AnchorRole) -> Option<Sym> {
    use AnchorRole as R;
    use EntityKind as K;
    if let R::Local(v) = role {
        let off = P::c(len_f(v.x), len_f(v.y));
        return match e.kind {
            K::Point => point(e.pt(0).add(&off)),
            K::Rect | K::TextBox | K::RoundRect => point(e.local(&off.x, &off.y)),
            _ => None,
        };
    }
    match e.kind {
        K::Point => match role {
            R::Center | R::Origin | R::Centroid => point(e.pt(0)),
            _ => axes(&e.pt(0), P::c(1.0, 0.0), role),
        },
        K::Segment => seg_anchor(&e.pt(0), &e.pt(2), role),
        K::Line | K::Ray => {
            let (p, u) = (e.pt(0), P::polar(&e.a(2)));
            match role {
                R::Origin => point(p),
                R::Start if e.kind == K::Ray => point(p),
                R::Dir => Some(Sym::Dir(u)),
                R::Normal => Some(Sym::Dir(u.perp())),
                _ => axes(&p, u, role),
            }
        }
        K::Circle => round_anchor(&e.pt(0), &e.a(2), None, role),
        K::Arc => round_anchor(&e.pt(0), &e.a(2), Some((e.a(3), e.a(4))), role),
        K::Ellipse => {
            let c = e.pt(0);
            let rot = e.a(4);
            let on = |u: P| {
                let local = P::new(&e.a(2) * &u.x, &e.a(3) * &u.y);
                point(c.add(&local.rot(&rot.cos(), &rot.sin())))
            };
            match role {
                R::Center | R::Origin | R::Centroid => point(c.clone()),
                R::Quadrant(n) => on(quadrant_unit(*n)?),
                R::AtAngle(t) => on(angle_unit(*t)),
                _ => axes(&c, P::polar(&rot), role),
            }
        }
        K::Polyline => {
            let pts = e.ring(0)?;
            match role {
                R::Start | R::Origin => point(pts.first()?.clone()),
                R::End => point(pts.last()?.clone()),
                R::Vertex(i) => point(pts.get(*i)?.clone()),
                R::Edge(EdgeSel::Index(i), part) => {
                    edge_value(pts.get(*i)?.clone(), pts.get(i + 1)?.clone(), part)
                }
                _ => None,
            }
        }
        K::Polygon => {
            let ring_edge = |ring: usize, i: usize, part: &Option<EdgePart>| {
                let pts = e.ring(ring)?;
                let n = pts.len();
                if n < 2 {
                    return None;
                }
                edge_value(pts.get(i)?.clone(), pts.get((i + 1) % n)?.clone(), part)
            };
            match role {
                R::Corner(CornerSel::Index(i)) | R::Vertex(i) => point(e.ring(0)?.get(*i)?.clone()),
                R::Corner(CornerSel::Hole { hole, index }) => point(e.ring(hole + 1)?.get(*index)?.clone()),
                R::Edge(EdgeSel::Index(i), part) => ring_edge(0, *i, part),
                R::Edge(EdgeSel::Hole { hole, index }, part) => ring_edge(hole + 1, *index, part),
                R::Origin => point(e.ring(0)?.first()?.clone()),
                _ => None,
            }
        }
        K::Rect | K::TextBox | K::RoundRect => {
            let c = e.pt(0);
            match role {
                R::Center | R::Origin | R::Centroid => point(c),
                R::Corner(sel) => point(e.corners().get(corner_index(sel)?)?.clone()),
                R::Edge(sel, part) => {
                    let i = match sel {
                        EdgeSel::Bottom => 0,
                        EdgeSel::Right => 1,
                        EdgeSel::Top => 2,
                        EdgeSel::Left => 3,
                        EdgeSel::Index(i) => *i,
                        EdgeSel::Hole { .. } => return None,
                    };
                    let (a, b) = e.rect_edge(i)?;
                    edge_value(a, b, part)
                }
                R::AxisY => Some(Sym::Line {
                    p: c,
                    u: e.y_axis(&P::polar(&e.a(4))),
                }),
                _ => axes(&c, P::polar(&e.a(4)), role),
            }
        }
        K::Slot => {
            let c = e.pt(0);
            let u = P::polar(&e.a(4));
            let (k, hw) = e.slot_parts();
            let zero = Ad::c(0.0);
            match role {
                R::Center | R::Origin | R::Centroid => point(c),
                R::Start => point(e.local(&-&k, &zero)),
                R::End => point(e.local(&k, &zero)),
                R::Dir => Some(Sym::Dir(u)),
                R::Normal => Some(Sym::Dir(u.perp())),
                R::Edge(sel, part) => {
                    let (a, b) = match sel {
                        EdgeSel::Bottom | EdgeSel::Index(0) => (e.local(&-&k, &-&hw), e.local(&k, &-&hw)),
                        EdgeSel::Top | EdgeSel::Index(1) => (e.local(&k, &hw), e.local(&-&k, &hw)),
                        _ => return None,
                    };
                    edge_value(a, b, part)
                }
                _ => axes(&c, u, role),
            }
        }
    }
}

/// Geometry queries the constraints use.
impl Sym {
    pub(crate) fn point(&self) -> Option<P> {
        match self {
            Sym::Point(p) => Some(p.clone()),
            Sym::Ent(e) if e.kind == EntityKind::Point => Some(e.pt(0)),
            _ => None,
        }
    }

    /// A point on the carrier line and its unit direction.
    pub(crate) fn linear(&self) -> Option<(P, P)> {
        match self {
            Sym::Line { p, u } => Some((p.clone(), u.clone())),
            Sym::Segment { a, b } => Some((a.clone(), b.sub(a).unit())),
            Sym::Ent(e) => match e.kind {
                EntityKind::Segment => Some((e.pt(0), e.pt(2).sub(&e.pt(0)).unit())),
                EntityKind::Line | EntityKind::Ray => Some((e.pt(0), P::polar(&e.a(2)))),
                _ => None,
            },
            _ => None,
        }
    }

    /// The unit direction of a direction, line or segment.
    pub(crate) fn dir(&self) -> Option<P> {
        match self {
            Sym::Dir(u) => Some(u.clone()),
            other => other.linear().map(|(_, u)| u),
        }
    }

    pub(crate) fn segment(&self) -> Option<(P, P)> {
        match self {
            Sym::Segment { a, b } => Some((a.clone(), b.clone())),
            Sym::Ent(e) if e.kind == EntityKind::Segment => Some((e.pt(0), e.pt(2))),
            _ => None,
        }
    }

    /// Center and radius of a circle (not an arc: its missing part is no copper or edge of it).
    pub(crate) fn circle(&self) -> Option<(P, Ad)> {
        match self {
            Sym::Ent(e) if e.kind == EntityKind::Circle => Some((e.pt(0), e.a(2))),
            _ => None,
        }
    }

    /// Center, radius, start angle and sweep (counterclockwise) of an arc.
    pub(crate) fn arc(&self) -> Option<(P, Ad, Ad, Ad)> {
        match self {
            Sym::Ent(e) if e.kind == EntityKind::Arc => Some((e.pt(0), e.a(2), e.a(3), e.a(4))),
            _ => None,
        }
    }

    /// The points that bound an arc: its ends and the points of its circle at the multiples of 90° its
    /// sweep passes (where the arc bulges furthest along the axes).
    pub(crate) fn arc_points(&self) -> Option<Vec<P>> {
        let (c, r, start, sweep) = self.arc()?;
        let at = |a: &Ad| c.add(&P::polar(a).scale(&r));
        let mut out = vec![at(&start), at(&(start.clone() + sweep.clone()))];
        let quarter = std::f64::consts::FRAC_PI_2;
        let (lo, hi) = (start.v.min(start.v + sweep.v), start.v.max(start.v + sweep.v));
        let mut k = (lo / quarter).ceil();
        while k * quarter < hi && out.len() < 8 {
            out.push(at(&Ad::c(k * quarter)));
            k += 1.0;
        }
        Some(out)
    }

    /// Whether the direction from an arc's center to `q` lies within its sweep (at the current values).
    pub(crate) fn arc_covers(&self, q: &P) -> Option<bool> {
        let (c, _, start, sweep) = self.arc()?;
        let d = q.sub(&c);
        let a = d.y.v.atan2(d.x.v);
        let tau = std::f64::consts::TAU;
        let (s, w) = if sweep.v < 0.0 {
            (start.v + sweep.v, -sweep.v)
        } else {
            (start.v, sweep.v)
        };
        let rel = (a - s).rem_euclid(tau);
        Some(w >= tau || rel <= w)
    }

    /// Center and radius of a circle or arc (its carrier circle).
    pub(crate) fn round(&self) -> Option<(P, Ad)> {
        match self {
            Sym::Ent(e) if matches!(e.kind, EntityKind::Circle | EntityKind::Arc) => Some((e.pt(0), e.a(2))),
            _ => None,
        }
    }

    pub(crate) fn ent(&self) -> Option<&Ent> {
        match self {
            Sym::Ent(e) => Some(e),
            _ => None,
        }
    }

    /// The length of a segment, arc or polyline.
    pub(crate) fn length(&self) -> Option<Ad> {
        if let Some((a, b)) = self.segment() {
            return Some(b.sub(&a).norm());
        }
        let e = self.ent()?;
        match e.kind {
            EntityKind::Arc => Some(e.a(2) * e.a(4)),
            EntityKind::Polyline => {
                let pts = e.ring(0)?;
                let mut total = Ad::c(0.0);
                for w in pts.windows(2) {
                    if let [a, b] = w {
                        total = total + b.sub(a).norm();
                    }
                }
                Some(total)
            }
            _ => None,
        }
    }

    /// The corner points of a straight-edged shape: a segment's ends, a chain's points, a polygon's outer
    /// ring, the corners of a (rounded) rectangle, text box or slot frame.
    pub(crate) fn vertices(&self) -> Option<Vec<P>> {
        if let Some((a, b)) = self.segment() {
            return Some(vec![a, b]);
        }
        let e = self.ent()?;
        match e.kind {
            EntityKind::Polyline | EntityKind::Polygon => e.ring(0),
            EntityKind::Rect | EntityKind::TextBox | EntityKind::RoundRect | EntityKind::Slot => {
                Some(e.corners())
            }
            _ => None,
        }
    }

    /// Whether the vertices form a closed ring (polygon or rectangle) rather than a chain.
    pub(crate) fn is_closed(&self) -> bool {
        self.ent().is_some_and(|e| {
            matches!(
                e.kind,
                EntityKind::Polygon
                    | EntityKind::Rect
                    | EntityKind::TextBox
                    | EntityKind::RoundRect
                    | EntityKind::Slot
            )
        })
    }

    /// The straight pieces of an outline, for `on`: a chain's edges, all rings of a polygon, a sharp
    /// rectangle's or text box's sides.
    pub(crate) fn outline_edges(&self) -> Option<Vec<(P, P)>> {
        let e = self.ent()?;
        let ring_edges = |pts: Vec<P>, closed: bool| {
            let n = pts.len();
            let count = if closed { n } else { n.saturating_sub(1) };
            (0..count)
                .filter_map(|i| Some((pts.get(i)?.clone(), pts.get((i + 1) % n)?.clone())))
                .collect::<Vec<_>>()
        };
        match e.kind {
            EntityKind::Polyline => Some(ring_edges(e.ring(0)?, false)),
            EntityKind::Polygon => {
                let mut out = Vec::new();
                for r in 0..e.rings.len() {
                    out.extend(ring_edges(e.ring(r)?, true));
                }
                Some(out)
            }
            EntityKind::Rect | EntityKind::TextBox => Some(ring_edges(e.corners(), true)),
            _ => None,
        }
    }

    /// Points with a margin that stand for the whole operand in containment and side constraints: a point
    /// itself, a circle by its center and radius, an arc by its ends and outermost points, a straight shape by
    /// its corners.
    pub(crate) fn samples(&self) -> Option<Vec<(P, Ad)>> {
        if let Some(p) = self.point() {
            return Some(vec![(p, Ad::c(0.0))]);
        }
        if let Some((c, r)) = self.circle() {
            return Some(vec![(c, r)]);
        }
        if let Some(points) = self.arc_points() {
            return Some(points.into_iter().map(|p| (p, Ad::c(0.0))).collect());
        }
        Some(self.vertices()?.into_iter().map(|p| (p, Ad::c(0.0))).collect())
    }
}
