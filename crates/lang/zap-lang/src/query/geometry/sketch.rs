//! Sketches (spec 13.2) between the language and [`zap_geom::value::solve_sketch`].
//!
//! While the relations of a sketch are evaluated, the names of its entities stand for references ([`entity`]); a member of
//! one is a call around it. The relations are values of `std::relations`, so a function that returns relations works
//! inside a sketch as it does elsewhere.

use std::sync::Arc;

use zap_base::diag::Code;
use zap_base::num::{Bound, Limits};
use zap_geom::solve::codes as solver;
use zap_geom::value::{Axis, Entity, Problem, Relation, SolvedSketch, Written, solve_sketch};

use super::super::value::{Geometry, KernelCall, Struct, Value};
use super::super::world::World;
use super::{Args, Stop, geometry, point, point_value};

/// A sketch that waits for a field or a place.
pub(super) const SKETCH: &str = "sketch";
/// An entity of one that waits.
pub(super) const NODE: &str = "node";
/// A solved entity. It is known in the phase of geometry, however early the solver ran, so structure cannot read it.
pub(in super::super) const SOLVED: &str = "solved";
const ENTITY: &str = "entity";

fn call(name: &str, args: Vec<(Arc<str>, Value)>) -> Value {
    Value::Kernel(Arc::new(KernelCall {
        def: None,
        name: name.into(),
        args,
    }))
}

/// The entity `index` where a relation speaks about it.
pub(in super::super) fn entity(index: usize) -> Value {
    let index = Value::Int(i64::try_from(index).unwrap_or(i64::MAX));
    call(ENTITY, vec![("index".into(), index)])
}

/// A sketch as a value: solved, with its entities, or as written.
pub(in super::super) fn value(entities: Vec<(Arc<str>, Value)>, relations: Option<Vec<Value>>) -> Value {
    let pairs = entities
        .into_iter()
        .map(|(n, v)| Value::Tuple([Value::Str(n), v].into()));
    let mut args = vec![("entities".into(), Value::List(pairs.collect()))];
    args.extend(relations.map(|r| ("relations".into(), Value::List(r.into()))));
    call(SKETCH, args)
}

/// Whether a sketch has relations that are still to be solved.
pub(in super::super) fn is_waiting(of: &KernelCall) -> bool {
    of.def.is_none() && &*of.name == SKETCH && of.args.len() > 1
}

/// A member of a sketch; `None` where `of` is none.
pub(in super::super) fn node(of: &Arc<KernelCall>, name: &str) -> Option<Value> {
    if of.def.is_some() || &*of.name != SKETCH {
        return None;
    }
    if is_waiting(of) {
        let args = vec![
            ("of".into(), Value::Kernel(Arc::clone(of))),
            ("name".into(), Value::text(name)),
        ];
        return Some(call(NODE, args));
    }
    let (_, entities) = of.args.first()?;
    let found = pairs(entities).find(|(n, _)| ***n == *name)?;
    Some(call(SOLVED, vec![("of".into(), found.1.clone())]))
}

/// The members of a sketch in the order they are written; `None` where `of` is none.
pub fn members(of: &Arc<KernelCall>) -> Option<Vec<Value>> {
    if of.def.is_some() || &*of.name != SKETCH {
        return None;
    }
    let (_, entities) = of.args.first()?;
    pairs(entities).map(|(name, _)| node(of, name)).collect()
}

fn pairs(value: &Value) -> impl Iterator<Item = (&Arc<str>, &Value)> {
    let items: &[Value] = match value {
        Value::List(items) => items,
        _ => &[],
    };
    items.iter().filter_map(|v| match v {
        Value::Tuple(pair) => match &**pair {
            [Value::Str(name), value] => Some((name, value)),
            _ => None,
        },
        _ => None,
    })
}

/// The parts of a sketch, relations included, each rewritten by `f`; what speaks about an entity stays.
pub(super) fn map_values(
    value: &Value,
    f: &mut dyn FnMut(&Value) -> Result<Value, Stop>,
) -> Result<Value, Stop> {
    Ok(match value {
        Value::List(items) => Value::List(items.iter().map(|v| map_values(v, f)).collect::<Result<_, _>>()?),
        Value::Map(entries) => {
            let entries = entries.iter().map(|(k, v)| Ok((k.clone(), map_values(v, f)?)));
            Value::Map(entries.collect::<Result<_, Stop>>()?)
        }
        Value::Struct(s) => {
            let fields = s
                .fields
                .iter()
                .map(|(n, v)| Ok((Arc::clone(n), map_values(v, f)?)));
            Value::Struct(Arc::new(Struct {
                def: s.def,
                fields: fields.collect::<Result<_, Stop>>()?,
                site: s.site.clone(),
                call: s.call.clone(),
            }))
        }
        v if is_moving(v) => v.clone(),
        v => f(v)?,
    })
}
/// What is wrong with a relation, by its number, or with the sketch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) struct Fault {
    pub code: Code,
    pub message: String,
    pub hint: Option<String>,
    pub relation: Option<usize>,
    pub others: Vec<usize>,
}

pub(in super::super) struct Solved {
    pub entities: Vec<(Arc<str>, Value)>,
    pub faults: Vec<Fault>,
}

#[cfg_attr(feature = "comemo", comemo::memoize)]
fn solved(problem: &Problem) -> Arc<SolvedSketch> {
    // From where the entities are written, never from an earlier result: the same text gives the same sketch.
    Arc::new(solve_sketch(problem, None))
}

/// Solves a sketch that waits, with the quantities in `args` filled in.
pub(in super::super) fn solve(w: &World<'_>, args: &Args) -> Result<Solved, Stop> {
    let part = |name: &str| args.iter().find(|(n, _)| &**n == name).map(|(_, v)| v);
    let written = part("entities").ok_or(Stop::Later)?;
    let mut problem = Problem::default();
    for (name, value) in pairs(written) {
        problem.entities.push((name.to_string(), constant(value)?));
    }
    let relations: &[Value] = match part("relations") {
        Some(Value::List(items)) => items,
        _ => &[],
    };
    let mut faults = Vec::new();
    // The number of each relation the solver gets.
    let mut numbers = Vec::new();
    for (i, relation) in relations.iter().enumerate() {
        match read(w, relation) {
            Ok(relation) => {
                problem.relations.push(relation);
                numbers.push(i);
            }
            Err(Stop::Fault(fault)) => faults.push(Fault {
                code: fault.code,
                message: fault.message,
                hint: None,
                relation: Some(i),
                others: Vec::new(),
            }),
            Err(stop) => return Err(stop),
        }
    }
    let found = solved(&problem);
    for trouble in &found.troubles {
        faults.push(Fault {
            code: trouble.code,
            message: trouble.message.clone(),
            hint: trouble.hint.clone(),
            relation: trouble.relation.and_then(|r| numbers.get(r).copied()),
            others: trouble
                .others
                .iter()
                .filter_map(|r| numbers.get(*r).copied())
                .collect(),
        });
    }
    let entities = found.entities.iter().map(|(name, entity)| {
        let value = match entity {
            Entity::Point(p) => point_value(*p),
            Entity::Curve(c) => geometry(Geometry::Curve(c.clone())),
            Entity::Region(r) => geometry(Geometry::Region(r.clone())),
        };
        (name.as_str().into(), value)
    });
    Ok(Solved {
        entities: entities.collect(),
        faults,
    })
}

fn unsupported(message: impl Into<String>) -> Stop {
    Stop::fault(solver::UNSUPPORTED, message)
}

fn constant(value: &Value) -> Result<Entity, Stop> {
    match value.plain() {
        Value::Geometry(g) => match &**g {
            Geometry::Curve(c) => Ok(Entity::Curve(c.clone())),
            Geometry::Region(r) => Ok(Entity::Region(r.clone())),
            Geometry::Drawing(d) => Ok(Entity::Curve(d.single()?.clone())),
            Geometry::Solid(_) => Err(unsupported("a sketch holds points, curves and areas, no solids")),
        },
        Value::Instance(_) | Value::Point(_) | Value::Object(_) => Err(unsupported(
            "a relation of a sketch is about its shapes, not about parts of the design",
        )),
        v => Ok(Entity::Point(point(v)?)),
    }
}

/// Whether a value depends on an entity of the sketch.
fn is_moving(value: &Value) -> bool {
    match value.plain() {
        Value::Kernel(k) => {
            (k.def.is_none() && &*k.name == ENTITY) || k.args.iter().any(|(_, v)| is_moving(v))
        }
        Value::Tuple(items) | Value::List(items) => items.iter().any(is_moving),
        _ => false,
    }
}

fn written(value: &Value) -> Result<Written, Stop> {
    if !is_moving(value) {
        return Ok(Written::Constant(constant(value)?));
    }
    let mut members = Vec::new();
    let mut at = value.plain();
    while let Value::Kernel(k) = at {
        let Some((_, of)) = k.args.first() else { break };
        match (k.def, &*k.name, of.plain()) {
            (None, ENTITY, Value::Int(index)) => {
                members.reverse();
                let index = usize::try_from(*index).map_err(|_| Stop::Later)?;
                return Ok(Written::Entity(index, members));
            }
            (None, name, _) if k.args.len() == 1 => members.push(name.to_owned()),
            (Some(_), "construction", _) => {}
            _ => break,
        }
        at = of.plain();
    }
    Err(unsupported(
        "the sketch solver cannot follow this subject; a relation is about an entity or a member of one",
    ))
}

fn is_none(value: Option<&Value>) -> bool {
    value.is_none_or(|v| matches!(v.plain(), Value::None))
}

/// The set a bound gives.
fn limits(value: Option<&Value>) -> Result<Option<Limits>, Stop> {
    match value.map(Value::plain) {
        None | Some(Value::None) => Ok(None),
        Some(Value::Some(v)) => limits(Some(v)),
        Some(Value::Int(i)) => Ok(Some(Limits::point(Bound::from(*i)))),
        Some(Value::Quantity(q)) => Ok(Some(q.hull())),
        Some(v) if is_moving(v) => Err(unsupported(
            "a dimension cannot depend on an entity of the sketch",
        )),
        Some(v) => Err(super::unexpected(v)),
    }
}

/// A value of `std::relations::Relation`.
fn read(w: &World<'_>, relation: &Value) -> Result<Relation, Stop> {
    let Value::Struct(s) = relation.plain() else {
        return Err(super::unexpected(relation));
    };
    let variant = |v: &Value| match v.plain() {
        Value::Variant { def, index, .. } => w.variant(*def, *index).map(str::to_owned),
        _ => None,
    };
    let kind = s.field("kind").and_then(variant).ok_or(Stop::Later)?;
    let subjects: Result<Vec<Written>, Stop> = match s.field("subjects").map(Value::plain) {
        Some(Value::List(items)) => items.iter().map(written).collect(),
        Some(v) => Err(super::unexpected(v)),
        None => Ok(Vec::new()),
    };
    let mut bounds = None;
    if let Some(Value::Struct(hard)) = s.field("hard").map(Value::plain) {
        let mut set = Limits::ENTIRE;
        let mut any = false;
        for (name, open) in [("eq", 0), ("min", 1), ("max", -1)] {
            let Some(found) = limits(hard.field(name))? else {
                continue;
            };
            any = true;
            set = set.intersect(&match open {
                1 => found.lower().map_or(Limits::ENTIRE, Limits::at_least),
                -1 => found.upper().map_or(Limits::ENTIRE, Limits::at_most),
                _ => found,
            });
        }
        if set.is_empty() {
            return Err(Stop::fault(
                solver::CONFLICT,
                "no value lies within the bounds of this relation",
            ));
        }
        bounds = any.then_some(set);
    }
    let about_area = matches!(kind.as_str(), "inside" | "outside");
    let area = match s.field("within").filter(|v| !is_none(Some(v))) {
        Some(area) if about_area => Some(written(area)?),
        _ => None,
    };
    let mut foreign = None;
    for option in ["between", "within"] {
        if !is_none(s.field(option)) && !(about_area && option == "within") {
            foreign = Some(option.to_owned());
        }
    }
    let mut out = Relation {
        kind,
        subjects: subjects?,
        bounds,
        area,
        axis: None,
        arrangement: None,
        pitch: None,
        foreign,
    };
    let options = s.field("options").and_then(Value::elements).unwrap_or_default();
    for (key, value) in options.iter().filter(|(_, v)| !is_none(Some(v))) {
        let super::Key::Name(name) = key else { continue };
        let value = super::optional(value).unwrap_or(value);
        match &**name {
            // `enum Axis { x, y }`.
            "axis" => {
                out.axis = variant(value).map(|name| if name == "x" { Axis::X } else { Axis::Y });
            }
            "shape" => out.arrangement = variant(value),
            "pitch" => out.pitch = Some(super::single(value)?),
            other => out.foreign = Some(other.to_owned()),
        }
    }
    Ok(out)
}
