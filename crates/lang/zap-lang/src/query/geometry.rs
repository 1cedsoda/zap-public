//! Geometry as values (spec section 13): what the functions of `std::geometry` and the members and operators of shapes
//! compute. The kernel is [`zap_geom::value`]; this module turns values into its arguments and its results into values.
//!
//! A call runs as soon as its arguments are known. What needs more (a pose, a settled field, a solved sketch) stays a
//! [`KernelCall`]; whoever knows the rest computes it with [`force`].

mod files;
mod force;
mod sketch;

use std::sync::Arc;

use zap_base::diag::{Code, Severity, Span};
use zap_base::num::{Bound, Nm, Point2, Rational, Vec2};
use zap_geom::poly::BoolOp;
use zap_geom::value::{Axis, Curve, Drawn, GeomError, Motion, Pattern, Region, Shape, Solid, Turn, distance};

use super::super::program::DefId;
use super::codes;
use super::eval::{Eval, Steps};
use super::fragment::Finding;
use super::path::Key;
use super::quantity::Quantity;
use super::value::{Geometry, KernelCall, Sym, Value};
use super::world::World;

pub use force::{Leaves, force, force_condition};
use sketch::SOLVED;
pub use sketch::members;
pub(super) use sketch::{Fault as SketchFault, entity, is_waiting, node, value as sketch_value};

type Args = [(Arc<str>, Value)];

/// Why a call has no value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Stop {
    /// Something it reads is not known yet.
    Later,
    /// Something it reads has an error that is already reported.
    Broken,
    Fault(Fault),
}

/// What is wrong with a call.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Fault {
    pub code: Code,
    pub message: String,
    /// The parameter whose argument is at fault; else the whole call is.
    pub argument: Option<Arc<str>>,
}

impl Stop {
    fn fault(code: Code, message: impl Into<String>) -> Stop {
        Stop::Fault(Fault {
            code,
            message: message.into(),
            argument: None,
        })
    }

    fn invalid(message: impl Into<String>) -> Stop {
        Stop::fault(codes::GEOM_INVALID, message)
    }

    fn at(self, argument: &str) -> Stop {
        match self {
            Stop::Fault(f) if f.argument.is_none() => Stop::Fault(Fault {
                argument: Some(argument.into()),
                ..f
            }),
            stop => stop,
        }
    }
}

impl From<GeomError> for Stop {
    fn from(error: GeomError) -> Stop {
        Stop::invalid(error.description())
    }
}

/// Where a call and its arguments stand, in the order of the parameters.
#[derive(Clone, Debug)]
pub(super) struct Places {
    pub call: Span,
    /// `None` for a default.
    pub arguments: Vec<Option<Span>>,
}

pub(in super::super) fn degrees(v: zap_base::num::Angle) -> Value {
    Quantity::point(scaled(&Bound::from(v.0), 1_000_000)).into()
}

/// Functions of `std::geometry` that another package computes: a point on a part, and files of the project.
const ELSEWHERE: [&str; 5] = ["rel", "pad_of", "import_shape", "import_raster", "step"];

/// A call of the kernel function `def` with a value per parameter.
pub(super) fn call(eval: &mut Eval<'_, '_>, def: DefId, args: Vec<(Arc<str>, Value)>, at: &Places) -> Value {
    if eval.w.is_kernel(def, "has_port")
        && let [(_, instance), (_, of), ..] = args.as_slice()
        && let Some(has) = eval.has_port(instance, of)
    {
        return Value::Bool(has);
    }
    let name = eval.w.name(def);
    if files::is_file_call(eval.w, def) {
        return files::call(eval, def, args, at);
    }
    if is_geometry(eval.w, def) {
        let ready = known(&args);
        match compute(name, &ready, eval.w.outside.steps) {
            Ok(value) => {
                rounded(eval, name, &ready, at);
                return if eval.charge(&value, at.call) {
                    value
                } else {
                    Value::Error
                };
            }
            Err(Stop::Later) => {}
            Err(Stop::Broken) => return Value::Error,
            Err(Stop::Fault(fault)) => return report(eval, fault, &args, at),
        }
    }
    Value::Kernel(Arc::new(KernelCall {
        def: Some(def),
        name: name.into(),
        args,
    }))
}

/// Says what is wrong at the argument that is at fault, else at the call.
fn report(eval: &mut Eval<'_, '_>, fault: Fault, args: &Args, at: &Places) -> Value {
    let named = |a: &Arc<str>| args.iter().position(|(n, _)| n == a);
    let argument = fault.argument.as_ref().and_then(named);
    let span = argument.and_then(|i| at.arguments.get(i).copied().flatten());
    eval.report(fault.code, span.unwrap_or(at.call), fault.message);
    Value::Error
}
/// A sketch as it is written: its entities and what the relations say about them. The value, and what is wrong with it.
/// Where something is not known yet the sketch waits, and [`solve_waiting`] says the rest.
pub(super) fn solve_sketch(
    w: &World<'_>,
    entities: Vec<(Arc<str>, Value)>,
    relations: Vec<Value>,
) -> (Value, Vec<SketchFault>) {
    let written = sketch_value(entities, Some(relations));
    let Value::Kernel(call) = &written else {
        return (Value::Error, Vec::new());
    };
    let known = &mut |v: &Value| Ok(filled(v, &mut |s| s.known()));
    let args = call
        .args
        .iter()
        .map(|(n, v)| Ok((Arc::clone(n), sketch::map_values(v, known)?)));
    let solved = args
        .collect::<Result<Vec<_>, Stop>>()
        .and_then(|args| sketch::solve(w, &args));
    match solved {
        Ok(solved) if solved.faults.is_empty() => (sketch_value(solved.entities, None), Vec::new()),
        Ok(solved) => (Value::Error, solved.faults),
        Err(Stop::Broken) => (Value::Error, Vec::new()),
        Err(_) => (written, Vec::new()),
    }
}

/// What is wrong with a sketch that waited, now that `leaves` knows more.
pub(super) fn solve_waiting(w: &World<'_>, call: &KernelCall, leaves: &mut dyn Leaves) -> Vec<SketchFault> {
    force::sketch_faults(w, call, leaves)
}

/// Why a relation between shapes that do not move cannot hold: the code and the message of each reason.
pub(in super::super) fn relation_faults(
    w: &World<'_>,
    relation: &Value,
    leaves: &mut dyn Leaves,
) -> Vec<(Code, String)> {
    let faults = force::relation_faults(w, relation, leaves);
    faults.into_iter().map(|f| (f.code, f.message)).collect()
}

fn is_geometry(w: &World<'_>, def: DefId) -> bool {
    let name = w.name(def);
    w.is_std(def, "geometry", name) && !ELSEWHERE.contains(&name)
}

/// An operator on shapes (`union`, `minus`, `intersect`) or a member of one.
pub(super) fn operate(eval: &mut Eval<'_, '_>, name: &str, args: Vec<(Arc<str>, Value)>, at: Span) -> Value {
    match compute(name, &known(&args), eval.w.outside.steps) {
        Ok(value) => value,
        Err(Stop::Later) => Value::Kernel(Arc::new(KernelCall {
            def: None,
            name: name.into(),
            args,
        })),
        Err(Stop::Broken) => Value::Error,
        Err(Stop::Fault(fault)) => {
            eval.report(fault.code, at, fault.message);
            Value::Error
        }
    }
}

/// The arguments with the phase-1 values of parameters in place.
fn known(args: &Args) -> Vec<(Arc<str>, Value)> {
    args.iter()
        .map(|(n, v)| (Arc::clone(n), filled(v, &mut |s| s.known())))
        .collect()
}

/// A value with its quantities replaced by what `of` says about them.
fn filled(value: &Value, of: &mut dyn FnMut(&Sym) -> Option<Quantity>) -> Value {
    match value {
        Value::Noted(noted) => filled(&noted.value, of),
        Value::Sym(s) => of(s).map_or_else(|| value.clone(), Value::from),
        Value::Tuple(items) => Value::Tuple(items.iter().map(|v| filled(v, of)).collect()),
        Value::List(items) => Value::List(items.iter().map(|v| filled(v, of)).collect()),
        Value::Some(v) => Value::Some(Arc::new(filled(v, of))),
        value => value.clone(),
    }
}

/// Says where a written length does not lie on the grid of nanometres (spec 5.4). A number that is approximate anyway
/// never does, so nothing is said about it.
fn rounded(eval: &mut Eval<'_, '_>, name: &str, args: &Args, at: &Places) {
    fn off(value: &Value, halved: bool) -> bool {
        match value.plain() {
            Value::Quantity(q) => q.single().is_some_and(|b| {
                let b = if halved { half(&b) } else { b };
                b.is_exact() && Nm::round_metres(&b).is_some_and(|(_, exact)| !exact)
            }),
            Value::Tuple(items) | Value::List(items) => items.iter().any(|v| off(v, halved)),
            _ => false,
        }
    }
    // Nobody can change a length that the standard library writes.
    if eval.w.program.is_std(eval.file()) {
        return;
    }
    for ((parameter, value), span) in args.iter().zip(&at.arguments) {
        let length = !matches!(
            (name, &**parameter),
            ("at", "t") | ("rotate", "by") | ("axis", "dir") | ("polar", "start") | ("alternate", _)
        );
        // These shapes stand around their centre: the grid holds half of the size.
        let halved = matches!(
            (name, &**parameter),
            ("rect", "w" | "h") | ("circle" | "cylinder" | "polar", "d") | ("slot", "width")
        );
        if let (true, Some(span)) = (length && off(value, halved), span) {
            let message = if halved {
                "half of this is no whole number of nanometres; the shape is rounded to the nearest"
            } else {
                "this is no whole number of nanometres; the geometry is rounded to the nearest"
            };
            let loc = eval.w.loc(eval.file(), *span);
            let finding = Finding::error(codes::GEOM_ROUNDED, loc, message);
            eval.out.findings.push(finding.with_severity(Severity::Hint));
        }
    }
}

// ---- values as arguments --------------------------------------------------------------------------------------------------

fn half(b: &Bound) -> Bound {
    b.mul(&Bound::Exact(Rational::new(1, 2).unwrap_or(Rational::ZERO)))
}

/// What a value that is none of the expected ones means.
fn unexpected(value: &Value) -> Stop {
    match value.plain() {
        Value::Error => Stop::Broken,
        Value::Later(_)
        | Value::Kernel(_)
        | Value::Sym(_)
        | Value::Cond(_)
        | Value::Choice(_)
        | Value::Instance(_)
        | Value::Point(_)
        | Value::Object(_)
        | Value::Fact(..)
        | Value::Query(_) => Stop::Later,
        _ => Stop::invalid("this is no geometry the function can work with"),
    }
}

/// The one number of a quantity.
fn single(value: &Value) -> Result<Bound, Stop> {
    match value.plain() {
        Value::Int(i) => Ok(Bound::from(*i)),
        Value::Quantity(q) => q.single().ok_or_else(|| {
            let message = format!(
                "geometry needs one value, this is {q}: write `.nominal`, `.min` or `.max` of the range"
            );
            Stop::fault(codes::NOT_EXACT, message)
        }),
        v => Err(unexpected(v)),
    }
}

fn coordinate(b: &Bound) -> Result<Nm, Stop> {
    let nm = Nm::round_metres(b).map(|(nm, _)| nm);
    nm.ok_or_else(|| GeomError::out_of_range().into())
}

fn point(value: &Value) -> Result<Point2, Stop> {
    match value.plain() {
        Value::Tuple(items) if items.len() == 2 => Ok(Point2::new(
            coordinate(&single(&items[0])?)?,
            coordinate(&single(&items[1])?)?,
        )),
        v => Err(unexpected(v)),
    }
}

/// The point a value is; `None` for any other value and for one that is not known yet.
pub fn point_of(value: &Value) -> Option<Point2> {
    point(value).ok()
}

/// The point in space a value is; `None` for any other value and for one that is not known yet.
pub fn point3_of(value: &Value) -> Option<[Nm; 3]> {
    let Value::Tuple(items) = value.plain() else {
        return None;
    };
    let [x, y, z] = &**items else { return None };
    let at = |v: &Value| coordinate(&single(v).ok()?).ok();
    Some([at(x)?, at(y)?, at(z)?])
}

/// The solid a value is.
pub fn solid_of(value: &Value) -> Option<Solid> {
    match value.plain() {
        Value::Geometry(g) => match &**g {
            Geometry::Solid(solid) => Some(solid.clone()),
            _ => None,
        },
        _ => None,
    }
}
/// A point of the kernel as a value: two exact lengths.
pub fn point_value(p: Point2) -> Value {
    Value::Tuple(Arc::from([metres(p.x), metres(p.y)]))
}

/// A settled length.
pub(in super::super) fn nanometres(value: &Value) -> Option<Nm> {
    coordinate(&single(value).ok()?).ok()
}
pub(in super::super) fn metres(v: Nm) -> Value {
    Quantity::point(scaled(&Bound::from(v.0), 1_000_000_000)).into()
}

fn scaled(b: &Bound, per: i128) -> Bound {
    b.mul(&Bound::Exact(Rational::new(1, per).unwrap_or(Rational::ZERO)))
}

fn geometry(g: Geometry) -> Value {
    Value::Geometry(Arc::new(g))
}

fn region(value: &Value) -> Result<&Region, Stop> {
    match value.plain() {
        Value::Geometry(g) => match &**g {
            Geometry::Region(r) => Ok(r),
            _ => Err(Stop::invalid("this is no area")),
        },
        v => Err(unexpected(v)),
    }
}

fn curve(value: &Value) -> Result<&Curve, Stop> {
    match value.plain() {
        Value::Geometry(g) => match &**g {
            Geometry::Curve(c) => Ok(c),
            Geometry::Drawing(d) => Ok(d.single()?),
            _ => Err(Stop::invalid("this is no curve")),
        },
        v => Err(unexpected(v)),
    }
}

fn drawing(value: &Value) -> Option<&Drawn> {
    match value.plain() {
        Value::Geometry(g) => match &**g {
            Geometry::Drawing(d) => Some(d),
            _ => None,
        },
        _ => None,
    }
}

/// The curves a value draws: one, or those of an imported drawing.
pub fn curves_of(value: &Value) -> Option<&[Curve]> {
    let Value::Geometry(g) = value.plain() else {
        return None;
    };
    match &**g {
        Geometry::Curve(c) => Some(std::slice::from_ref(c)),
        Geometry::Drawing(d) => Some(d.curves()),
        Geometry::Region(_) | Geometry::Solid(_) => None,
    }
}

fn regions(of: &[(Key, Value)]) -> Result<Vec<&Region>, Stop> {
    of.iter().map(|(_, v)| region(v)).collect()
}

/// `enum Axis { x, y }`.
fn axis_of(value: &Value) -> Result<Axis, Stop> {
    match value {
        Value::Variant { index: 0, .. } => Ok(Axis::X),
        Value::Variant { .. } => Ok(Axis::Y),
        v => Err(unexpected(v)),
    }
}
fn shape<'v>(value: &'v Value) -> Result<Shape<'v>, Stop> {
    match value.plain() {
        Value::Geometry(g) => match &**g {
            Geometry::Curve(c) => Ok(Shape::Curve(c)),
            Geometry::Region(r) => Ok(Shape::Region(r)),
            Geometry::Drawing(d) => Ok(Shape::Curve(d.single()?)),
            Geometry::Solid(_) => Err(Stop::invalid("a distance is between points, curves and areas")),
        },
        v => Ok(Shape::Point(point(v)?)),
    }
}

fn elements(value: &Value) -> Result<Vec<(Key, Value)>, Stop> {
    value.elements().ok_or_else(|| unexpected(value))
}

/// An argument that may be left out.
fn optional(value: &Value) -> Option<&Value> {
    match value.plain() {
        Value::None => None,
        Value::Some(v) => Some(v.plain()),
        v => Some(v),
    }
}

fn counted(value: &Value, most: Steps) -> Result<usize, Stop> {
    match value.plain() {
        Value::Int(n) if *n < 0 => Err(Stop::invalid("a number of points is not negative")),
        Value::Int(n) => {
            affordable(i128::from(*n), most)?;
            usize::try_from(*n).map_err(|_| Stop::Later)
        }
        v => Err(unexpected(v)),
    }
}

/// A pattern of more points than a build may take steps is refused before it is made.
fn affordable(points: i128, most: Steps) -> Result<(), Stop> {
    if points <= i128::from(most.get()) {
        return Ok(());
    }
    let message = format!("this pattern has more than {} points", most.get());
    Err(Stop::fault(codes::EVAL_BUDGET, message))
}

struct Given<'v>(&'v Args);

impl<'v> Given<'v> {
    fn has(&self, name: &str) -> bool {
        self.0.iter().any(|(n, _)| &**n == name)
    }

    /// Reads an argument; what is wrong with it is said about it.
    fn read<T>(&self, name: &str, of: impl FnOnce(&'v Value) -> Result<T, Stop>) -> Result<T, Stop> {
        let found = self.0.iter().find(|(n, _)| &**n == name).map(|(_, v)| v.plain());
        let value = found.ok_or_else(|| Stop::invalid(format!("the argument `{name}` is missing")))?;
        of(value).map_err(|stop| stop.at(name))
    }

    fn value(&self, name: &str) -> Result<&'v Value, Stop> {
        self.read(name, Ok)
    }

    fn number(&self, name: &str) -> Result<Bound, Stop> {
        self.read(name, single)
    }

    fn length(&self, name: &str) -> Result<Nm, Stop> {
        self.read(name, |v| coordinate(&single(v)?))
    }

    fn half(&self, name: &str) -> Result<Nm, Stop> {
        self.read(name, |v| coordinate(&half(&single(v)?)))
    }

    fn point(&self, name: &str) -> Result<Point2, Stop> {
        self.read(name, point)
    }

    fn points(&self, name: &str) -> Result<Vec<Point2>, Stop> {
        self.read(name, |v| elements(v)?.iter().map(|(_, p)| point(p)).collect())
    }

    fn numbers(&self, name: &str) -> Result<(Bound, Bound), Stop> {
        self.read(name, |v| match v {
            Value::Tuple(items) if items.len() == 2 => Ok((single(&items[0])?, single(&items[1])?)),
            v => Err(unexpected(v)),
        })
    }

    fn region(&self, name: &str) -> Result<&'v Region, Stop> {
        self.read(name, region)
    }

    fn curve(&self, name: &str) -> Result<&'v Curve, Stop> {
        self.read(name, curve)
    }
}

// ---- the functions --------------------------------------------------------------------------------------------------------

/// The value of a function, an operator or a member of geometry; pure, so equal calls may share one result.
fn compute(name: &str, args: &Args, most: Steps) -> Result<Value, Stop> {
    match name {
        "union" | "minus" | "intersect" | "offset" | "outline" | "fillet" | "polygon" | "closed" | "clip"
        | "spline" | "painted" | "along" | "grid" | "distance" | "area" | "centroid" | "bounds" | "cut" => {
            heavy(name, args, most)
        }
        _ => light(name, args, most),
    }
}

/// What is worth keeping from one build to the next.
#[cfg_attr(feature = "comemo", comemo::memoize)]
fn heavy(name: &str, args: &Args, most: Steps) -> Result<Value, Stop> {
    let given = Given(args);
    let area = |r: Region| Ok(geometry(Geometry::Region(r)));
    match name {
        "union" if given.has("areas") => {
            let all = given.read("areas", elements)?;
            area(Region::union(&regions(&all).map_err(|stop| stop.at("areas"))?)?)
        }
        "bounds" => {
            let all = given.read("areas", elements)?;
            let all = regions(&all).map_err(|stop| stop.at("areas"))?;
            area(Region::bounds(&all, given.length("margin")?)?)
        }
        "cut" => {
            let away = given.read("away", elements)?;
            let away = regions(&away).map_err(|stop| stop.at("away"))?;
            let parts = given.curve("c")?.cut(&away, given.length("least")?.0 as f64)?;
            let parts = parts.into_iter().map(|c| geometry(Geometry::Curve(c)));
            Ok(Value::List(parts.collect()))
        }
        "union" | "minus" | "intersect" => combine(name, given.value("a")?, given.value("b")?),
        "offset" => area(given.region("a")?.offset(given.length("by")?)?),
        "outline" => area(given.region("a")?.outline(given.length("width")?)?),
        "fillet" => area(given.region("a")?.fillet(given.length("radius")?)?),
        "polygon" => area(Region::polygon(&given.points("points")?)?),
        "closed" => match drawing(given.value("c")?) {
            Some(drawn) => area(drawn.closed()?),
            None => area(Region::closed(given.curve("c")?)?),
        },
        "painted" => match drawing(given.value("c")?) {
            Some(drawn) => area(drawn.painted()?),
            None => {
                given.curve("c")?;
                Err(Stop::invalid(
                    "only an imported drawing is painted; `closed` gives the area inside a curve",
                )
                .at("c"))
            }
        },
        "spline" => Ok(geometry(Geometry::Curve(Curve::spline(
            &given.points("points")?,
        )?))),
        "distance" => {
            let (a, b) = (given.read("a", shape)?, given.read("b", shape)?);
            Ok(Quantity::point(scaled(&distance(a, b)?, 1_000_000_000)).into())
        }
        "area" => {
            let area = given.region("a")?.area()?;
            Ok(Quantity::point(scaled(&area, 1_000_000_000_000_000_000)).into())
        }
        "centroid" => {
            let of = if given.has("of") { "of" } else { "a" };
            Ok(point_value(given.region(of)?.centroid()?))
        }
        "clip" => {
            let inside = given.region("inside")?;
            let mut kept = Vec::new();
            for (key, at) in given.read("p", elements)? {
                if inside.contains(point(&at).map_err(|stop| stop.at("p"))?) {
                    kept.push((key, at));
                }
            }
            // A point that stays keeps its key, so a list becomes a map.
            Ok(Value::Map(kept.into()))
        }
        "along" => along(&given, most),
        "grid" => grid(&given, most),
        _ => Err(Stop::Later),
    }
}

fn light(name: &str, args: &Args, most: Steps) -> Result<Value, Stop> {
    let given = Given(args);
    let line = |c: Curve| Ok(geometry(Geometry::Curve(c)));
    let area = |r: Region| Ok(geometry(Geometry::Region(r)));
    let solid = |s: Solid| Ok(geometry(Geometry::Solid(s)));
    match name {
        "segment" => line(Curve::segment(given.point("a")?, given.point("b")?)?),
        "arc" => {
            let (from, to) = (given.point("from")?, given.point("to")?);
            line(Curve::arc(from, to, given.point("center")?)?)
        }
        "polyline" => line(Curve::polyline(&given.points("points")?)?),
        "at" => Ok(point_value(
            given
                .curve("c")?
                .at(&given.number("t")?)
                .map_err(|e| Stop::from(e).at("t"))?,
        )),
        "construction" => construction(given.value("x")?),
        "rect" => {
            let (w, h) = (given.half("w")?, given.half("h")?);
            area(Region::rect(given.point("at")?, w, h, given.length("radius")?)?)
        }
        "circle" => area(Region::circle(given.point("center")?, given.half("d")?)?),
        "slot" => {
            let (from, to) = (given.point("from")?, given.point("to")?);
            area(Region::slot(from, to, given.half("width")?)?)
        }
        "boundary" => line(given.region("a")?.boundary()?),
        "translate" => {
            let by = given.point("by")?;
            given.read("s", |s| moved(s, &Motion::Translate(Vec2::new(by.x, by.y))))
        }
        "rotate" => {
            let motion = Motion::Rotate {
                turn: Turn::degrees(&given.number("by")?),
                about: given.point("about")?,
            };
            given.read("s", |s| moved(s, &motion))
        }
        "mirror" => {
            let axis = given.read("axis", axis_of)?;
            given.read("s", |s| moved(s, &Motion::Mirror(axis)))
        }
        "length" => {
            let length = given.curve("c")?.length();
            Ok(Quantity::point(scaled(&length, 1_000_000_000)).into())
        }
        "cuboid" => {
            let corner = |v: &Value| match v {
                Value::Tuple(items) if items.len() == 3 => {
                    let at = |i: usize| coordinate(&single(&items[i])?);
                    Ok((at(0)?, at(1)?, at(2)?))
                }
                v => Err(unexpected(v)),
            };
            solid(Solid::cuboid(
                given.read("from", corner)?,
                given.read("to", corner)?,
            )?)
        }
        "extrude" => solid(Solid::extrude(
            given.region("a")?.clone(),
            given.length("height")?,
        )?),
        "cylinder" => {
            let base = Region::circle(Point2::new(Nm::ZERO, Nm::ZERO), given.half("d")?)?;
            solid(Solid::extrude(base, given.length("height")?)?)
        }
        "prism" => {
            let (from, to) = (given.length("from")?, given.length("to")?);
            let along = given.read("along", axis_of)?;
            solid(Solid::prism(along, given.region("a")?.clone(), from, to)?)
        }
        "axis" => {
            let n = given.read("n", |n| counted(n, most))?;
            let turn = Turn::degrees(&given.number("dir")?);
            row(&Pattern::axis(
                n,
                &given.number("pitch")?,
                &turn,
                given.point("origin")?,
            )?)
        }
        "polar" => {
            let n = given.read("n", |n| counted(n, most))?;
            let (d, start) = (given.number("d")?, given.number("start")?);
            row(&Pattern::polar(given.point("center")?, &d, n, &start)?)
        }
        "product" => product(&given.read("p", elements)?, &given.read("q", elements)?, most),
        "len" => given.read("of", |of| {
            let n = elements(of)?.len();
            Ok(Value::Int(i64::try_from(n).unwrap_or(i64::MAX)))
        }),
        "item" => item(given.value("of")?, given.value("key")?),
        "alternate" => alternate(given.value("p")?, &given.read("variants", elements)?),
        "start" | "end" | "center" | "normal" | "left" | "right" | "top" | "bottom" => {
            given.read("of", |of| member(of, name))
        }
        _ => Err(Stop::Later),
    }
}

/// `a + b`, `a - b`, `a & b`.
fn combine(name: &str, a: &Value, b: &Value) -> Result<Value, Stop> {
    if let (Value::Tuple(x), Value::Tuple(y)) = (a, b)
        && x.len() == y.len()
        && name != "intersect"
    {
        let sum = x.iter().zip(y.iter()).map(|(x, y)| {
            let (x, y) = (Quantity::point(single(x)?), Quantity::point(single(y)?));
            Ok(Value::from(if name == "union" { x.add(&y) } else { x.sub(&y) }))
        });
        return Ok(Value::Tuple(sum.collect::<Result<_, Stop>>()?));
    }
    if let (Value::Geometry(x), Value::Geometry(y)) = (a, b)
        && let (Geometry::Solid(x), Geometry::Solid(y)) = (&**x, &**y)
    {
        return match name {
            "union" => Ok(geometry(Geometry::Solid(x.clone().and(y.clone())))),
            _ => Err(Stop::invalid("solids are only joined, with `+`")),
        };
    }
    let op = match name {
        "union" => BoolOp::Union,
        "minus" => BoolOp::Difference,
        _ => BoolOp::Intersection,
    };
    Ok(geometry(Geometry::Region(region(a)?.boolean(region(b)?, op)?)))
}

/// `x[key]` of a pattern or a point that was not known before.
fn item(of: &Value, key: &Value) -> Result<Value, Stop> {
    let key = key.as_key().ok_or_else(|| unexpected(key))?;
    let found = match of {
        Value::Tuple(items) => match key {
            Key::Int(i) => usize::try_from(i).ok().and_then(|i| items.get(i)).cloned(),
            _ => None,
        },
        of => elements(of)?.into_iter().find(|(k, _)| *k == key).map(|(_, v)| v),
    };
    found.ok_or_else(|| {
        let code = match of {
            Value::Map(_) => codes::UNKNOWN_KEY,
            _ => codes::INDEX_OUT_OF_RANGE,
        };
        Stop::fault(code, format!("there is no element `{key}`"))
    })
}

fn member(of: &Value, name: &str) -> Result<Value, Stop> {
    let Value::Geometry(g) = of else {
        return Err(unexpected(of));
    };
    let edge = |a: Point2, b: Point2| Ok(geometry(Geometry::Curve(Curve::segment(a, b)?)));
    match (&**g, name) {
        (Geometry::Curve(c), "start") => Ok(point_value(c.start())),
        (Geometry::Curve(c), "end") => Ok(point_value(c.end())),
        (Geometry::Curve(c), "center") => match c.center() {
            Some(center) => Ok(point_value(center)),
            None => Err(Stop::invalid("only an arc or a circle has a center")),
        },
        (Geometry::Curve(c), "normal") => {
            let v = c.normal()?;
            Ok(point_value(Point2::new(v.x, v.y)))
        }
        // The edges run counter-clockwise, as the outline does.
        (Geometry::Region(r), side) => {
            let b = r.bbox()?;
            let corner = |x: Nm, y: Nm| Point2::new(x, y);
            match side {
                "left" => edge(corner(b.min.x, b.max.y), b.min),
                "right" => edge(corner(b.max.x, b.min.y), b.max),
                "top" => edge(b.max, corner(b.min.x, b.max.y)),
                "bottom" => edge(b.min, corner(b.max.x, b.min.y)),
                _ => Err(Stop::Later),
            }
        }
        _ => Err(Stop::Later),
    }
}

/// Every shape of a value.
fn each(value: &Value, of: &dyn Fn(&Value) -> Result<Value, Stop>) -> Result<Value, Stop> {
    match value.plain() {
        Value::List(items) => Ok(Value::List(items.iter().map(of).collect::<Result<_, _>>()?)),
        Value::Map(entries) => {
            let entries = entries.iter().map(|(k, v)| Ok((k.clone(), of(v)?)));
            Ok(Value::Map(entries.collect::<Result<_, Stop>>()?))
        }
        v => Err(unexpected(v)),
    }
}

fn construction(value: &Value) -> Result<Value, Stop> {
    match value.plain() {
        Value::Geometry(g) => Ok(match &**g {
            Geometry::Curve(c) => geometry(Geometry::Curve(c.clone().as_construction())),
            Geometry::Region(r) => geometry(Geometry::Region(r.clone().as_construction())),
            Geometry::Drawing(d) => geometry(Geometry::Drawing(d.clone().as_construction())),
            Geometry::Solid(_) => value.clone(),
        }),
        // A point is never manufactured.
        Value::Tuple(_) => Ok(value.clone()),
        v => each(v, &construction),
    }
}

fn moved(value: &Value, motion: &Motion) -> Result<Value, Stop> {
    match value.plain() {
        Value::Geometry(g) => Ok(geometry(match &**g {
            Geometry::Curve(c) => Geometry::Curve(c.map(motion)?),
            Geometry::Region(r) => Geometry::Region(r.map(motion)?),
            Geometry::Drawing(d) => Geometry::Drawing(d.map(motion)?),
            Geometry::Solid(s) => Geometry::Solid(s.map(motion)?),
        })),
        v @ Value::Tuple(_) => Ok(point_value(motion.point(point(v)?)?)),
        v => each(v, &|v| moved(v, motion)),
    }
}

// ---- patterns ---------------------------------------------------------------------------------------------------------------

/// Points with the keys `0..n`.
fn row(pattern: &Pattern) -> Result<Value, Stop> {
    let points = pattern.points().iter().map(|(_, p)| point_value(*p));
    Ok(Value::List(points.collect()))
}

fn along(given: &Given<'_>, most: Steps) -> Result<Value, Stop> {
    let c = given.curve("c")?;
    match (optional(given.value("pitch")?), optional(given.value("n")?)) {
        (Some(pitch), None) => {
            let pitch = single(pitch).map_err(|stop| stop.at("pitch"))?.to_f64() * 1e9;
            let n = c.count(pitch).map_err(|e| Stop::from(e).at("pitch"))?;
            affordable(n as i128, most)?;
            row(&Pattern::steps(c, pitch, n)?)
        }
        (None, Some(n)) => row(&Pattern::spread(
            c,
            counted(n, most).map_err(|stop| stop.at("n"))?,
        )?),
        _ => Err(Stop::invalid(
            "points along a curve have a pitch or a number, one of the two",
        )),
    }
}

fn grid(given: &Given<'_>, most: Steps) -> Result<Value, Stop> {
    let (dx, dy) = given.numbers("pitch")?;
    let pitch = (&dx, &dy);
    let origin = given.point("origin")?;
    let pattern = match (optional(given.value("n")?), optional(given.value("extent")?)) {
        (Some(Value::Tuple(n)), None) if n.len() == 2 => {
            let count = |v: &Value| counted(v, most).map_err(|stop| stop.at("n"));
            let (columns, rows) = (count(&n[0])?, count(&n[1])?);
            affordable(columns as i128 * rows as i128, most)?;
            Pattern::grid(pitch, (columns as i64, rows as i64), origin)?
        }
        (Some(n), None) => return Err(unexpected(n).at("n")),
        (None, Some(extent)) => {
            let extent = region(extent).map_err(|stop| stop.at("extent"))?;
            if !extent.is_empty() {
                let (columns, rows) =
                    Pattern::span(pitch, extent, origin).map_err(|e| Stop::from(e).at("pitch"))?;
                let across = |(a, b): (i64, i64)| i128::from(b) - i128::from(a) + 1;
                affordable(across(columns).saturating_mul(across(rows)), most)?;
            }
            Pattern::fill(pitch, extent, origin)?
        }
        _ => {
            return Err(Stop::invalid(
                "a grid has a number of points or an extent, one of the two",
            ));
        }
    };
    let points = pattern.points().iter().map(|(key, p)| {
        let key = key.iter().map(|i| Key::Int(*i)).collect();
        (Key::Tuple(key), point_value(*p))
    });
    Ok(Value::Map(points.collect()))
}

fn product(p: &[(Key, Value)], q: &[(Key, Value)], most: Steps) -> Result<Value, Stop> {
    let flat = |key: &Key| match key {
        Key::Tuple(keys) => keys.to_vec(),
        key => vec![key.clone()],
    };
    affordable(p.len() as i128 * q.len() as i128, most)?;
    let mut out = Vec::with_capacity(p.len() * q.len());
    for (a, at) in p {
        for (b, by) in q {
            let (at, by) = (
                point(at).map_err(|s| s.at("p"))?,
                point(by).map_err(|s| s.at("q"))?,
            );
            let sum = Motion::Translate(Vec2::new(by.x, by.y)).point(at)?;
            let key = flat(a).into_iter().chain(flat(b)).collect();
            out.push((Key::Tuple(key), point_value(sum)));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(Value::Map(out.into()))
}

/// A variant per point, by the sum of the coordinates of its key; a key that is no number counts by its place.
fn alternate(p: &Value, variants: &[(Key, Value)]) -> Result<Value, Stop> {
    fn sum(key: &Key, place: usize) -> i64 {
        match key {
            Key::Int(i) => *i,
            Key::Variant(i, _) => i64::from(*i),
            Key::Name(_) => i64::try_from(place).unwrap_or(0),
            Key::Tuple(keys) => keys.iter().fold(0i64, |s, k| s.wrapping_add(sum(k, place))),
        }
    }
    let n = i64::try_from(variants.len()).unwrap_or(i64::MAX);
    if n == 0 {
        return Err(Stop::invalid("there is no variant to choose from").at("variants"));
    }
    let keyed = matches!(p, Value::Map(_));
    let of = elements(p).map_err(|stop| stop.at("p"))?;
    let chosen = of.into_iter().enumerate().map(|(place, (key, _))| {
        let at = usize::try_from(sum(&key, place).rem_euclid(n)).unwrap_or(0);
        let value = variants.get(at).map_or(Value::Error, |(_, v)| v.clone());
        (key, value)
    });
    Ok(Value::collection(chosen.collect(), keyed))
}

#[cfg(test)]
mod tests;
