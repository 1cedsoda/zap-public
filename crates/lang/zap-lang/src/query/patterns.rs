//! The kernel functions whose results decide structure: collections of points by lattice keys (spec section 13.3).
//! Every other kernel function stays a call for the engine that computes it.

use std::sync::Arc;

use zap_base::num::Limits;

use super::super::program::DefId;
use super::eval::Eval;
use super::path::Key;
use super::quantity::Quantity;
use super::value::{KernelCall, Query, Value};

pub(super) fn call(eval: &mut Eval<'_, '_>, def: DefId, args: Vec<(Arc<str>, Value)>) -> Value {
    if eval.w.is_kernel(def, "has_port")
        && let [(_, instance), (_, of), ..] = args.as_slice()
        && let Some(has) = eval.has_port(instance, of)
    {
        return Value::Bool(has);
    }
    if let (true, [(_, of)]) = (eval.w.is_std(def, "conductor", "system_net"), args.as_slice()) {
        return if of.is_error() {
            Value::Error
        } else {
            Value::Query(Arc::new(Query::System(of.clone())))
        };
    }
    let geometry = ["axis", "grid", "product", "clip"]
        .into_iter()
        .find(|n| eval.w.is_std(def, "geometry", n));
    let arg = |name: &str| args.iter().find(|(n, _)| &**n == name).map(|(_, v)| v.plain());
    let found = match geometry {
        Some("axis") => axis(eval, arg("n"), arg("pitch"), arg("dir"), arg("origin")),
        Some("grid") => grid(eval, arg("pitch"), arg("n"), arg("origin")),
        Some("product") => product(eval, arg("p"), arg("q")),
        Some("clip") => clip(eval, arg("p"), arg("inside")),
        _ => None,
    };
    found.unwrap_or_else(|| {
        Value::Kernel(Arc::new(KernelCall {
            def: Some(def),
            name: eval.w.name(def).into(),
            args,
        }))
    })
}

fn known(eval: &Eval<'_, '_>, value: Option<&Value>) -> Option<Quantity> {
    eval.sym(value?)?.known()
}

fn pair(eval: &Eval<'_, '_>, value: Option<&Value>) -> Option<(Quantity, Quantity)> {
    match value? {
        Value::Tuple(items) => Some((known(eval, items.first())?, known(eval, items.get(1))?)),
        _ => None,
    }
}

fn point(x: Quantity, y: Quantity) -> Value {
    Value::Tuple(Arc::from([Value::from(x), Value::from(y)]))
}

fn axis(
    eval: &Eval<'_, '_>,
    n: Option<&Value>,
    pitch: Option<&Value>,
    dir: Option<&Value>,
    origin: Option<&Value>,
) -> Option<Value> {
    let Some(Value::Int(n)) = n else { return None };
    let (x, y) = pair(eval, origin)?;
    let (pitch, dir) = (known(eval, pitch)?, known(eval, dir)?);
    let of = |f| super::sym::apply(f, &dir);
    let (cos, sin) = (of(super::value::Function::Cos), of(super::value::Function::Sin));
    let at = |i: i64| {
        let along = pitch.mul(&Quantity::point(i));
        point(x.add(&along.mul(&cos)), y.add(&along.mul(&sin)))
    };
    Some(Value::List((0..*n).map(at).collect()))
}

fn grid(
    eval: &Eval<'_, '_>,
    pitch: Option<&Value>,
    n: Option<&Value>,
    origin: Option<&Value>,
) -> Option<Value> {
    let Some(Value::Tuple(n)) = n else { return None };
    let (Some(Value::Int(columns)), Some(Value::Int(rows))) = (n.first(), n.get(1)) else {
        return None;
    };
    let (dx, dy) = pair(eval, pitch)?;
    let (x, y) = pair(eval, origin)?;
    let mut out = Vec::new();
    for i in 0..*columns {
        for j in 0..*rows {
            let at = point(
                x.add(&dx.mul(&Quantity::point(i))),
                y.add(&dy.mul(&Quantity::point(j))),
            );
            out.push((Key::Tuple(Arc::from([Key::Int(i), Key::Int(j)])), at));
        }
    }
    Some(Value::Map(out.into()))
}

fn product(eval: &Eval<'_, '_>, p: Option<&Value>, q: Option<&Value>) -> Option<Value> {
    let flat = |key: Key| match key {
        Key::Tuple(keys) => keys.to_vec(),
        key => vec![key],
    };
    let mut out = Vec::new();
    for (a, at) in p?.elements()? {
        for (b, by) in q?.elements()? {
            let (x, y) = pair(eval, Some(&at))?;
            let (dx, dy) = pair(eval, Some(&by))?;
            let key = flat(a.clone()).into_iter().chain(flat(b)).collect();
            out.push((Key::Tuple(key), point(x.add(&dx), y.add(&dy))));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Some(Value::Map(out.into()))
}

/// Only for a rectangle with sharp corners, which stands around its centre; other areas wait for geometry.
fn clip(eval: &Eval<'_, '_>, p: Option<&Value>, inside: Option<&Value>) -> Option<Value> {
    let Some(Value::Kernel(area)) = inside else {
        return None;
    };
    if !eval.w.is_std(area.def?, "geometry", "rect") {
        return None;
    }
    let arg = |name: &str| {
        area.args
            .iter()
            .find(|(n, _)| &**n == name)
            .map(|(_, v)| v.plain())
    };
    if known(eval, arg("radius"))? != Quantity::point(0) {
        return None;
    }
    let (cx, cy) = pair(eval, arg("at"))?;
    let half = |name| Some(known(eval, arg(name))?.div(&Quantity::point(2)).hull());
    let (w, h) = (half("w")?, half("h")?);
    let within = |at: &Quantity, centre: &Quantity, half: &Limits| at.sub(centre).hull().abs().all_le(half);
    let mut out = Vec::new();
    for (key, at) in p?.elements()? {
        let (x, y) = pair(eval, Some(&at))?;
        if within(&x, &cx, &w) && within(&y, &cy, &h) {
            out.push((key, at));
        }
    }
    // A point that stays keeps its key, so a list becomes a map.
    Some(Value::Map(out.into()))
}
