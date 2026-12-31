//! Evaluation of expressions. One [`Eval`] builds one fragment; functions run inside the fragment that calls them.
//!
//! Names are found by the span of their declaration, which the front end recorded, so scopes need no bookkeeping here:
//! a name of a block that runs again is bound again.

mod bench;
pub mod board;
mod body;
mod call;
mod chain;
mod code;
pub(in super::super) mod current;
mod early;
mod external;
pub(in super::super) mod finished;
mod naming;
mod points;
pub(in super::super) mod signal;
mod sketch;
mod spacing;
mod title;

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::diag::Span;
use zap_syntax::ast::{
    self, BinaryOp, EntryKind, Expr, ExprKind, Pattern, PatternKind, Record, StringPart, UnaryOp,
};

use super::super::Ref;
use super::super::program::{DefId, DefKind, FileIx, Space};
use super::super::ty::{Key as TyKey, Ty};
use super::codes;
use super::fragment::{Finding, Fragment};
use super::geometry;
use super::path::{Key, Path};
use super::quantity::Quantity;
use super::sym;
use super::value::{
    Callable, Cond, Domain, Extreme, MeaningRef, Noted, Op, Phase, Query, Struct, Sym, Test, Value, Wish,
};
use super::world::World;

pub(super) use bench::sweeps;
pub use body::{Args, Stated, elaborate, record, stated_by};
pub(super) use body::{Bench, elaborate_bench, parameter};
pub(super) use points::{later_message, points_of};
pub(super) use sketch::finding as sketch_finding;
use title::tr;

/// How many steps the design may take, and each check over it, before `eval.budget` (spec 8.7). A build input: the
/// project states it as `steps` in `[limits]`, never the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Steps(u64);

impl Steps {
    pub const DEFAULT: u64 = 1_000_000;
    /// A list of this length still fits into the memory of a usual machine.
    pub const MAX: u64 = 100_000_000;

    /// What the project states, clamped by the constant of the toolchain; the default where it states nothing.
    pub fn new(stated: Option<u64>) -> Steps {
        Steps(stated.unwrap_or(Steps::DEFAULT).clamp(1, Steps::MAX))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

impl Default for Steps {
    fn default() -> Steps {
        Steps::new(None)
    }
}

pub struct Eval<'a, 'w> {
    pub(super) w: &'w World<'a>,
    pub(super) out: Fragment,
    file: FileIx,
    locals: BTreeMap<Span, Value>,
    /// The elements of the queries around the expression, the innermost last.
    elements: Vec<Value>,
    /// A temperature here is a difference: the side of a tolerance.
    difference: bool,
    steps: u64,
    /// The path of the `let` whose initializer makes connection points.
    path: Option<Path>,
    /// Whether [`Self::path`] is the port that the expression is given to, not a `let`.
    in_place: bool,
    body: body::Body<'a>,
    /// The design a check reads.
    finished: Option<finished::Finished<'w, 'a>>,
    /// The names of a module that is not elaborated here stand for its objects by their paths: a context speaks about
    /// its root from outside.
    outside: bool,
    naming: naming::Naming,
}

impl core::fmt::Debug for Eval<'_, '_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let out = &self.out;
        f.debug_struct("Eval").field("out", out).finish_non_exhaustive()
    }
}
impl<'a, 'w> Eval<'a, 'w> {
    pub(in super::super) fn new(w: &'w World<'a>, file: FileIx, module: Option<DefId>) -> Eval<'a, 'w> {
        Eval {
            w,
            out: Fragment::new(module.unwrap_or(DefId::NONE)),
            file,
            locals: BTreeMap::new(),
            elements: Vec::new(),
            difference: false,
            steps: 0,
            path: None,
            in_place: false,
            body: body::Body::default(),
            finished: None,
            outside: false,
            naming: naming::Naming::default(),
        }
    }

    pub(super) fn file(&self) -> FileIx {
        self.file
    }

    pub(super) fn report(&mut self, code: zap_base::diag::Code, span: Span, message: impl Into<String>) {
        let loc = self.w.loc(self.file, span);
        let mut finding = Finding::error(code, loc, message);
        if code == codes::EVAL_BUDGET {
            finding.hint = Some("`steps` in `[limits]` of `zap.toml` sets the limit".to_owned());
        }
        self.out.findings.push(finding);
    }

    pub(super) fn budget(&self) -> u64 {
        self.w.outside.steps.get()
    }

    /// Runs `f` as if in `file`, outside every query.
    fn in_file<T>(&mut self, file: FileIx, f: impl FnOnce(&mut Self) -> T) -> T {
        let file = std::mem::replace(&mut self.file, file);
        let elements = std::mem::take(&mut self.elements);
        let difference = std::mem::take(&mut self.difference);
        let path = self.path.take();
        let out = f(self);
        self.path = path;
        self.difference = difference;
        self.elements = elements;
        self.file = file;
        out
    }

    /// Counts a step; `false` once the budget is used up, which `at` is told about once.
    fn step(&mut self, at: Span) -> bool {
        self.steps += 1;
        let budget = self.budget();
        if self.steps == budget {
            let of = if self.finished.is_some() { "check" } else { "build" };
            self.report(
                codes::EVAL_BUDGET,
                at,
                format!("the {of} takes more than {budget} steps; it stops here"),
            );
        }
        self.steps < budget
    }

    /// Counts the points a call has made as steps; `false` once the budget is used up.
    pub(super) fn charge(&mut self, made: &Value, at: Span) -> bool {
        let points = match made {
            Value::List(items) => items.len(),
            Value::Map(entries) => entries.len(),
            _ => return true,
        };
        let budget = self.budget();
        let points = u64::try_from(points).unwrap_or(budget);
        if self.steps < budget && self.steps.saturating_add(points) >= budget {
            self.steps = budget - 1;
            return self.step(at);
        }
        self.steps = self.steps.saturating_add(points);
        true
    }
    fn ty(&self, e: &Expr) -> Option<&'a Ty> {
        self.w.ty(self.file, e.id)
    }

    // ---- expressions ------------------------------------------------------------------------------------------------------

    pub(in super::super) fn eval(&mut self, e: &'a Expr) -> Value {
        match &e.kind {
            ExprKind::Number(text) => {
                if !text.contains(['.', 'e', 'E'])
                    && let Ok(i) = text.replace('_', "").parse::<i64>()
                {
                    return Value::Int(i);
                }
                Quantity::point(super::scale::number(text)).into()
            }
            ExprKind::Quantity { number, .. } => match self.w.reference(self.file, e.id) {
                Some(Ref::Unit(suffix)) => match self.w.quantity(number, suffix, self.difference) {
                    Some(value) => Quantity::point(value).into(),
                    None => {
                        if self.w.lacks_rate(suffix.unit) {
                            let name = self.w.name(suffix.unit);
                            let message = format!("the context gives no exchange rate for `{name}`");
                            self.report(codes::UNITS_NO_RATE, e.span, message);
                        }
                        Value::Error
                    }
                },
                _ => Value::Error,
            },
            ExprKind::Date(text) => Value::Date(text.as_str().into()),
            ExprKind::Bool(b) => Value::Bool(*b),
            ExprKind::Nc => Value::Nc,
            ExprKind::String(parts) => self.string(parts),
            ExprKind::Name(_) => self.name(e),
            ExprKind::Tuple(items) => Value::Tuple(items.iter().map(|e| self.eval(e)).collect()),
            ExprKind::List(items) => self.list(items),
            ExprKind::Record(record) => self.map(e, record),
            ExprKind::With { base, record, update } => self.with(e, base, record, *update),
            ExprKind::Call { callee, args } => self.call(e, callee, args),
            ExprKind::Index { base, keys } => {
                let base = self.eval(base);
                self.index(&base, keys)
            }
            ExprKind::Member { base, member } => {
                let of = base;
                let base = self.eval(of);
                if self.outside
                    && let Some(value) = self.member_outside(&base, of, &member.name, member.span)
                {
                    return value;
                }
                self.member(&base, &member.name, member.span)
            }
            ExprKind::Fact(_) => Value::Later(Phase::Selection),
            ExprKind::Of { query, of } => {
                let of = self.eval(of);
                let domain = match query.as_name().map(|n| n.name.as_str()) {
                    Some("pins") => Domain::Pins,
                    Some("ports") => Domain::Ports,
                    Some("nets") => Domain::Nets,
                    Some("instances") => Domain::Instances,
                    _ => return Value::Error,
                };
                Value::Query(Arc::new(Query::Of(domain, of)))
            }
            ExprKind::Unary { op, operand } => self.unary(*op, operand),
            ExprKind::Binary { op, left, right, .. } => self.binary(e, *op, left, right),
            ExprKind::Tolerance { nominal, plus, minus } => self.tolerance(e, nominal, plus, minus),
            ExprKind::Prefer { value, wish } => {
                let value = self.eval(value);
                let wish = self.wish(wish);
                note(value, |n| n.prefer = wish)
            }
            ExprKind::Because { value, reason } => {
                let value = self.eval(value);
                let because = match self.eval(reason) {
                    Value::Str(text) => Some(text),
                    _ => None,
                };
                note(value, |n| n.because = because)
            }
            ExprKind::Where { query, condition } => {
                let of = self.eval(query);
                let Some(of) = self.query(&of) else {
                    return Value::Error;
                };
                let condition = self.closure(condition);
                Value::Query(Arc::new(Query::Where(Arc::new(of), condition)))
            }
            ExprKind::Is { value, meanings } => {
                let subject = match value {
                    Some(value) => self.eval(value),
                    None => self.elements.last().cloned().unwrap_or(Value::Error),
                };
                self.is(&subject, meanings)
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                let condition_value = self.eval(condition);
                let Some(c) = self.cond(&condition_value) else {
                    return Value::Error;
                };
                let quantity = matches!(self.ty(e).map(Ty::plain), Some(Ty::Quantity(_)));
                let known = if quantity {
                    c.known()
                } else {
                    self.decided(&condition_value, condition.span)
                };
                match known {
                    Some(true) => self.eval(then),
                    Some(false) => self.eval(otherwise),
                    None => {
                        if let Some(phase) = c.lost() {
                            return Value::Later(phase);
                        }
                        let (a, b) = (self.eval(then), self.eval(otherwise));
                        match (self.sym(&a), self.sym(&b)) {
                            (Some(a), Some(b)) if quantity => {
                                Sym::If(Arc::new(c), Arc::new(a), Arc::new(b)).into()
                            }
                            // It decides something that has no undecided values.
                            _ => {
                                let phase = c.later().unwrap_or(Phase::Fields);
                                self.later(&Value::Cond(Arc::new(c)), phase)
                            }
                        }
                    }
                }
            }
            ExprKind::Match { value, arms } => {
                let of = self.eval(value);
                let of = self.early(of, value.span);
                self.match_arms(&of, arms)
            }
            ExprKind::Lambda { .. } => Value::Function(Arc::new(self.closure(e))),
            ExprKind::Sketch(stmts) => self.sketch(e, stmts),
            ExprKind::All | ExprKind::Error => Value::Error,
        }
    }

    /// What stands for a value that needs `phase`. While a `resolved` parameter is still open this is no mistake.
    fn later(&mut self, of: &Value, phase: Phase) -> Value {
        self.body.note_needs(of);
        Value::Later(phase)
    }

    fn string(&mut self, parts: &'a [StringPart]) -> Value {
        let mut out = String::new();
        for part in parts {
            match part {
                StringPart::Text(text) => out.push_str(text),
                // The placeholder of a template has no type; its reader fills it.
                StringPart::Expr(e) if self.ty(e).is_none() => {
                    out.push('{');
                    if let Some(name) = e.as_name() {
                        out.push_str(&name.name);
                    }
                    out.push('}');
                }
                StringPart::Expr(e) => match self.eval(e) {
                    Value::Error => return Value::Error,
                    v => match self.display(&v, None).or_else(|| self.show(&v)) {
                        Some(text) => out.push_str(&text),
                        None => return Value::Later(Phase::Fields),
                    },
                },
            }
        }
        Value::text(out)
    }

    /// A value inside a string: discrete values as written, a quantity as its number in coherent units.
    fn show(&self, value: &Value) -> Option<String> {
        Some(match value.plain() {
            Value::Bool(b) => b.to_string(),
            Value::Int(i) => i.to_string(),
            Value::Str(s) | Value::Date(s) => s.to_string(),
            Value::Variant { def, index, .. } => self.w.variant(*def, *index)?.to_owned(),
            Value::None => "None".to_owned(),
            v => self.sym(v)?.known()?.single()?.to_f64().to_string(),
        })
    }

    // ---- names -----------------------------------------------------------------------------------------------------------------

    fn name(&mut self, e: &'a Expr) -> Value {
        let Some(to) = self.w.reference(self.file, e.id) else {
            return Value::Error;
        };
        match to {
            Ref::Local(span) if self.body.spreads.contains(span) => {
                let name = e.as_name().map_or("", |n| n.name.as_str());
                self.out.member(name).cloned().unwrap_or(Value::Error)
            }
            Ref::Local(span) if self.outside && !self.knows(*span) => {
                let name = e.as_name().map_or("", |n| n.name.as_str());
                self.name_outside(name, *span, e.span)
            }
            Ref::Local(span) => self.local(*span),
            Ref::Element => {
                let Some(element) = self.elements.last().cloned() else {
                    return Value::Error;
                };
                match e.as_name() {
                    Some(name) if name.name != "self" => self.member(&element, &name.name, name.span),
                    _ => element,
                }
            }
            Ref::Def(def) => self.definition(*def),
            Ref::Variant(def, index) => self.variant(*def, *index, Vec::new()),
            Ref::Meaning(def, members) => Value::Meaning(
                Arc::new(MeaningRef {
                    def: *def,
                    number: None,
                    members: members.iter().map(|m| m.as_str().into()).collect(),
                }),
                Arc::from([]),
            ),
            Ref::Builtin(name) => match *name {
                "None" => Value::None,
                "Some" => Value::Bool(true),
                "nets" => domain(Domain::Nets),
                "ports" => domain(Domain::Ports),
                "pins" => domain(Domain::Pins),
                "instances" => domain(Domain::Instances),
                "tracks" => {
                    let track = self.w.program.std_def("layout", Space::Value, "Track");
                    domain(track.map_or(Domain::All, Domain::Facts))
                }
                "all" => self.all(e),
                "lower" | "higher" | "any" => Value::Wish(Arc::new(Wish {
                    kind: name,
                    args: Vec::new(),
                    shape: None,
                    weight: None,
                })),
                name => Value::Function(Arc::new(Callable::Builtin(name))),
            },
            Ref::OwnPin(span) => self.locals.get(span).cloned().unwrap_or_else(|| {
                let name = e.as_name().map_or("", |n| n.name.as_str());
                Value::Object(Path::name(name))
            }),
            Ref::Unit(_) => Value::Error,
        }
    }

    /// `all`: every element of the type that the place expects.
    fn all(&self, e: &Expr) -> Value {
        let element = self.ty(e).and_then(Ty::element).map(Ty::plain);
        let of = match element {
            Some(Ty::Conn) => Domain::Nets,
            Some(Ty::Net(kind)) => Domain::Of(*kind),
            Some(Ty::Pin) => Domain::Pins,
            Some(Ty::AnyInstance | Ty::Placeable) => Domain::Instances,
            Some(Ty::Struct(def, _)) if self.w.facet(*def).is_some() => Domain::Facts(*def),
            Some(Ty::Instance(def)) => return Value::Query(Arc::new(Query::Module(*def))),
            Some(Ty::Subject) => {
                let [a, b] = [Domain::Instances, Domain::Nets].map(|d| Arc::new(Query::Domain(d)));
                return Value::Query(Arc::new(Query::Union(a, b)));
            }
            _ => Domain::All,
        };
        domain(of)
    }
    fn local(&mut self, span: Span) -> Value {
        if let Some(value) = self.locals.get(&span) {
            return value.clone();
        }
        self.force(span)
    }

    fn definition(&mut self, def: DefId) -> Value {
        match self.w.program.def(def).kind {
            DefKind::Let => {
                let value = self.w.constant(def);
                self.out.reads.extend(self.w.constant_reads(def));
                value
            }
            DefKind::Fn => Value::Function(Arc::new(Callable::Fn(def))),
            DefKind::Module => Value::Module(Arc::new(super::value::ModuleValue {
                def,
                args: Vec::new(),
            })),
            _ => Value::Type(def),
        }
    }

    /// A variant with the given data, the rest from the defaults of its declaration.
    fn variant(&mut self, def: DefId, index: usize, given: Vec<(Option<Arc<str>>, Value)>) -> Value {
        let variants = self.w.signatures.enums.get(&def).map(|(_, v)| Arc::clone(v));
        let Some(sig) = variants.as_ref().and_then(|v| v.get(index)) else {
            return Value::Error;
        };
        let file = self.w.program.def(def).file;
        let mut positional = given.iter().filter(|(n, _)| n.is_none());
        let data = sig.data.iter().map(|param| {
            let name = param.name.as_deref();
            let given = given
                .iter()
                .find(|(n, _)| n.is_some() && n.as_deref() == name)
                .or_else(|| positional.next())
                .map(|(_, v)| v.clone());
            let value = match (given, param.default) {
                (Some(value), _) => coerce(value, &param.ty),
                (None, Some(default)) => self.default_value(file, def, default, &param.ty),
                (None, None) => Value::Error,
            };
            (name.map(Arc::from), value)
        });
        let data: Arc<[_]> = data.collect();
        if data.iter().any(|(_, v)| v.is_error()) {
            return Value::Error;
        }
        Value::Variant {
            def,
            index: u32::try_from(index).unwrap_or(u32::MAX),
            data,
        }
    }

    /// The default of a parameter or field of the declaration `def`.
    pub(super) fn default_of(&mut self, def: DefId, of: &super::super::ParamSig) -> Option<Value> {
        let file = self.w.program.def(def).file;
        Some(self.default_value(file, def, of.default?, &of.ty))
    }

    /// The default `id` of a parameter or field of `def`.
    fn default_value(&mut self, file: FileIx, def: DefId, id: ast::ExprId, ty: &Ty) -> Value {
        match default_expr(&self.w.program.stmt(def).kind, id) {
            Some(e) => {
                let value = self.in_file(file, |s| s.eval(e));
                coerce(value, ty)
            }
            None => Value::Error,
        }
    }

    // ---- numbers and conditions ---------------------------------------------------------------------------------------------------

    /// A value as a quantity.
    pub(super) fn sym(&self, value: &Value) -> Option<Sym> {
        sym::sym(value)
    }

    pub(super) fn cond(&self, value: &Value) -> Option<Cond> {
        match value.plain() {
            Value::Bool(b) => Some(Cond::Const(*b)),
            Value::Cond(c) => Some((**c).clone()),
            Value::Later(phase) => Some(Cond::Later(*phase)),
            // An answer that the kernel gives later.
            v @ Value::Kernel(_) => Some(Cond::Same(Arc::new(v.clone()), Arc::new(Value::Bool(true)))),
            _ => None,
        }
    }

    /// The value of `e`, which has to be known now. A context says how the design is built: there it can name an object of
    /// the design, but not compute with what the object settles to.
    pub(super) fn operand(&mut self, e: &'a Expr) -> Value {
        let value = self.eval(e);
        let settles = || {
            matches!(
                self.ty(e).map(Ty::plain),
                Some(Ty::Quantity(_) | Ty::Bool | Ty::Int | Ty::String | Ty::Date)
            )
        };
        if self.outside && matches!(value.plain(), Value::Object(_)) && settles() {
            let message = "a context says how the design is built and cannot read a value from it";
            self.report(codes::PHASE_TOO_LATE, e.span, message);
            return Value::Error;
        }
        value
    }
    fn unary(&mut self, op: UnaryOp, operand: &'a Expr) -> Value {
        let value = self.operand(operand);
        match (op, value.plain()) {
            (_, Value::Error) => Value::Error,
            (UnaryOp::Not, v) => self.cond(v).map_or(Value::Error, |c| Cond::negate(c).into()),
            (UnaryOp::Neg, Value::Int(i)) => i.checked_neg().map_or(Value::Error, Value::Int),
            (op, v) => {
                let Some(s) = self.sym(v) else {
                    return Value::Error;
                };
                match (op, &s) {
                    (_, Sym::Later(phase)) => Value::Later(*phase),
                    (UnaryOp::Neg, _) => Sym::negate(s).into(),
                    (UnaryOp::AtLeast, Sym::Const(q)) => q.at_least().into(),
                    (UnaryOp::AtLeast, _) => Sym::AtLeast(Arc::new(s)).into(),
                    (_, Sym::Const(q)) => q.at_most().into(),
                    _ => Sym::AtMost(Arc::new(s)).into(),
                }
            }
        }
    }

    fn binary(&mut self, e: &'a Expr, op: BinaryOp, left: &'a Expr, right: &'a Expr) -> Value {
        if op == BinaryOp::PlusMinus {
            return self.tolerance(e, left, right, right);
        }
        let (mut a, mut b) = (self.operand(left), self.operand(right));
        // How often a loop turns is structure.
        if op == BinaryOp::Range && !matches!(self.ty(e).map(Ty::plain), Some(Ty::Quantity(_))) {
            (a, b) = (self.early(a, left.span), self.early(b, right.span));
        }
        if a.is_error() || b.is_error() {
            return Value::Error;
        }
        let (a, b) = (a.plain(), b.plain());
        let kernel = |v: &Value| matches!(v, Value::Kernel(_) | Value::Geometry(_));
        if (kernel(a) || kernel(b))
            && let Some(name) = geometry_operator(op)
            && !matches!(self.ty(e).map(Ty::plain), Some(Ty::Quantity(_)))
        {
            return self.operation(name, a, b, e.span);
        }
        match op {
            BinaryOp::And | BinaryOp::Or => match (self.cond(a), self.cond(b)) {
                (Some(a), Some(b)) if op == BinaryOp::And => Cond::and(a, b).into(),
                (Some(a), Some(b)) => Cond::or(a, b).into(),
                _ => Value::Error,
            },
            BinaryOp::Eq => self.equal(a, b).map_or(Value::Error, Value::from),
            BinaryOp::Ne => self.equal(a, b).map_or(Value::Error, |c| Cond::negate(c).into()),
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => self.order(op, a, b),
            BinaryOp::In => self.within(a, b),
            BinaryOp::Union => self.union(a, b),
            BinaryOp::Range => self.range(e, a, b),
            BinaryOp::Intersect => match (self.query(a), self.query(b)) {
                (Some(a), Some(b)) => Value::Query(Arc::new(Query::Common(Arc::new(a), Arc::new(b)))),
                _ => self.operation("intersect", a, b, e.span),
            },
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                self.arithmetic(op, a, b, e.span)
            }
            BinaryOp::Pow => {
                let exponent = match b {
                    Value::Int(n) => i32::try_from(*n).ok(),
                    _ => None,
                };
                match (a, exponent) {
                    (Value::Int(base), Some(n)) if n >= 0 => u32::try_from(n)
                        .ok()
                        .and_then(|n| base.checked_pow(n))
                        .map_or(Value::Error, Value::Int),
                    (a, Some(n)) => self.sym(a).map_or(Value::Error, |s| Sym::pow(s, n).into()),
                    (_, None) => Value::Error,
                }
            }
            BinaryOp::PlusMinus => Value::Error,
        }
    }

    fn arithmetic(&mut self, op: BinaryOp, a: &Value, b: &Value, at: Span) -> Value {
        match (op, a, b) {
            (BinaryOp::Add, Value::Int(a), Value::Int(b)) => {
                a.checked_add(*b).map_or(Value::Error, Value::Int)
            }
            (BinaryOp::Sub, Value::Int(a), Value::Int(b)) => {
                a.checked_sub(*b).map_or(Value::Error, Value::Int)
            }
            (BinaryOp::Mul, Value::Int(a), Value::Int(b)) => {
                a.checked_mul(*b).map_or(Value::Error, Value::Int)
            }
            (BinaryOp::Add, Value::List(a), Value::List(b)) => {
                Value::List(a.iter().chain(b.iter()).cloned().collect())
            }
            (BinaryOp::Add | BinaryOp::Sub, Value::Tuple(a), Value::Tuple(b)) if a.len() == b.len() => {
                let items = a.iter().zip(b.iter());
                Value::Tuple(
                    items
                        .map(|(a, b)| self.arithmetic(op, a.plain(), b.plain(), at))
                        .collect(),
                )
            }
            _ => {
                if let (Some(x), Some(y)) = (self.sym(a), self.sym(b)) {
                    if let Some(phase) = x.lost().max(y.lost()) {
                        return Value::Later(phase);
                    }
                    let op = match op {
                        BinaryOp::Add => Op::Add,
                        BinaryOp::Sub => Op::Sub,
                        BinaryOp::Mul => Op::Mul,
                        _ => Op::Div,
                    };
                    return Sym::op(op, x, y).into();
                }
                match (op, self.query(a), self.query(b)) {
                    (BinaryOp::Add, Some(a), Some(b)) => {
                        Value::Query(Arc::new(Query::Union(Arc::new(a), Arc::new(b))))
                    }
                    (BinaryOp::Sub, Some(a), Some(b)) => {
                        Value::Query(Arc::new(Query::Minus(Arc::new(a), Arc::new(b))))
                    }
                    _ => self.operation(if op == BinaryOp::Add { "union" } else { "minus" }, a, b, at),
                }
            }
        }
    }

    /// An operator on geometry.
    fn operation(&mut self, name: &str, a: &Value, b: &Value, at: Span) -> Value {
        let shape = |v: &Value| matches!(v, Value::Kernel(_) | Value::Geometry(_) | Value::Later(_));
        if !shape(a) && !shape(b) {
            return Value::Error;
        }
        let args = vec![("a".into(), a.clone()), ("b".into(), b.clone())];
        geometry::operate(self, name, args, at)
    }

    pub(super) fn equal(&self, a: &Value, b: &Value) -> Option<Cond> {
        match self.same_point(a, b) {
            Some(same) => Some(Cond::Const(same)),
            None => sym::equal(a, b),
        }
    }

    fn order(&mut self, op: BinaryOp, a: &Value, b: &Value) -> Value {
        if let (Value::Date(a), Value::Date(b)) = (a, b) {
            return Value::Bool(match op {
                BinaryOp::Lt => a < b,
                BinaryOp::Le => a <= b,
                BinaryOp::Gt => a > b,
                _ => a >= b,
            });
        }
        let (Some(x), Some(y)) = (self.sym(a), self.sym(b)) else {
            return Value::Error;
        };
        let cond = match op {
            BinaryOp::Lt => Cond::test(Test::Lt, x, y),
            BinaryOp::Le => Cond::test(Test::Le, x, y),
            BinaryOp::Gt => Cond::test(Test::Lt, y, x),
            _ => Cond::test(Test::Le, y, x),
        };
        cond.into()
    }

    fn within(&mut self, a: &Value, b: &Value) -> Value {
        if let Some(contained) = self.contained(a, b) {
            return contained;
        }
        if let (Some(x), Some(y)) = (self.sym(a), self.sym(b)) {
            return Cond::test(Test::In, x, y).into();
        }
        match b {
            Value::Choice(items) | Value::List(items) => {
                let mut any = Cond::Const(false);
                for item in items.iter() {
                    let Some(same) = self.equal(a, item) else {
                        return Value::Error;
                    };
                    any = Cond::or(any, same);
                }
                any.into()
            }
            _ => self.equal(a, b).map_or(Value::Error, Value::from),
        }
    }

    fn union(&mut self, a: &Value, b: &Value) -> Value {
        if let (Some(x), Some(y)) = (self.sym(a), self.sym(b)) {
            return Sym::op(Op::Union, x, y).into();
        }
        if let (Some(x), Some(y)) = (self.query(a), self.query(b))
            && (matches!(a, Value::Query(_)) || matches!(b, Value::Query(_)))
        {
            return Value::Query(Arc::new(Query::Union(Arc::new(x), Arc::new(y))));
        }
        let mut items: Vec<Value> = Vec::new();
        for v in [a, b] {
            match v {
                Value::Choice(more) => items.extend(more.iter().cloned()),
                v => items.push(v.clone()),
            }
        }
        Value::Choice(items.into())
    }

    /// `a .. b`: whole numbers without the end, or a quantity with both ends.
    fn range(&mut self, e: &'a Expr, a: &Value, b: &Value) -> Value {
        if !matches!(self.ty(e).map(Ty::plain), Some(Ty::Quantity(_)))
            && let (Value::Int(from), Value::Int(to)) = (a, b)
        {
            let count = to.saturating_sub(*from);
            let budget = self.budget();
            if u64::try_from(count).is_ok_and(|n| n > budget) {
                self.steps = budget - 1;
                self.step(e.span);
                return Value::Error;
            }
            return Value::List((*from..*to).map(Value::Int).collect());
        }
        match (self.sym(a), self.sym(b)) {
            (Some(Sym::Const(a)), Some(Sym::Const(b))) => match Quantity::range(&a, &b) {
                Ok(q) => q.into(),
                Err(why) => {
                    self.report(codes::RANGE_INVALID, e.span, why);
                    Value::Error
                }
            },
            (Some(a), Some(b)) => Sym::op(Op::Range, a, b).into(),
            _ => Value::Error,
        }
    }

    fn tolerance(&mut self, e: &'a Expr, nominal: &'a Expr, plus: &'a Expr, minus: &'a Expr) -> Value {
        let relative = |s: &Self, side: &Expr| match s.ty(side) {
            Some(Ty::Quantity(dim)) => dim.is_ratio(),
            _ => true,
        };
        let value = self.eval(nominal);
        let outer = std::mem::replace(&mut self.difference, true);
        let sides = [plus, minus].map(|side| (self.eval(side), relative(self, side)));
        self.difference = outer;
        let [(plus, plus_relative), (minus, minus_relative)] = sides;
        let (Some(n), Some(p), Some(m)) = (self.sym(&value), self.sym(&plus), self.sym(&minus)) else {
            return Value::Error;
        };
        if let (Sym::Const(n), Sym::Const(p), Sym::Const(m)) = (&n, &p, &m) {
            return match n.tolerance((p, plus_relative), (m, minus_relative)) {
                Ok(q) => q.into(),
                Err(why) => {
                    self.report(codes::RANGE_INVALID, e.span, why);
                    Value::Error
                }
            };
        }
        Sym::Tolerance {
            nominal: Arc::new(n),
            plus: (Arc::new(p), plus_relative),
            minus: (Arc::new(m), minus_relative),
        }
        .into()
    }

    fn wish(&mut self, e: &'a Expr) -> Option<Wish> {
        let plain = |kind, args| Wish {
            kind,
            args,
            shape: None,
            weight: None,
        };
        match self.eval(e) {
            Value::Error => None,
            Value::Wish(wish) => Some((*wish).clone()),
            v @ Value::Function(_) => Some(plain("score", vec![v])),
            v => {
                let band = self
                    .sym(&v)
                    .and_then(|s| s.known())
                    .is_some_and(|q| q.single().is_none());
                Some(plain(if band { "band" } else { "toward" }, vec![v]))
            }
        }
    }

    // ---- members and indices ----------------------------------------------------------------------------------------------------------

    pub(super) fn member(&mut self, base: &Value, name: &str, at: Span) -> Value {
        if let Some(value) = self.finished_member(base, name) {
            return value;
        }
        let value = self.member_of(base, name, at);
        let value = self.settled(value);
        if let (true, Value::Struct(s) | Value::Fact(_, s)) = (self.finished.is_some(), base.plain()) {
            let sig = self.w.signatures.structs.get(&s.def);
            if let Some(field) = sig.and_then(|sig| sig.fields.iter().find(|f| f.is(name))) {
                self.learn(&value, &field.ty);
            }
        }
        value
    }

    fn member_of(&mut self, base: &Value, name: &str, at: Span) -> Value {
        match base.plain() {
            Value::Error => Value::Error,
            Value::Later(phase) => Value::Later(*phase),
            Value::Int(_) | Value::Quantity(_) | Value::Sym(_) => self.bound(base, name, at),
            Value::Str(text) if name == "len" => count(text.chars().count()),
            Value::Struct(s) | Value::Fact(_, s) => match s.field(name) {
                Some(v) => v.clone(),
                None if self.w.is_std(s.def, "layout", "Track") => self.track_member(base, s, name, at),
                None => Value::Later(Phase::Geometry),
            },
            Value::Bundle(b) => {
                let member = b.members.iter().chain(&b.fields).find(|(n, _)| &**n == name);
                member.map_or(Value::Error, |(_, v)| v.clone())
            }
            Value::Point(point) => self.point_member(*point, name),
            Value::Instance(child) => self.child_member(*child, name),
            Value::List(items) => match name {
                "len" => count(items.len()),
                "keys" => Value::List((0..items.len()).map(count).collect()),
                "values" => Value::List(Arc::clone(items)),
                _ => Value::List(items.iter().map(|v| self.member(v, name, at)).collect()),
            },
            Value::Map(entries) => match name {
                "len" => count(entries.len()),
                "keys" => Value::List(entries.iter().map(|(k, _)| self.w.key_value(k, None)).collect()),
                "values" => Value::List(entries.iter().map(|(_, v)| v.clone()).collect()),
                _ => Value::Map(
                    entries
                        .iter()
                        .map(|(k, v)| (k.clone(), self.member(v, name, at)))
                        .collect(),
                ),
            },
            Value::Query(q) if name == "len" => Sym::Len(Arc::clone(q)).into(),
            Value::Object(path) => Value::Object(self.moved_path(path.child(name))),
            Value::Module(_) | Value::Query(_) => Value::Later(Phase::Fields),
            Value::Kernel(call) => match name {
                _ if let Some(node) = geometry::node(call, name) => node,
                "min" | "max" | "nominal" | "tol" => self.bound(base, name, at),
                // Which elements there are is structure.
                "keys" | "values" => self.later(base, Phase::Geometry),
                _ => geometry::operate(self, name, vec![("of".into(), base.plain().clone())], at),
            },
            Value::Geometry(_) => {
                geometry::operate(self, name, vec![("of".into(), base.plain().clone())], at)
            }
            _ => Value::Later(Phase::Geometry),
        }
    }

    /// `main.tap`: an item of a track's path by its id (spec section 12.4).
    fn track_member(&mut self, base: &Value, track: &Struct, name: &str, at: Span) -> Value {
        // The region of its copper.
        if name == "shape" {
            return Value::Later(Phase::Geometry);
        }
        let Some(ids) = track.field("path").and_then(track_ids) else {
            return Value::Later(Phase::Geometry);
        };
        if !ids.iter().any(|id| **id == *name) {
            let message = format!("the path of this track has no item with the id `{name}`");
            self.report(codes::NODE_MISSING, at, message);
            return Value::Error;
        }
        match base.plain() {
            Value::Fact(path, _) => Value::Object(path.child(name)),
            _ => Value::Later(Phase::Geometry),
        }
    }
    /// `.min`, `.max`, `.nominal`, `.tol` of a quantity.
    fn bound(&mut self, base: &Value, name: &str, at: Span) -> Value {
        let which = match name {
            "min" => Extreme::Min,
            "max" => Extreme::Max,
            "nominal" => Extreme::Nominal,
            "tol" => Extreme::Tolerance,
            _ => return Value::Error,
        };
        let Some(s) = self.sym(base) else {
            return Value::Error;
        };
        let Sym::Const(q) = &s else {
            return Sym::Extreme(which, Arc::new(s)).into();
        };
        match sym::extreme(which, q) {
            Some(q) => q.into(),
            None if matches!(which, Extreme::Nominal | Extreme::Tolerance) => {
                self.report(codes::RANGE_NO_NOMINAL, at, "this range has no nominal");
                Value::Error
            }
            // An open end bounds nothing.
            None => Quantity::ENTIRE.into(),
        }
    }

    fn index(&mut self, base: &Value, keys: &'a [Expr]) -> Value {
        if let [key] = keys {
            match &key.kind {
                ExprKind::All => return base.clone(),
                ExprKind::Binary {
                    op: BinaryOp::Range,
                    left,
                    right,
                    ..
                } => return self.slice(base, key.span, left, right),
                _ => {}
            }
        }
        let values: Vec<Value> = keys.iter().map(|k| self.eval(k)).collect();
        if base.is_error() || values.iter().any(Value::is_error) {
            return Value::Error;
        }
        let span = match keys {
            [one] => one.span,
            keys => keys
                .first()
                .zip(keys.last())
                .map_or(Span::DETACHED, |(a, b)| Span {
                    end: b.span.end,
                    ..a.span
                }),
        };
        let value = match <[Value; 1]>::try_from(values) {
            Ok([one]) => one,
            Err(many) => Value::Tuple(many.into()),
        };
        self.at(base, &value, span)
    }

    /// The element of `base` with the key `value`.
    pub(super) fn at(&mut self, base: &Value, value: &Value, span: Span) -> Value {
        let value = &self.early(value.clone(), span);
        if let Value::Later(phase) = value.plain() {
            self.too_late(value, span);
            return Value::Later(*phase);
        }
        let Some(key) = self.w.key(value) else {
            if self.sym(value).is_some() {
                self.too_late(value, span);
            }
            return Value::Error;
        };
        match base.plain() {
            Value::List(items) | Value::Tuple(items) => {
                let Key::Int(i) = key else {
                    return Value::Error;
                };
                match usize::try_from(i).ok().and_then(|i| items.get(i)) {
                    Some(v) => v.clone(),
                    None => {
                        let message = format!("there is no element {i}; there are {}", items.len());
                        self.report(codes::INDEX_OUT_OF_RANGE, span, message);
                        Value::Error
                    }
                }
            }
            Value::Map(entries) => match entries.iter().find(|(k, _)| *k == key) {
                Some((_, v)) => v.clone(),
                None => {
                    self.report(codes::UNKNOWN_KEY, span, format!("there is no element `{key}`"));
                    Value::Error
                }
            },
            Value::Object(path) => Value::Object(path.key(key)),
            Value::Later(phase) => Value::Later(*phase),
            Value::Kernel(_) if value.as_key().is_some() => {
                let args = vec![
                    ("of".into(), base.plain().clone()),
                    ("key".into(), value.plain().clone()),
                ];
                geometry::operate(self, "item", args, span)
            }
            Value::Kernel(_) => Value::Later(Phase::Geometry),
            _ => Value::Error,
        }
    }

    fn slice(&mut self, base: &Value, span: Span, from: &'a Expr, to: &'a Expr) -> Value {
        let (from, to) = (self.eval(from), self.eval(to));
        let Value::List(items) = base.plain() else {
            return match base.plain() {
                Value::Later(p) => Value::Later(*p),
                Value::Kernel(_) => Value::Later(Phase::Geometry),
                _ => Value::Error,
            };
        };
        let (Value::Int(from), Value::Int(to)) = (from.plain(), to.plain()) else {
            return Value::Error;
        };
        let range = usize::try_from(*from).ok().zip(usize::try_from(*to).ok());
        match range.and_then(|(from, to)| items.get(from..to)) {
            Some(items) => Value::List(items.into()),
            None => {
                let message = format!("`{from}..{to}` is not inside `0..{}`", items.len());
                self.report(codes::INDEX_OUT_OF_RANGE, span, message);
                Value::Error
            }
        }
    }

    // ---- records --------------------------------------------------------------------------------------------------------------------------

    fn map(&mut self, e: &'a Expr, record: &'a Record) -> Value {
        let (key_ty, value_ty) = match self.ty(e).map(Ty::plain) {
            Some(Ty::Map(key, value)) => (Some(key), Some(&**value)),
            _ => (None, None),
        };
        let mut out: Vec<(Key, Value)> = Vec::new();
        for entry in &record.entries {
            let (key, value) = match &entry.kind {
                EntryKind::Named { name, value } => {
                    let key = match key_ty {
                        Some(TyKey::Of(t)) if matches!(**t, Ty::Enum(..)) => self.variant_key(t, &name.name),
                        _ => Some(Key::Name(name.name.as_str().into())),
                    };
                    (key, value)
                }
                EntryKind::Keyed { key, value } => {
                    let of_pins = matches!(key_ty, Some(TyKey::Of(t)) if **t == Ty::Pin);
                    let key = if of_pins {
                        written_path(key).map(|p| Key::Name(p.to_string().into()))
                    } else {
                        let key = self.eval(key);
                        self.w.key(&key)
                    };
                    (key, value)
                }
                _ => return Value::Error,
            };
            let mut value = self.eval(value);
            if let Some(ty) = value_ty {
                value = coerce(value, ty);
            }
            let Some(key) = key else {
                return Value::Error;
            };
            if out.iter().any(|(k, _)| *k == key) {
                self.report(
                    codes::DUPLICATE_KEY,
                    entry.span,
                    format!("the key `{key}` stands here twice"),
                );
                return Value::Error;
            }
            out.push((key, value));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Value::Map(out.into())
    }

    fn variant_key(&self, of: &Ty, name: &str) -> Option<Key> {
        let Ty::Enum(def, _) = of else { return None };
        let (_, variants) = self.w.signatures.enums.get(def)?;
        let index = variants.iter().position(|v| v.name == name)?;
        Some(Key::Variant(u32::try_from(index).ok()?, name.into()))
    }

    /// What an element makes has its place in the path.
    fn list(&mut self, items: &'a [Expr]) -> Value {
        let path = self.path.clone();
        let values = (0..).zip(items).map(|(i, e)| {
            self.path = path.as_ref().map(|p| p.key(Key::Int(i)));
            self.eval(e)
        });
        let values = Value::List(values.collect());
        self.path = path;
        values
    }

    fn with(&mut self, e: &'a Expr, base: &'a Expr, record: &'a Record, update: bool) -> Value {
        if update {
            let of = self.eval(base);
            return match of.plain() {
                Value::Struct(s) => {
                    let mut fields = s.fields.clone();
                    if !self.entries(s.def, record, &mut fields) {
                        return Value::Error;
                    }
                    Value::Struct(Arc::new(Struct {
                        fields,
                        ..(**s).clone()
                    }))
                }
                Value::Error => Value::Error,
                // A copy of an instance belongs to a transform.
                of => self.copy(of, record).unwrap_or(Value::Later(Phase::Selection)),
            };
        }
        if let ExprKind::Call { .. } = &base.kind {
            // An instance is made by its `let`; what is left here is an interface with arguments.
            return self.pack(e, base, record);
        }
        match self.w.reference(self.file, base.id) {
            Some(Ref::Def(def)) => match self.w.program.def(*def).kind {
                DefKind::Interface => self.pack(e, base, record),
                DefKind::Struct => self.structure(*def, record),
                _ => Value::Error,
            },
            Some(Ref::Variant(def, index)) => {
                let mut given = Vec::new();
                for entry in &record.entries {
                    let Some((name, value)) = named_entry(entry) else {
                        return Value::Error;
                    };
                    given.push((Some(name.into()), self.eval(value)));
                }
                self.variant(*def, *index, given)
            }
            _ if base.as_name().is_some_and(|n| n.name == "Range") => self.plain_range(e, record),
            _ => Value::Error,
        }
    }

    fn structure(&mut self, def: DefId, record: &'a Record) -> Value {
        let Some(sig) = self.w.signatures.structs.get(&def) else {
            return Value::Error;
        };
        let mut given = Vec::new();
        if !self.entries(def, record, &mut given) {
            return Value::Error;
        }
        let file = self.w.program.def(def).file;
        let mut fields = Vec::with_capacity(sig.fields.len());
        for field in &sig.fields {
            let Some(name) = field.name.as_deref() else {
                continue;
            };
            let at = given.iter().position(|(n, _)| &**n == name);
            let value = match (at, field.default) {
                (Some(at), _) => given.swap_remove(at).1,
                (None, Some(default)) => self.default_value(file, def, default, &field.ty),
                // A struct spread into it, or an error of the front end.
                (None, None) => return Value::Error,
            };
            fields.push((name.into(), value));
        }
        Value::Struct(Arc::new(Struct {
            def,
            fields,
            site: None,
            call: None,
        }))
    }

    /// Sets the fields a record names; `false` where a value has an error.
    fn entries(&mut self, def: DefId, record: &'a Record, fields: &mut Vec<(Arc<str>, Value)>) -> bool {
        let sig = self.w.signatures.structs.get(&def);
        let set = |fields: &mut Vec<(Arc<str>, Value)>, name: Arc<str>, value: Value| match fields
            .iter_mut()
            .find(|(n, _)| *n == name)
        {
            Some(slot) => slot.1 = value,
            None => fields.push((name, value)),
        };
        for entry in &record.entries {
            if let EntryKind::Spread(e) = &entry.kind {
                let Value::Struct(s) = self.eval(e).plain().clone() else {
                    return false;
                };
                for (name, value) in &s.fields {
                    set(fields, Arc::clone(name), value.clone());
                }
                continue;
            }
            let Some((name, value)) = named_entry(entry) else {
                return false;
            };
            let mut value = self.eval(value);
            if let Some(field) = sig.and_then(|s| s.fields.iter().find(|f| f.is(name))) {
                value = coerce(value, &field.ty);
            }
            if value.is_error() {
                return false;
            }
            set(fields, name.into(), value);
        }
        true
    }

    /// `Range { min, max, nominal }`.
    fn plain_range(&mut self, e: &'a Expr, record: &'a Record) -> Value {
        let mut parts = [None, None, None];
        for entry in &record.entries {
            let Some((name, value)) = named_entry(entry) else {
                return Value::Error;
            };
            let Some(at) = ["min", "max", "nominal"].iter().position(|n| *n == name) else {
                return Value::Error;
            };
            let value = self.eval(value);
            let Some(q) = self.sym(&value).and_then(|s| s.known()) else {
                return if value.is_error() {
                    Value::Error
                } else {
                    self.later(&value, Phase::Fields)
                };
            };
            let Some(bound) = q.single() else {
                self.report(codes::RANGE_INVALID, entry.span, "a bound is one value");
                return Value::Error;
            };
            parts[at] = Some(bound);
        }
        let [min, max, nominal] = parts;
        let set = Quantity::from(zap_base::num::Limits::between(min, max));
        if set.is_empty() || nominal.is_some_and(|n| !set.has(&n)) {
            let why = if set.is_empty() {
                "the range ends before it starts"
            } else {
                "the nominal lies outside the range"
            };
            self.report(codes::RANGE_INVALID, e.span, why);
            return Value::Error;
        }
        set.with_nominal(nominal).into()
    }

    // ---- patterns ----------------------------------------------------------------------------------------------------------------------------

    /// Binds the names of `pattern`; `Some(false)` where the value does not match, `None` where that is not known.
    pub(super) fn bind(&mut self, pattern: &'a Pattern, value: &Value) -> Option<bool> {
        let value = value.plain();
        match &pattern.kind {
            PatternKind::Wildcard | PatternKind::Rest => Some(true),
            PatternKind::Error => None,
            PatternKind::Literal(e) => {
                let want = self.eval(e);
                self.equal(value, &want)?.known()
            }
            PatternKind::Name(path) => {
                let name = path.last()?;
                if path.len() == 1 && name.name == "None" {
                    return if matches!(value, Value::Later(_)) {
                        None
                    } else {
                        Some(*value == Value::None)
                    };
                }
                let Some((_, wanted)) = self.w.named_variant(self.file, name.span) else {
                    self.locals.insert(name.span, value.clone());
                    return Some(true);
                };
                match value {
                    Value::Variant { index, .. } => Some(*index as usize == wanted),
                    // Whether it is this variant is decided later, or it never was a value.
                    _ => None,
                }
            }
            PatternKind::Indexed { name, .. } => {
                self.locals.insert(name.span, value.clone());
                Some(true)
            }
            PatternKind::Tuple(items) => {
                if let Value::Kernel(_) = value {
                    for (i, item) in items.iter().enumerate() {
                        let part = self.at(value, &count(i), item.span);
                        self.bind(item, &part);
                    }
                    return None;
                }
                let Value::Tuple(values) = value else {
                    return self.bind_nothing(items);
                };
                let mut all = Some(true);
                for (item, value) in items.iter().zip(values.iter()) {
                    all = sym::kleene_and(all, self.bind(item, value));
                }
                all
            }
            PatternKind::Or(items) => {
                let mut any = Some(false);
                for item in items {
                    let one = self.bind(item, value);
                    if one == Some(true) {
                        return one;
                    }
                    any = sym::kleene_or(any, one);
                }
                any
            }
            PatternKind::Call { path, fields } | PatternKind::Record { path, fields, .. } => {
                let name = path.last()?;
                match value {
                    Value::Variant { def, index, data } => {
                        if self.w.variant(*def, *index)? != name.name {
                            return Some(false);
                        }
                        let mut positional = data.iter();
                        let mut all = Some(true);
                        for field in fields {
                            let key = field.name.as_ref().map(|n| n.name.as_str()).or_else(|| {
                                let by_name = matches!(pattern.kind, PatternKind::Record { .. });
                                field_name(&field.pattern).filter(|_| by_name)
                            });
                            let part = match key {
                                Some(key) => data.iter().find(|(n, _)| n.as_deref() == Some(key)),
                                None => positional.next(),
                            };
                            if let Some((_, part)) = part {
                                all = sym::kleene_and(all, self.bind(&field.pattern, part));
                            }
                        }
                        all
                    }
                    Value::Error | Value::Later(_) | Value::Choice(_) => None,
                    _ if name.name == "Some" => match (value, fields.first()) {
                        (Value::None, _) => Some(false),
                        (Value::Some(value), Some(field)) => self.bind(&field.pattern, value),
                        (value, Some(field)) => self.bind(&field.pattern, value),
                        _ => Some(true),
                    },
                    // A struct or an interface has its fields by name.
                    _ => {
                        let mut all = Some(true);
                        for field in fields {
                            let key = field.name.as_ref().map(|n| n.name.as_str());
                            let Some(key) = key.or_else(|| field_name(&field.pattern)) else {
                                continue;
                            };
                            let part = self.member(value, key, field.pattern.span);
                            all = sym::kleene_and(all, self.bind(&field.pattern, &part));
                        }
                        all
                    }
                }
            }
        }
    }

    fn bind_nothing(&mut self, items: &'a [Pattern]) -> Option<bool> {
        for item in items {
            self.bind(item, &Value::Error);
        }
        None
    }

    /// A value as a selection.
    pub(super) fn query(&self, value: &Value) -> Option<Query> {
        Some(match value.plain() {
            Value::Query(q) => (**q).clone(),
            Value::Module(m) => Query::Module(m.def),
            Value::List(items) => Query::Items(Arc::clone(items)),
            Value::Map(entries) => Query::Items(entries.iter().map(|(_, v)| v.clone()).collect()),
            v @ (Value::Instance(_)
            | Value::Point(_)
            | Value::Object(_)
            | Value::Bundle(_)
            | Value::Fact(..)) => Query::Items(Arc::from([v.clone()])),
            _ => return None,
        })
    }
}

/// The operators that combine shapes; the engine of geometry reads them as calls.
fn geometry_operator(op: BinaryOp) -> Option<&'static str> {
    match op {
        BinaryOp::Add | BinaryOp::Union => Some("union"),
        BinaryOp::Sub => Some("minus"),
        BinaryOp::Intersect => Some("intersect"),
        _ => None,
    }
}

fn domain(of: Domain) -> Value {
    Value::Query(Arc::new(Query::Domain(of)))
}

fn count(n: usize) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

/// Adds a wish or a reason to a value; the value keeps what it has.
fn note(value: Value, add: impl FnOnce(&mut Noted)) -> Value {
    let mut noted = match value {
        Value::Error => return Value::Error,
        Value::Noted(noted) => (*noted).clone(),
        value => Noted {
            value,
            prefer: None,
            because: None,
        },
    };
    add(&mut noted);
    Value::Noted(Arc::new(noted))
}

/// A whole number where a quantity is expected is one (spec 4.4).
pub(super) fn coerce(value: Value, ty: &Ty) -> Value {
    match (&value, ty.plain()) {
        (Value::Int(i), Ty::Quantity(_)) => Quantity::point(*i).into(),
        (Value::List(items), Ty::List(t) | Ty::Set(t)) if matches!(t.plain(), Ty::Quantity(_)) => {
            Value::List(items.iter().map(|v| coerce(v.clone(), t)).collect())
        }
        _ => value,
    }
}

/// `name: value`, or the shorthand `name`.
pub(super) fn named_entry(entry: &ast::Entry) -> Option<(&str, &Expr)> {
    match &entry.kind {
        EntryKind::Named { name, value } => Some((&name.name, value)),
        EntryKind::Value(value) => Some((&value.as_name()?.name, value)),
        _ => None,
    }
}

fn field_name(pattern: &Pattern) -> Option<&str> {
    match &pattern.kind {
        PatternKind::Name(path) => path.last().map(|n| n.name.as_str()),
        _ => None,
    }
}

/// `usb.p` and `pin[Dp1]` as written.
fn written_path(e: &Expr) -> Option<Path> {
    match &e.kind {
        ExprKind::Name(path) => Some(Path::name(path.last()?.name.as_str())),
        ExprKind::Member { base, member } => Some(written_path(base)?.child(member.name.as_str())),
        ExprKind::Index { base, keys } => {
            let [key] = keys.as_slice() else { return None };
            let key = match &key.kind {
                ExprKind::Number(n) => Key::Int(n.parse().ok()?),
                ExprKind::Name(path) => Key::Variant(0, path.last()?.name.as_str().into()),
                _ => return None,
            };
            Some(written_path(base)?.key(key))
        }
        _ => None,
    }
}

/// The default with the number `id` among the parameters and fields of a declaration.
fn default_expr(stmt: &ast::StmtKind, id: ast::ExprId) -> Option<&Expr> {
    use ast::{StmtKind as S, VariantData as D};
    let among = |params: &'_ [ast::Param]| -> Option<usize> {
        params
            .iter()
            .position(|p| p.default.as_ref().is_some_and(|d| d.id == id))
    };
    let of = |params| -> Option<&Expr> {
        let params: &[ast::Param] = params;
        params.get(among(params)?)?.default.as_ref()
    };
    match stmt {
        S::Module(m) => of(m.params.as_deref()?),
        S::Fn(f) => of(&f.params),
        S::Struct(s) => of(&s.fields),
        S::Interface(i) => of(&i.params),
        S::Meaning(m) => of(&m.params),
        S::Enum(e) => e.variants.iter().find_map(|v| match &v.data {
            D::None => None,
            D::Call(data) | D::Record(data) => of(data),
        }),
        _ => None,
    }
}

/// The ids of the items of a track's path, those of guided spans included; `None` where one is not known.
fn track_ids(path: &Value) -> Option<Vec<Arc<str>>> {
    let mut out = Vec::new();
    for (_, item) in path.elements()? {
        let Value::Variant { data, .. } = item.plain() else {
            return None;
        };
        for (name, value) in data.iter() {
            match (name.as_deref(), value.plain()) {
                (Some("id"), Value::Str(id)) => out.push(Arc::clone(id)),
                (Some("id"), _) => return None,
                (None, items @ Value::List(_)) => out.extend(track_ids(items)?),
                _ => {}
            }
        }
    }
    Some(out)
}
