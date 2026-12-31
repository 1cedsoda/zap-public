//! Geometry in facts: the points and areas they state.
//!
//! The only place of the lowering that knows how a geometry value looks.

use std::sync::Arc;
use zap_base::num::{Angle, Nm, Point2};
use zap_geom::poly::{Join, Shape};
use zap_geom::value::{Curve, Region, TOLERANCE};
use zap_model::{OutlineSpec, Path, PlaceAnchor, ZoneShape};

use super::super::query;
use super::super::query::design::View;
use super::super::query::facts::Fact;
use super::super::query::fragment::Finding;
use super::super::query::geometry::{self, Fault, Leaves};
use super::super::query::path::Seg;
use super::super::query::quantity::Quantity;
use super::super::query::value::{Domain, Geometry, KernelCall, PointRef, Query, Sym, Value};
use super::Lowered;
use super::read::Read;

/// The call a geometry value stands for, by the name of its function or operator.
pub(super) fn call(value: &Value) -> Option<&KernelCall> {
    match value.plain() {
        Value::Kernel(call) => Some(call),
        Value::Some(of) => call(of),
        _ => None,
    }
}

pub(super) fn arg<'v>(call: &'v KernelCall, name: &str) -> Option<&'v Value> {
    call.args.iter().find(|(n, _)| **n == *name).map(|(_, v)| v)
}

/// The value of an optional argument, `None` where it is left out.
pub(in super::super) fn given(value: Option<&Value>) -> Option<&Value> {
    match value?.plain() {
        Value::None => None,
        Value::Some(of) => given(Some(of)),
        v => Some(v),
    }
}

/// The fields as the instance `at` reads them, for geometry over them.
struct Settled<'r, 'q, 'a> {
    read: &'r Read<'q, 'a>,
    at: usize,
}

impl Leaves for Settled<'_, '_, '_> {
    fn quantity(&mut self, sym: &Sym) -> Option<Quantity> {
        let view = View {
            design: self.read.design,
            at: self.at,
        };
        (sym.later().is_none() && !sym.has_query()).then(|| sym.eval(&view))
    }
}

impl Read<'_, '_> {
    pub fn length(&self, at: usize, value: Option<&Value>) -> Option<Nm> {
        let one = self.quantity(at, given(value)?)?.single()?;
        Nm::round_metres(&one).map(|(nm, _)| nm)
    }

    pub fn angle(&self, at: usize, value: Option<&Value>) -> Option<Angle> {
        let one = self.quantity(at, given(value)?)?.single()?;
        Angle::round_degrees(&one).map(|(angle, _)| angle)
    }

    /// The point of a part or a module that a placement holds on to.
    pub fn anchor(&self, at: usize, value: &Value) -> Option<PlaceAnchor> {
        if let Some(call) = call(value).filter(|c| matches!(&*c.name, "origin" | "center")) {
            let of = self.path_of(self.instance(at, arg(call, "of")?)?);
            return Some(match &*call.name {
                "origin" => PlaceAnchor::Origin(of),
                _ => PlaceAnchor::Center(of),
            });
        }
        // The same members of an instance inside another one are part of its path.
        if let Value::Object(path) = value.plain()
            && self.points(at, value).is_empty()
            && let Some((i, rest)) = self.below(at, path)
            && let [Seg::Name(member)] = rest.segs()
        {
            match &**member {
                "origin" => return Some(PlaceAnchor::Origin(self.path_of(i))),
                "center" => return Some(PlaceAnchor::Center(self.path_of(i))),
                _ => {}
            }
        }
        if let Some(i) = self.instance(at, value) {
            return Some(PlaceAnchor::Center(self.path_of(i)));
        }
        let points = self.points(at, value);
        let [(i, p)] = points.as_slice() else {
            return None;
        };
        let (i, p) = if self.is_component(*i) {
            (*i, *p)
        } else {
            // A net names a place where it has one pin.
            let pins = self.pins(self.design.net(*i, PointRef::Own(*p)));
            let [pin] = pins.as_slice() else { return None };
            *pin
        };
        Some(PlaceAnchor::Pin {
            part: self.path_of(i),
            pin: self.point_path(i, p),
        })
    }

    /// Whether a value waits for the places of parts.
    pub fn is_later(&self, at: usize, value: &Value) -> bool {
        matches!(self.force(at, value), Ok(Value::Later(_)))
    }

    /// The value with all geometry in it computed from the settled fields.
    pub fn force(&self, at: usize, value: &Value) -> Result<Value, Fault> {
        geometry::force(self.w, value, &mut Settled { read: self, at })
    }

    /// The curve of a value as a chain of points; a closed one ends where it starts.
    pub fn chain(&self, at: usize, value: &Value) -> Option<Vec<Point2>> {
        let value = self.force(at, given(Some(value))?).ok()?;
        let [curve] = geometry::curves_of(&value)? else {
            return None;
        };
        flat(curve)
    }

    /// The curves of a sketch and the edges of a region, each as in [`Read::chain`].
    pub fn chains(&self, at: usize, value: &Value) -> Option<Vec<Vec<Point2>>> {
        let value = given(Some(value))?;
        if let Value::Kernel(call) = value
            && let Some(members) = geometry::members(call)
        {
            let mut out = Vec::new();
            for member in &members {
                let member = self.force(at, member).ok()?;
                // A point is there for the relations and draws nothing.
                if geometry::point_of(&member).is_none() {
                    out.extend(self.chains(at, &member)?);
                }
            }
            return Some(out);
        }
        let value = self.force(at, value).ok()?;
        let Some(curves) = geometry::curves_of(&value) else {
            let rings = contours(&self.shape(at, Some(&value))?).into_iter();
            return Some(
                rings
                    .map(|r| r.iter().chain(r.first()).copied().collect())
                    .collect(),
            );
        };
        curves.iter().map(flat).collect()
    }
    /// The middle of the curve of a value, along the curve.
    pub fn middle(&self, at: usize, value: &Value) -> Option<Point2> {
        let value = self.force(at, given(Some(value))?).ok()?;
        let [curve] = geometry::curves_of(&value)? else {
            return None;
        };
        let half = zap_base::num::Rational::new(1, 2)?;
        curve.at(&zap_base::num::Bound::Exact(half)).ok()
    }

    /// Whether a value is geometry that nothing moves.
    pub fn is_fixed(&self, at: usize, value: &Value) -> bool {
        match self.force(at, value) {
            Ok(Value::Geometry(_)) => true,
            Ok(value) => geometry::point_of(&value).is_some(),
            Err(_) => false,
        }
    }

    /// Why a relation between shapes that nothing moves does not hold.
    pub fn relation_faults(&self, at: usize, relation: &Value) -> Vec<(zap_base::diag::Code, String)> {
        geometry::relation_faults(self.w, relation, &mut Settled { read: self, at })
    }
    pub fn point(&self, at: usize, value: Option<&Value>) -> Option<Point2> {
        geometry::point_of(&self.force(at, given(value)?).ok()?)
    }

    /// A stated area; `None` for one that solved poses decide.
    pub fn region(&self, at: usize, value: Option<&Value>) -> Option<Region> {
        match self.force(at, given(value)?).ok()?.plain() {
            Value::Geometry(of) => match &**of {
                Geometry::Region(region) => Some(region.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    /// What is wrong with the geometry in a value of a fact.
    fn geometry_faults(&self, at: usize, value: &Value, out: &mut Vec<Fault>) {
        match value.plain() {
            Value::Some(of) => self.geometry_faults(at, of, out),
            Value::List(items) => items.iter().for_each(|v| self.geometry_faults(at, v, out)),
            Value::Struct(of) => of
                .fields
                .iter()
                .for_each(|(_, v)| self.geometry_faults(at, v, out)),
            Value::Tuple(items) => {
                let mut ranges = items
                    .iter()
                    .filter_map(|v| self.quantity(at, v))
                    .filter(|q| q.single().is_none());
                out.extend(ranges.next().map(|q| Fault {
                    code: query::codes::NOT_EXACT,
                    message: format!(
                        "a position needs one value, not {q}: write `.nominal`, `.min` or `.max` of it"
                    ),
                    argument: None,
                }));
            }
            // The offset of a point is a position; its anchor is an object of the design.
            Value::Kernel(call) if matches!(&*call.name, "rel" | "pad_of") => {
                call.args
                    .iter()
                    .for_each(|(_, v)| self.geometry_faults(at, v, out));
            }
            Value::Kernel(_) => out.extend(self.force(at, value).err()),
            _ => {}
        }
    }

    /// What is wrong with the geometry in a fact.
    pub fn faults_of(&self, at: usize, fact: &Fact) -> Vec<Fault> {
        let mut out = Vec::new();
        self.geometry_faults(at, &Value::Struct(Arc::clone(&fact.value)), &mut out);
        out
    }

    pub fn shape(&self, at: usize, value: Option<&Value>) -> Option<Shape> {
        self.region(at, value)?.shape().ok()
    }

    /// The area of the curves of a value, drawn with a round pen.
    pub fn drawn(&self, at: usize, value: Option<&Value>, width: Option<&Value>) -> Option<Shape> {
        let width = self.length(at, width)?;
        let value = self.force(at, given(value)?).ok()?;
        let lines = geometry::curves_of(&value)?.iter().map(|c| c.drawn(width));
        let lines = lines.collect::<Result<Vec<_>, _>>().ok()?;
        Some(Shape::union_all(&lines)).filter(|s| !s.is_empty())
    }

    /// The area of a zone. A plain rectangle stays one, so that a tool can edit it by its size.
    pub fn zone_shape(&self, at: usize, value: Option<&Value>) -> Option<ZoneShape> {
        let Some(value) = given(value) else {
            return Some(ZoneShape::Outline);
        };
        let shape = self.shape(at, Some(value))?;
        Some(match rectangle(&shape) {
            Some((center, width, height)) => ZoneShape::Rect {
                center,
                width,
                height,
            },
            None => ZoneShape::Contours(contours(&shape)),
        })
    }

    /// The arguments of `fits(parts, margin:)`; no parts are all.
    fn fitted(&self, at: usize, call: &KernelCall) -> (Vec<Path>, Nm) {
        let margin = self.length(at, arg(call, "margin")).unwrap_or(Nm::ZERO);
        let parts = match arg(call, "parts").map(Value::plain) {
            Some(Value::Query(q)) if matches!(**q, Query::Domain(Domain::All | Domain::Instances)) => {
                Vec::new()
            }
            Some(parts) => {
                let parts = self.instances(at, parts).into_iter();
                parts.map(|i| self.path_of(i)).collect()
            }
            None => Vec::new(),
        };
        (parts, margin)
    }

    /// An area that follows from where parts lie: `x.courtyard` or `fits(..)`.
    pub fn solved_area(&self, at: usize, value: &Value) -> Option<ZoneShape> {
        let call = call(value)?;
        match &*call.name {
            "courtyard" => Some(ZoneShape::Around {
                parts: vec![self.path_of(self.instance(at, arg(call, "of")?)?)],
                margin: None,
            }),
            "fits" => {
                let (mut parts, margin) = self.fitted(at, call);
                if parts.is_empty() {
                    let all = 0..self.design.instances.len();
                    parts = all
                        .filter(|i| self.is_component(*i))
                        .map(|i| self.path_of(i))
                        .collect();
                }
                let margin = Some(margin);
                Some(ZoneShape::Around { parts, margin })
            }
            _ => None,
        }
    }

    pub fn outline(&self, at: usize, value: Option<&Value>, radius: Nm) -> Option<OutlineSpec> {
        let value = given(value)?;
        if let Some(call) = call(value).filter(|c| &*c.name == "fits") {
            let (parts, margin) = self.fitted(at, call);
            return Some(OutlineSpec::Fit {
                parts,
                margin,
                radius,
            });
        }
        let mut shape = self.shape(at, Some(value))?;
        if let Some((center, width, height)) = rectangle(&shape) {
            return Some(OutlineSpec::Rect {
                center,
                width,
                height,
                radius,
            });
        }
        if radius > Nm::ZERO {
            // Shrinking and growing back rounds the corners that point outwards and leaves the straight edges.
            let round = |s: Shape, by: i64| s.offset(Nm(by), Join::Round, TOLERANCE).ok();
            shape = round(round(shape, -radius.0)?, radius.0)?;
        }
        let largest = shape.polygons().iter().max_by_key(|p| p.double_area())?;
        let outer = largest.outer().points().to_vec();
        Some(if largest.holes().is_empty() {
            OutlineSpec::Polygon(outer)
        } else {
            let holes = largest.holes().iter().map(|h| h.points().to_vec()).collect();
            OutlineSpec::Area { outer, holes }
        })
    }
}

/// Reports the geometry in the facts of a layout or a drawing that has no value.
pub(super) fn faults(read: &Read<'_, '_>, out: &mut Lowered) {
    for (at, fact) in read
        .doubtful_facts()
        .filter(|(_, f)| matches!(&*f.facet, "layout" | "schematic" | "body" | "doc"))
    {
        for fault in read.faults_of(at, fact) {
            out.found(read, at, Finding::error(fault.code, fact.loc, fault.message));
        }
    }
}
/// The center and the size of a shape that is one rectangle along the axes.
fn rectangle(shape: &Shape) -> Option<(Point2, Nm, Nm)> {
    let [polygon] = shape.polygons() else { return None };
    let points = polygon.outer().points();
    if points.len() != 4 || !polygon.holes().is_empty() {
        return None;
    }
    let (lo, hi) = (points.iter().min()?, points.iter().max()?);
    let corners = points
        .iter()
        .all(|p| (p.x == lo.x || p.x == hi.x) && (p.y == lo.y || p.y == hi.y));
    let (width, height) = (hi.x.0 - lo.x.0, hi.y.0 - lo.y.0);
    let whole = width > 0 && height > 0 && width % 2 == 0 && height % 2 == 0;
    let center = Point2::new(Nm(lo.x.0 + width / 2), Nm(lo.y.0 + height / 2));
    (corners && whole).then_some((center, Nm(width), Nm(height)))
}

fn flat(curve: &Curve) -> Option<Vec<Point2>> {
    let mut points = curve.flatten().ok()?;
    if curve.is_closed() && points.first() != points.last() {
        points.extend(points.first().copied());
    }
    Some(points)
}
pub(super) fn contours(shape: &Shape) -> Vec<Vec<Point2>> {
    let rings = shape
        .polygons()
        .iter()
        .flat_map(|p| [p.outer()].into_iter().chain(p.holes()));
    rings.map(|c| c.points().to_vec()).collect()
}
