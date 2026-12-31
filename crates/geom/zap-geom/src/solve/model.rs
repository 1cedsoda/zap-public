//! The numeric model of a sketch: every entity as a flat list of parameters in solver units (millimeters
//! and radians), which of them are unknowns, and the way back to integer entities.

use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

use crate::sketch::{
    Arc, Circle, Dir, Ellipse, Entity, EntityKind, Line, Point, Polygon, Polyline, Ray, Rect, RoundRect,
    Segment, Sketch, Slot as SlotShape, TextBox,
};
use zap_base::diag::Span;
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Angle, Nm, Point2};

/// Nanometers per solver length unit (millimeters keep board-sized values near 1, where f64 is densest).
const NM_PER_MM: f64 = 1e6;
/// Radians per microdegree.
const RAD_PER_UDEG: f64 = core::f64::consts::PI / 180_000_000.0;

/// What a parameter is, for patterns and mirrors: coordinates transform as points, lengths are kept,
/// rotations turn with the transform; a sweep is an angle that does not turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    X,
    Y,
    Len,
    Rot,
    Sweep,
}

pub(crate) fn len_f(n: Nm) -> f64 {
    n.to_mm_f64()
}

/// Not normalized, unlike `Angle::to_radians_f64`: a sweep of a full turn and rotations that a pattern
/// accumulates beyond one turn must keep their value, and the solver works on the unwrapped angle.
pub(crate) fn ang_f(a: Angle) -> f64 {
    a.0 as f64 * RAD_PER_UDEG
}

/// Half the stored resolution of a parameter in solver units: the most the write-back to whole
/// nanometers and microdegrees moves it.
pub(crate) fn resolution(slot: Slot) -> f64 {
    match slot {
        Slot::X | Slot::Y | Slot::Len => 0.5 / NM_PER_MM,
        Slot::Rot | Slot::Sweep => 0.5 * RAD_PER_UDEG,
    }
}

/// The inverse of [`len_f`], rounded half away from zero; `None` outside `i64`.
pub(crate) fn nm_of(mm: f64) -> Option<Nm> {
    round_f64_to_i64(mm * NM_PER_MM).map(Nm)
}

/// The inverse of [`ang_f`], not normalized (a sweep of a full turn stays one).
pub(crate) fn angle_of(rad: f64) -> Option<Angle> {
    round_f64_to_i64(rad / RAD_PER_UDEG).map(Angle)
}

pub(crate) fn dir_angle(d: Dir) -> f64 {
    zap_base::num::math::atan2(d.dy() as f64, d.dx() as f64)
}

/// The parameters of an entity in solver units, their slots, and the ring sizes of chains and polygons.
#[derive(Clone, Debug, Default)]
pub(crate) struct Params {
    pub(crate) vals: Vec<f64>,
    pub(crate) slots: Vec<Slot>,
    pub(crate) rings: Vec<usize>,
}

impl Params {
    fn pt(&mut self, p: Point2) {
        self.vals.push(len_f(p.x));
        self.vals.push(len_f(p.y));
        self.slots.push(Slot::X);
        self.slots.push(Slot::Y);
    }

    fn len(&mut self, n: Nm) {
        self.vals.push(len_f(n));
        self.slots.push(Slot::Len);
    }

    fn rot(&mut self, rad: f64) {
        self.vals.push(rad);
        self.slots.push(Slot::Rot);
    }

    fn sweep(&mut self, a: Angle) {
        self.vals.push(ang_f(a));
        self.slots.push(Slot::Sweep);
    }

    fn rect(&mut self, r: &Rect) {
        self.pt(r.center);
        self.len(r.width);
        self.len(r.height);
        self.rot(ang_f(r.rotation));
    }
}

/// The parameter layout of every entity kind (the order the symbolic layer reads them in):
/// point `x y`; segment `start end`; line and ray `point θ`; circle `center r`; arc `center r start
/// sweep`; ellipse `center rx ry rotation`; polyline and polygon the points ring by ring; rectangle and
/// text box `center w h rotation`; rounded rectangle the same and `radius`; slot `center length width
/// rotation`.
pub(crate) fn params(e: &Entity) -> Params {
    let mut p = Params::default();
    match e {
        Entity::Point(x) => p.pt(x.at),
        Entity::Segment(s) => {
            p.pt(s.start);
            p.pt(s.end);
        }
        Entity::Line(l) => {
            p.pt(l.through);
            p.rot(dir_angle(l.dir));
        }
        Entity::Ray(r) => {
            p.pt(r.origin);
            p.rot(dir_angle(r.dir));
        }
        Entity::Circle(c) => {
            p.pt(c.center);
            p.len(c.radius);
        }
        Entity::Arc(a) => {
            p.pt(a.center);
            p.len(a.radius);
            p.rot(ang_f(a.start));
            p.sweep(a.sweep);
        }
        Entity::Ellipse(el) => {
            p.pt(el.center);
            p.len(el.rx);
            p.len(el.ry);
            p.rot(ang_f(el.rotation));
        }
        Entity::Polyline(l) => {
            for q in &l.points {
                p.pt(*q);
            }
            p.rings.push(l.points.len());
        }
        Entity::Polygon(g) => {
            for ring in core::iter::once(&g.outer).chain(g.holes.iter()) {
                for q in ring {
                    p.pt(*q);
                }
                p.rings.push(ring.len());
            }
        }
        Entity::Rect(r) => p.rect(r),
        Entity::TextBox(t) => p.rect(&t.rect),
        Entity::RoundRect(r) => {
            p.rect(&r.rect);
            p.len(r.radius);
        }
        Entity::Slot(s) => {
            p.pt(s.center);
            p.len(s.length);
            p.len(s.width);
            p.rot(ang_f(s.rotation));
        }
    }
    p
}

/// Reads solved values back; a parameter that did not move keeps its exact original integer.
struct Back<'a> {
    vals: &'a [f64],
    moved: &'a [bool],
}

impl Back<'_> {
    fn is_moved(&self, i: usize) -> bool {
        self.moved.get(i).copied().unwrap_or(false)
    }

    fn val(&self, i: usize) -> f64 {
        self.vals.get(i).copied().unwrap_or(0.0)
    }

    fn nm(&self, i: usize, orig: Nm) -> Option<Nm> {
        if self.is_moved(i) {
            nm_of(self.val(i))
        } else {
            Some(orig)
        }
    }

    fn pt(&self, i: usize, orig: Point2) -> Option<Point2> {
        Some(Point2::new(self.nm(i, orig.x)?, self.nm(i + 1, orig.y)?))
    }

    /// A rotation or start angle, normalized into one turn when it changed by at least a microdegree.
    fn rot(&self, i: usize, orig: Angle) -> Option<Angle> {
        if !self.is_moved(i) {
            return Some(orig);
        }
        let new = angle_of(self.val(i))?;
        if new == orig {
            Some(orig)
        } else {
            Some(new.normalized())
        }
    }

    fn sweep(&self, i: usize, orig: Angle) -> Option<Angle> {
        if self.is_moved(i) {
            angle_of(self.val(i))
        } else {
            Some(orig)
        }
    }

    /// A direction is stored as a reduced integer vector that a microdegree angle does not express
    /// exactly, so it is only replaced when the angle changed by at least a microdegree.
    fn dir(&self, i: usize, orig: Dir) -> Option<Dir> {
        if !self.is_moved(i) {
            return Some(orig);
        }
        let new = angle_of(self.val(i))?.normalized();
        let old = angle_of(dir_angle(orig)).map(Angle::normalized);
        if old == Some(new) {
            Some(orig)
        } else {
            Some(Dir::from_angle(new))
        }
    }

    fn rect(&self, i: usize, r: &Rect) -> Option<Rect> {
        Some(Rect {
            center: self.pt(i, r.center)?,
            width: self.nm(i + 2, r.width)?,
            height: self.nm(i + 3, r.height)?,
            rotation: self.rot(i + 4, r.rotation)?,
            mirrored: r.mirrored,
        })
    }

    fn points(&self, start: usize, orig: &[Point2]) -> Option<Vec<Point2>> {
        orig.iter()
            .enumerate()
            .map(|(k, q)| self.pt(start + 2 * k, *q))
            .collect()
    }
}

/// The entity with the solved parameter values (in the layout of [`params`]); `None` if a value does not
/// fit 64-bit integers.
pub(crate) fn rebuild(e: &Entity, vals: &[f64], moved: &[bool]) -> Option<Entity> {
    let b = Back { vals, moved };
    Some(match e {
        Entity::Point(x) => Entity::Point(Point { at: b.pt(0, x.at)? }),
        Entity::Segment(s) => Entity::Segment(Segment::new(b.pt(0, s.start)?, b.pt(2, s.end)?)),
        Entity::Line(l) => Entity::Line(Line {
            through: b.pt(0, l.through)?,
            dir: b.dir(2, l.dir)?,
        }),
        Entity::Ray(r) => Entity::Ray(Ray {
            origin: b.pt(0, r.origin)?,
            dir: b.dir(2, r.dir)?,
        }),
        Entity::Circle(c) => Entity::Circle(Circle {
            center: b.pt(0, c.center)?,
            radius: b.nm(2, c.radius)?,
        }),
        Entity::Arc(a) => Entity::Arc(Arc {
            center: b.pt(0, a.center)?,
            radius: b.nm(2, a.radius)?,
            start: b.rot(3, a.start)?,
            sweep: b.sweep(4, a.sweep)?,
        }),
        Entity::Ellipse(el) => Entity::Ellipse(Ellipse {
            center: b.pt(0, el.center)?,
            rx: b.nm(2, el.rx)?,
            ry: b.nm(3, el.ry)?,
            rotation: b.rot(4, el.rotation)?,
        }),
        Entity::Polyline(l) => Entity::Polyline(Polyline {
            points: b.points(0, &l.points)?,
        }),
        Entity::Polygon(g) => {
            let outer = b.points(0, &g.outer)?;
            let mut at = 2 * g.outer.len();
            let mut holes = Vec::with_capacity(g.holes.len());
            for h in &g.holes {
                holes.push(b.points(at, h)?);
                at += 2 * h.len();
            }
            Entity::Polygon(Polygon { outer, holes })
        }
        Entity::Rect(r) => Entity::Rect(b.rect(0, r)?),
        Entity::TextBox(t) => Entity::TextBox(TextBox {
            rect: b.rect(0, &t.rect)?,
            text: t.text.clone(),
        }),
        Entity::RoundRect(r) => Entity::RoundRect(RoundRect {
            rect: b.rect(0, &r.rect)?,
            radius: b.nm(5, r.radius)?,
        }),
        Entity::Slot(s) => Entity::Slot(SlotShape {
            center: b.pt(0, s.center)?,
            length: b.nm(2, s.length)?,
            width: b.nm(3, s.width)?,
            rotation: b.rot(4, s.rotation)?,
        }),
    })
}

/// One entity of the model.
#[derive(Clone, Debug)]
pub(crate) struct EntModel {
    pub(crate) name: String,
    pub(crate) span: Span,
    /// The start values: the previous solution, or the sketch's own values.
    pub(crate) start: Entity,
    pub(crate) kind: EntityKind,
    /// Index of the first parameter in [`Model::p0`].
    pub(crate) base: usize,
    pub(crate) slots: Vec<Slot>,
    pub(crate) rings: Vec<usize>,
    pub(crate) fixed: bool,
}

impl EntModel {
    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }
}

/// The whole sketch as parameters and unknowns.
#[derive(Debug)]
pub(crate) struct Model {
    pub(crate) ents: Vec<EntModel>,
    pub(crate) index: BTreeMap<String, usize>,
    /// Start values of all parameters, in entity order.
    pub(crate) p0: Vec<f64>,
    /// The unknown of each parameter; `None` for parameters of fixed entities.
    pub(crate) var_of: Vec<Option<u32>>,
    /// The parameter of each unknown.
    pub(crate) param_of: Vec<usize>,
    /// The entity of each parameter.
    pub(crate) ent_of_param: Vec<usize>,
    /// The sketch at the start values, for references the solver treats as constants.
    pub(crate) consts: Sketch,
}

/// Whether a previous value can stand in for the sketch's entity: same kind and same parameter layout.
fn compatible(a: &Entity, b: &Entity) -> bool {
    if a.kind() != b.kind() {
        return false;
    }
    let (pa, pb) = (params(a), params(b));
    pa.slots.len() == pb.slots.len() && pa.rings == pb.rings
}

impl Model {
    /// Fixed entities take the sketch's values (a constant in the source wins); all others start from
    /// `previous` where it has a compatible entity of the same name.
    #[cfg(test)]
    pub(crate) fn build(
        sketch: &Sketch,
        previous: &BTreeMap<String, Entity>,
        fixed: &dyn Fn(&str) -> bool,
    ) -> Model {
        Model::build_with(sketch, previous, fixed, &|_| false)
    }

    /// [`Model::build`] where the lengths and angles of `rigid` entities are constants too: only their
    /// coordinates are unknowns.
    pub(crate) fn build_with(
        sketch: &Sketch,
        previous: &BTreeMap<String, Entity>,
        fixed: &dyn Fn(&str) -> bool,
        rigid: &dyn Fn(&str) -> bool,
    ) -> Model {
        let mut m = Model {
            ents: Vec::new(),
            index: BTreeMap::new(),
            p0: Vec::new(),
            var_of: Vec::new(),
            param_of: Vec::new(),
            ent_of_param: Vec::new(),
            consts: Sketch::new(),
        };
        for se in sketch.entities() {
            let is_fixed = fixed(&se.name);
            let is_rigid = rigid(&se.name);
            let start = match previous.get(&se.name) {
                Some(prev) if !is_fixed && compatible(prev, &se.entity) => prev.clone(),
                _ => se.entity.clone(),
            };
            let p = params(&start);
            let e_index = m.ents.len();
            let base = m.p0.len();
            for (v, slot) in p.vals.iter().zip(&p.slots) {
                if is_fixed || (is_rigid && !matches!(slot, Slot::X | Slot::Y)) {
                    m.var_of.push(None);
                } else {
                    let var = u32::try_from(m.param_of.len()).unwrap_or(u32::MAX);
                    m.var_of.push(Some(var));
                    m.param_of.push(m.p0.len());
                }
                m.ent_of_param.push(e_index);
                m.p0.push(*v);
            }
            // The names come from a sketch, which already rejected duplicates and bad names, so adding
            // them again cannot fail; unresolved references do not matter here.
            let added = if se.construction {
                m.consts.add_construction(se.name.clone(), start.clone(), se.span)
            } else {
                m.consts.add(se.name.clone(), start.clone(), se.span)
            };
            debug_assert!(added.is_ok(), "re-adding `{}` failed", se.name);
            m.index.insert(se.name.clone(), e_index);
            m.ents.push(EntModel {
                name: se.name.clone(),
                span: se.span,
                kind: start.kind(),
                start,
                base,
                slots: p.slots,
                rings: p.rings,
                fixed: is_fixed,
            });
        }
        m
    }

    pub(crate) fn var_count(&self) -> usize {
        self.param_of.len()
    }

    /// The start value of every unknown.
    pub(crate) fn x0(&self) -> Vec<f64> {
        self.param_of
            .iter()
            .map(|&p| self.p0.get(p).copied().unwrap_or(0.0))
            .collect()
    }

    /// What parameter `p` is (coordinate, length, angle), for its stored resolution.
    pub(crate) fn slot_of_param(&self, p: usize) -> Option<Slot> {
        let e = self.ents.get(*self.ent_of_param.get(p)?)?;
        e.slots.get(p.checked_sub(e.base)?).copied()
    }
}
