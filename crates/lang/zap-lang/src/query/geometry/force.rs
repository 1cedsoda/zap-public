//! What a later phase knows, put into the calls that waited for it.

use std::collections::HashMap;
use std::sync::Arc;

use super::super::super::program::DefId;
use super::super::external;
use super::super::quantity::Quantity;
use super::super::sym::Known;
use super::super::value::{Cond, KernelCall, Phase, Sym, Value};
use super::super::world::World;
use super::{Fault, SOLVED, Stop, compute, files, is_geometry, sketch};

/// The answers of the phase that asks.
pub trait Leaves {
    /// The value of a call that the kernel cannot compute from its arguments: the place of a part (`center`, `origin`,
    /// `courtyard` of an instance), `rel`, an imported file. `None` leaves it to the kernel.
    fn call(&mut self, _call: &KernelCall) -> Option<Value> {
        None
    }

    /// The shape an object of the design stands for where a shape is asked for: an instance or a pin in `distance`.
    fn object(&mut self, _object: &Value) -> Option<Value> {
        None
    }

    /// The value of a quantity that reads fields.
    fn quantity(&mut self, sym: &Sym) -> Option<Quantity> {
        sym.known()
    }
}

/// The value with every call in it computed; [`Value::Later`] where something is still not known.
pub fn force(w: &World<'_>, value: &Value, leaves: &mut dyn Leaves) -> Result<Value, Fault> {
    let mut run = Run::new(w, leaves);
    match run.value(value) {
        Ok(value) => Ok(value),
        Err(Stop::Later) => Ok(Value::Later(Phase::Geometry)),
        Err(Stop::Broken) => Ok(Value::Error),
        Err(Stop::Fault(fault)) => Err(fault),
    }
}

/// A condition with every call in it computed; it still has a later phase where something is not known.
pub fn force_condition(w: &World<'_>, condition: &Cond, leaves: &mut dyn Leaves) -> Result<Cond, Fault> {
    match Run::new(w, leaves).cond(condition) {
        Ok(condition) => Ok(condition),
        Err(Stop::Later | Stop::Broken) => Ok(Cond::Later(Phase::Geometry)),
        Err(Stop::Fault(fault)) => Err(fault),
    }
}

pub(super) fn sketch_faults(w: &World<'_>, call: &KernelCall, leaves: &mut dyn Leaves) -> Vec<sketch::Fault> {
    match Run::new(w, leaves).solve(call) {
        Ok(solved) => solved.faults,
        Err(Stop::Fault(fault)) => vec![sketch::Fault {
            code: fault.code,
            message: fault.message,
            hint: None,
            relation: None,
            others: Vec::new(),
        }],
        Err(Stop::Later | Stop::Broken) => Vec::new(),
    }
}

/// What is wrong with a relation between shapes that do not move, such as two stated curves.
pub(super) fn relation_faults(
    w: &World<'_>,
    relation: &Value,
    leaves: &mut dyn Leaves,
) -> Vec<sketch::Fault> {
    let mut run = Run::new(w, leaves);
    let ready = sketch::map_values(relation, &mut |v| run.value(v));
    let solved = ready.and_then(|relation| {
        let none = Value::List(Arc::new([]));
        let args = [
            ("entities".into(), none),
            ("relations".into(), Value::List([relation].into())),
        ];
        sketch::solve(w, &args)
    });
    match solved {
        Ok(solved) => solved.faults,
        Err(Stop::Fault(fault)) => vec![sketch::Fault {
            code: fault.code,
            message: fault.message,
            hint: None,
            relation: None,
            others: Vec::new(),
        }],
        Err(Stop::Later | Stop::Broken) => Vec::new(),
    }
}
struct Run<'r, 'w> {
    w: &'r World<'w>,
    leaves: &'r mut dyn Leaves,
    /// By address, with the call, so that no address is used twice: values share their parts, and a shared part is
    /// computed once.
    done: HashMap<usize, (Arc<KernelCall>, Result<Value, Stop>)>,
}

impl<'r, 'w> Run<'r, 'w> {
    fn new(w: &'r World<'w>, leaves: &'r mut dyn Leaves) -> Run<'r, 'w> {
        Run {
            w,
            leaves,
            done: HashMap::new(),
        }
    }

    fn value(&mut self, value: &Value) -> Result<Value, Stop> {
        Ok(match value {
            Value::Noted(noted) => self.value(&noted.value)?,
            Value::Kernel(call) => self.call(call)?,
            Value::Sym(s) => self.sym(s)?.into(),
            Value::Cond(c) => self.cond(c)?.into(),
            Value::Some(v) => Value::Some(Arc::new(self.value(v)?)),
            Value::Tuple(items) => Value::Tuple(self.all(items)?),
            Value::List(items) => Value::List(self.all(items)?),
            Value::Map(entries) => {
                let entries = entries.iter().map(|(k, v)| Ok((k.clone(), self.value(v)?)));
                Value::Map(entries.collect::<Result<_, Stop>>()?)
            }
            Value::Later(_) => return Err(Stop::Later),
            Value::Error => return Err(Stop::Broken),
            Value::Instance(_) | Value::Point(_) | Value::Object(_) => {
                self.leaves.object(value).unwrap_or_else(|| value.clone())
            }
            value => value.clone(),
        })
    }

    fn all(&mut self, items: &[Value]) -> Result<Arc<[Value]>, Stop> {
        items.iter().map(|v| self.value(v)).collect()
    }

    fn call(&mut self, call: &Arc<KernelCall>) -> Result<Value, Stop> {
        let address = Arc::as_ptr(call) as usize;
        if let Some((_, found)) = self.done.get(&address) {
            return found.clone();
        }
        let found = self.fresh(call);
        self.done.insert(address, (Arc::clone(call), found.clone()));
        found
    }

    fn fresh(&mut self, call: &KernelCall) -> Result<Value, Stop> {
        if call.def.is_some_and(|def| files::is_file_call(self.w, def)) {
            return files::waited(self.w, &call.name, &self.arguments(call)?);
        }
        let arg = |i: usize| call.args.get(i).map(|(_, v)| v).ok_or(Stop::Later);
        match (call.def, &*call.name) {
            (None, SOLVED) => return self.value(arg(0)?),
            (None, sketch::NODE) => {
                let (Value::Kernel(of), Value::Str(name)) = (arg(0)?, arg(1)?) else {
                    return Err(Stop::Later);
                };
                let solved = self.solve(of)?;
                if !solved.faults.is_empty() {
                    return Err(Stop::Broken);
                }
                let found = solved.entities.into_iter().find(|(n, _)| n == name);
                return found.map(|(_, v)| v).ok_or(Stop::Later);
            }
            (None, sketch::SKETCH) => return Err(Stop::Later),
            _ => {}
        }
        if let Some(value) = self.leaves.call(call) {
            return self.value(&value);
        }
        if let Some(def) = call.def.filter(|def| self.w.is_external(*def)) {
            let mut args = Vec::with_capacity(call.args.len());
            for (name, value) in &call.args {
                args.push((Arc::clone(name), self.value(value)?));
            }
            return external_call(self.w, def, &args);
        }
        if call.def.is_some_and(|def| !is_geometry(self.w, def)) {
            return Err(Stop::Later);
        }
        compute(&call.name, &self.arguments(call)?, self.w.outside.steps)
    }

    fn arguments(&mut self, call: &KernelCall) -> Result<Vec<(Arc<str>, Value)>, Stop> {
        let args = call
            .args
            .iter()
            .map(|(name, value)| Ok((Arc::clone(name), self.value(value)?)));
        args.collect()
    }

    fn solve(&mut self, of: &KernelCall) -> Result<sketch::Solved, Stop> {
        let mut args = Vec::with_capacity(of.args.len());
        for (name, value) in &of.args {
            args.push((
                Arc::clone(name),
                sketch::map_values(value, &mut |v| self.value(v))?,
            ));
        }
        sketch::solve(self.w, &args)
    }

    fn sym(&mut self, sym: &Sym) -> Result<Sym, Stop> {
        let known = self.computed(sym)?;
        if known.later().is_some() {
            return Err(Stop::Later);
        }
        Ok(self.leaves.quantity(&known).map_or(known, Sym::Const))
    }

    /// With the calls in it computed; the fields stay.
    fn computed(&mut self, sym: &Sym) -> Result<Sym, Stop> {
        if sym.later().is_none() {
            return Ok(sym.clone());
        }
        let mut one = |s: &Arc<Sym>| Ok::<_, Stop>(Arc::new(self.computed(s)?));
        Ok(match sym {
            Sym::Kernel(call) => match self.call(call)? {
                Value::Quantity(q) => Sym::Const((*q).clone()),
                Value::Int(i) => Sym::Const(Quantity::point(i)),
                Value::Sym(s) => (*s).clone(),
                _ => return Err(Stop::Later),
            },
            Sym::Op(op, a, b) => Sym::Op(*op, one(a)?, one(b)?),
            Sym::Neg(a) => Sym::Neg(one(a)?),
            Sym::Pow(a, n) => Sym::Pow(one(a)?, *n),
            Sym::Function(f, a) => Sym::Function(*f, one(a)?),
            Sym::AtLeast(a) => Sym::AtLeast(one(a)?),
            Sym::AtMost(a) => Sym::AtMost(one(a)?),
            Sym::Extreme(which, a) => Sym::Extreme(*which, one(a)?),
            Sym::Tolerance { nominal, plus, minus } => Sym::Tolerance {
                nominal: one(nominal)?,
                plus: (one(&plus.0)?, plus.1),
                minus: (one(&minus.0)?, minus.1),
            },
            Sym::If(c, a, b) => {
                let (a, b) = (one(a)?, one(b)?);
                Sym::If(Arc::new(self.cond(c)?), a, b)
            }
            Sym::Const(_) | Sym::Cell(..) | Sym::Len(_) => sym.clone(),
            Sym::Later(_) => return Err(Stop::Later),
        })
    }

    /// A part that is not known leaves the others: `false and x` is false.
    fn part(&mut self, condition: &Cond) -> Result<Cond, Stop> {
        match self.cond(condition) {
            Err(Stop::Later) => Ok(Cond::Later(Phase::Geometry)),
            found => found,
        }
    }

    fn cond(&mut self, condition: &Cond) -> Result<Cond, Stop> {
        Ok(match condition {
            Cond::Same(a, b) => {
                let (a, b) = (self.value(a)?, self.value(b)?);
                super::super::sym::equal(&a, &b).ok_or(Stop::Broken)?
            }
            Cond::Test(t, a, b) => Cond::test(*t, self.computed(a)?, self.computed(b)?),
            Cond::Not(c) => Cond::negate(self.part(c)?),
            Cond::And(a, b) => Cond::and(self.part(a)?, self.part(b)?),
            Cond::Or(a, b) => Cond::or(self.part(a)?, self.part(b)?),
            Cond::Const(_) | Cond::Is(..) | Cond::Later(_) => condition.clone(),
        })
    }
}

fn external_call(w: &World<'_>, def: DefId, args: &[(Arc<str>, Value)]) -> Result<Value, Stop> {
    let declared = w.external(def).ok_or(Stop::Broken)?;
    let read = w.read_file(w.program.def(def).file, &declared.path);
    external::call(w, def, args, read).map_err(|stop| match stop {
        external::Stop::Later => Stop::Later,
        external::Stop::Broken => Stop::Broken,
        external::Stop::Refused(refused) => Stop::fault(refused.code, refused.message),
    })
}
/// Only what elaboration knows: the parameters.
impl Leaves for Known {}
