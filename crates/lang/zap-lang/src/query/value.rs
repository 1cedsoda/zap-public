//! What expressions evaluate to.
//!
//! A value holds nothing of the evaluation that made it: objects of the design are references relative to the instance
//! whose body is evaluated ([`PointRef`], [`CellRef`], a child's index), code is a [`Code`] handle, positions are
//! [`Loc`]s relative to their top-level statement. So a value can be part of a memoized fragment and of a memo key.

use std::sync::Arc;

use super::super::program::{DefId, FileIx};
use super::patch::{Setting, What};
use super::path::{Key, Path};
use super::quantity::Quantity;

/// A place in the source, relative to the top-level statement around it: text added above the statement does not move it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Loc {
    pub file: FileIx,
    pub stmt: u32,
    pub start: u32,
    pub end: u32,
}

/// A lambda or the condition of a query, by its number within its top-level statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Code {
    pub file: FileIx,
    pub stmt: u32,
    pub expr: u32,
}

/// The phases of spec 8.1. A value of a later one is not known yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Phase {
    Parameters,
    Fields,
    Selection,
    Geometry,
    Analysis,
}

/// A connection point: one of the instance itself, or an exposed one of a child, by index into
/// [`Fragment::points`](super::fragment::Fragment::points).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PointRef {
    Own(u32),
    Child(u32, u32),
}

/// A field (spec 8.2): a parameter, `out` or interface field by index into
/// [`Fragment::cells`](super::fragment::Fragment::cells), or a field of a point's connection kind by its position there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CellRef {
    Own(u32),
    Child(u32, u32),
    Net(PointRef, u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Extreme {
    Min,
    Max,
    Nominal,
    Tolerance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Function {
    Abs,
    Sqrt,
    Exp,
    Log10,
    Sin,
    Cos,
    Floor,
    Ceil,
    Round,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
    /// Not narrowed backwards.
    Range,
    Union,
}

/// A quantity that reads fields (phase 2).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Sym {
    Const(Quantity),
    /// With the phase-1 value of a parameter.
    Cell(CellRef, Option<Arc<Quantity>>),
    Op(Op, Arc<Sym>, Arc<Sym>),
    Neg(Arc<Sym>),
    Pow(Arc<Sym>, i32),
    Function(Function, Arc<Sym>),
    AtLeast(Arc<Sym>),
    AtMost(Arc<Sym>),
    Tolerance {
        nominal: Arc<Sym>,
        plus: (Arc<Sym>, bool),
        minus: (Arc<Sym>, bool),
    },
    /// Read as a constant once the rest has settled (spec 8.3).
    Extreme(Extreme, Arc<Sym>),
    If(Arc<Cond>, Arc<Sym>, Arc<Sym>),
    /// The number of elements of a query.
    Len(Arc<Query>),
    /// A measure that the kernel computes once what it reads is known.
    Kernel(Arc<KernelCall>),
    Later(Phase),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Test {
    Le,
    Lt,
    Eq,
    In,
    Same,
}

/// A condition that reads fields; Kleene logic (spec 5.5).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Cond {
    Const(bool),
    Test(Test, Arc<Sym>, Arc<Sym>),
    Not(Arc<Cond>),
    And(Arc<Cond>, Arc<Cond>),
    Or(Arc<Cond>, Arc<Cond>),
    /// Whether a net or an instance has all of these meanings.
    Is(Arc<Value>, Arc<[MeaningRef]>),
    /// Equality of values the kernel has yet to compute.
    Same(Arc<Value>, Arc<Value>),
    Later(Phase),
}

/// A meaning as `is`, `can` and purposes state it: `I2C(1).sda`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MeaningRef {
    pub def: DefId,
    /// `1` of `I2C(1)`.
    pub number: Option<i64>,
    pub members: Vec<Arc<str>>,
}

/// The value of an interface: its member nets and fields.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Bundle {
    pub def: DefId,
    pub params: Vec<(Arc<str>, Value)>,
    /// Nets, nested interfaces and collections; [`Value::None`] for an optional one that is absent.
    pub members: Vec<(Arc<str>, Value)>,
    /// [`Value::Sym`] of a cell.
    pub fields: Vec<(Arc<str>, Value)>,
}

/// A struct value. A struct declared with `fact(..)` is a fact; it is part of the design once a statement emits it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Struct {
    pub def: DefId,
    pub fields: Vec<(Arc<str>, Value)>,
    /// The call that made a fact.
    pub site: Option<Arc<super::facts::Site>>,
    /// The function that made it and its arguments, where a fact names them.
    pub call: Option<Arc<FactCall>>,
}

impl Struct {
    pub fn field(&self, name: &str) -> Option<&Value> {
        self.fields.iter().find(|(n, _)| &**n == name).map(|(_, v)| v)
    }
}

/// What a fact was called with: a patch of an argument calls again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FactCall {
    pub def: DefId,
    pub args: Vec<(Arc<str>, Value)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Callable {
    Fn(DefId),
    Builtin(&'static str),
    Lambda {
        code: Code,
        /// The names around it: where they are declared, within its statement.
        env: Arc<[(Loc, Value)]>,
    },
}

/// A module with some of its arguments (spec 6.5).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ModuleValue {
    pub def: DefId,
    pub args: Vec<(Arc<str>, Value)>,
}

/// What `nets`, `pins of x` and the like select from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Domain {
    Nets,
    Ports,
    Pins,
    Instances,
    /// The nets of one connection kind.
    Of(DefId),
    /// The facts of one type: `tracks`.
    Facts(DefId),
    /// `all` where nothing expects a type.
    All,
}

/// A selection (spec 9.7), as said; what it selects, a [`Selection`](super::select::Selection) finds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Query {
    Domain(Domain),
    /// Instances of a module and of modules derived from it.
    Module(DefId),
    Of(Domain, Value),
    Items(Arc<[Value]>),
    Where(Arc<Query>, Callable),
    Union(Arc<Query>, Arc<Query>),
    Minus(Arc<Query>, Arc<Query>),
    Common(Arc<Query>, Arc<Query>),
    /// The nets that conductors join to those of a value (spec 9.8).
    System(Value),
}

/// A call of a kernel function that something later answers: it keeps what was said.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KernelCall {
    /// Absent for an operator, a member (`x.start`, with `x` as `of`) and the parts of a sketch.
    pub def: Option<DefId>,
    pub name: Arc<str>,
    pub args: Vec<(Arc<str>, Value)>,
}

/// A shape with coordinates in nanometres. A point is a tuple of two lengths instead.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Geometry {
    Curve(zap_geom::value::Curve),
    Region(zap_geom::value::Region),
    Solid(zap_geom::value::Solid),
    /// What a DXF or SVG file draws: any number of curves, and how they are painted.
    Drawing(zap_geom::value::Drawn),
}
/// `prefer` and `because` of a value (spec 5.6).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Noted {
    pub value: Value,
    pub prefer: Option<Wish>,
    pub because: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Wish {
    /// `lower`, `higher`, `toward`, `band`, `away_from`, `steps`, `any`, or `score` for a function.
    pub kind: &'static str,
    pub args: Vec<Value>,
    pub shape: Option<(&'static str, Vec<Value>)>,
    pub weight: Option<Quantity>,
}

/// An instance with other arguments: `c with { v_rated: >= 10V }`, what a transform gives back.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Copy {
    pub child: u32,
    pub settings: Vec<Setting>,
    /// What it says about the inside.
    pub inside: Vec<What>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Value {
    /// The value of an expression with a finding; takes no part in further checks.
    Error,
    /// Not known before this phase.
    Later(Phase),
    None,
    Some(Arc<Value>),
    Bool(bool),
    Int(i64),
    Str(Arc<str>),
    Date(Arc<str>),
    Quantity(Arc<Quantity>),
    Sym(Arc<Sym>),
    Cond(Arc<Cond>),
    Noted(Arc<Noted>),
    Wish(Arc<Wish>),
    /// Alternatives left to selection: `X7R | C0G`.
    Choice(Arc<[Value]>),
    Variant {
        def: DefId,
        index: u32,
        data: Arc<[(Option<Arc<str>>, Value)]>,
    },
    Struct(Arc<Struct>),
    List(Arc<[Value]>),
    Map(Arc<[(Key, Value)]>),
    Tuple(Arc<[Value]>),
    Function(Arc<Callable>),
    Module(Arc<ModuleValue>),
    Type(DefId),
    Meaning(Arc<MeaningRef>, Arc<[(Arc<str>, Value)]>),
    /// A child, by index into [`Fragment::children`](super::fragment::Fragment::children).
    Instance(u32),
    Point(PointRef),
    Bundle(Arc<Bundle>),
    /// Something inside a child, by its path from the instance at hand.
    Object(Path),
    /// A fact bound with `let`, by the name.
    Fact(Path, Arc<Struct>),
    Query(Arc<Query>),
    Geometry(Arc<Geometry>),
    Kernel(Arc<KernelCall>),
    Nc,
    Copy(Arc<Copy>),
    /// The content of a scope as `transform all` gets it, with the steps applied to it.
    Content(Arc<[What]>),
}

impl From<Quantity> for Value {
    fn from(q: Quantity) -> Value {
        Value::Quantity(Arc::new(q))
    }
}

impl From<Sym> for Value {
    fn from(sym: Sym) -> Value {
        match sym {
            Sym::Const(q) => q.into(),
            Sym::Later(phase) => Value::Later(phase),
            Sym::Kernel(call) => Value::Kernel(call),
            sym => Value::Sym(Arc::new(sym)),
        }
    }
}

impl From<Cond> for Value {
    fn from(cond: Cond) -> Value {
        match cond {
            Cond::Const(b) => Value::Bool(b),
            Cond::Later(phase) => Value::Later(phase),
            cond => Value::Cond(Arc::new(cond)),
        }
    }
}

impl Value {
    pub fn text(text: impl Into<Arc<str>>) -> Value {
        Value::Str(text.into())
    }

    /// Without `prefer` and `because`.
    pub fn plain(&self) -> &Value {
        match self {
            Value::Noted(noted) => noted.value.plain(),
            v => v,
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self.plain(), Value::Error)
    }

    /// The elements of a collection with their keys.
    pub fn elements(&self) -> Option<Vec<(Key, Value)>> {
        match self.plain() {
            Value::List(items) => Some(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, v)| (Key::index(i), v.clone()))
                    .collect(),
            ),
            Value::Map(entries) => Some(entries.to_vec()),
            _ => None,
        }
    }

    pub fn is_collection(&self) -> bool {
        matches!(self.plain(), Value::List(_) | Value::Map(_))
    }

    /// A collection with these keys: a list where they are `0..n`.
    pub fn collection(entries: Vec<(Key, Value)>, keyed: bool) -> Value {
        if keyed {
            Value::Map(entries.into())
        } else {
            Value::List(entries.into_iter().map(|(_, v)| v).collect())
        }
    }

    pub fn as_key(&self) -> Option<Key> {
        Some(match self.plain() {
            Value::Int(i) => Key::Int(*i),
            Value::Str(s) => Key::Name(Arc::clone(s)),
            Value::Tuple(items) => Key::Tuple(items.iter().map(Value::as_key).collect::<Option<_>>()?),
            _ => return None,
        })
    }

    /// Rewrites every reference to an object of the design.
    pub fn map_refs(&self, to: &mut dyn Refs) -> Value {
        match self {
            Value::Error
            | Value::Later(_)
            | Value::None
            | Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Date(_)
            | Value::Quantity(_)
            | Value::Type(_)
            | Value::Geometry(_)
            | Value::Nc => self.clone(),
            Value::Some(v) => Value::Some(Arc::new(v.map_refs(to))),
            Value::Sym(s) => s.map_refs(to).into(),
            Value::Cond(c) => c.map_refs(to).into(),
            Value::Noted(n) => Value::Noted(Arc::new(Noted {
                value: n.value.map_refs(to),
                ..(**n).clone()
            })),
            Value::Wish(_) => self.clone(),
            // Both live only while the function of a transform runs.
            Value::Copy(_) | Value::Content(_) => Value::Later(Phase::Selection),
            Value::Choice(items) => Value::Choice(items.iter().map(|v| v.map_refs(to)).collect()),
            Value::Variant { def, index, data } => Value::Variant {
                def: *def,
                index: *index,
                data: data.iter().map(|(n, v)| (n.clone(), v.map_refs(to))).collect(),
            },
            Value::Struct(s) => Value::Struct(Arc::new(s.map_refs(to))),
            Value::List(items) => Value::List(items.iter().map(|v| v.map_refs(to)).collect()),
            Value::Map(entries) => {
                Value::Map(entries.iter().map(|(k, v)| (k.clone(), v.map_refs(to))).collect())
            }
            Value::Tuple(items) => Value::Tuple(items.iter().map(|v| v.map_refs(to)).collect()),
            Value::Function(f) => Value::Function(Arc::new(f.map_refs(to))),
            Value::Module(m) => Value::Module(Arc::new(m.map_refs(to))),
            Value::Meaning(m, args) => Value::Meaning(Arc::clone(m), named(args, to).into()),
            Value::Instance(child) => to.instance(*child),
            Value::Point(p) => to.point(*p),
            Value::Bundle(b) => Value::Bundle(Arc::new(Bundle {
                def: b.def,
                params: named(&b.params, to),
                members: named(&b.members, to),
                fields: named(&b.fields, to),
            })),
            Value::Object(path) => to.object(path),
            Value::Fact(path, fact) => to.fact(path, fact),
            Value::Query(q) => Value::Query(Arc::new(q.map_refs(to))),
            Value::Kernel(k) => Value::Kernel(Arc::new(k.map_refs(to))),
        }
    }
}

impl KernelCall {
    pub fn map_refs(&self, to: &mut dyn Refs) -> KernelCall {
        KernelCall {
            args: named(&self.args, to),
            ..self.clone()
        }
    }

    /// As [`Sym::cells`], of the arguments.
    pub fn cells(&self, f: &mut dyn FnMut(CellRef, bool, bool)) {
        self.args.iter().for_each(|(_, v)| v.cells(f));
    }
}

impl Value {
    /// As [`Sym::cells`], of every quantity that a call of the kernel can read.
    pub fn cells(&self, f: &mut dyn FnMut(CellRef, bool, bool)) {
        match self.plain() {
            Value::Sym(s) => s.cells(f),
            Value::Cond(c) => c.cells(f),
            Value::Kernel(k) => k.cells(f),
            Value::Some(v) => v.cells(f),
            Value::Tuple(items) | Value::List(items) => items.iter().for_each(|v| v.cells(f)),
            Value::Map(entries) => entries.iter().for_each(|(_, v)| v.cells(f)),
            Value::Struct(s) => s.fields.iter().for_each(|(_, v)| v.cells(f)),
            _ => {}
        }
    }
}
fn named(items: &[(Arc<str>, Value)], to: &mut dyn Refs) -> Vec<(Arc<str>, Value)> {
    items
        .iter()
        .map(|(n, v)| (Arc::clone(n), v.map_refs(to)))
        .collect()
}

/// Where the references of a value go when it moves to another instance.
pub trait Refs {
    fn instance(&mut self, child: u32) -> Value;
    fn point(&mut self, point: PointRef) -> Value;
    fn cell(&mut self, cell: CellRef, known: Option<&Arc<Quantity>>) -> Sym;
    fn object(&mut self, path: &Path) -> Value;
    fn fact(&mut self, path: &Path, fact: &Arc<Struct>) -> Value;
}

impl Struct {
    pub fn map_refs(&self, to: &mut dyn Refs) -> Struct {
        Struct {
            def: self.def,
            fields: named(&self.fields, to),
            site: self.site.clone(),
            call: self.call.as_ref().map(|c| {
                Arc::new(FactCall {
                    def: c.def,
                    args: named(&c.args, to),
                })
            }),
        }
    }
}

impl ModuleValue {
    pub fn map_refs(&self, to: &mut dyn Refs) -> ModuleValue {
        ModuleValue {
            def: self.def,
            args: named(&self.args, to),
        }
    }
}
impl Callable {
    pub fn map_refs(&self, to: &mut dyn Refs) -> Callable {
        match self {
            Callable::Lambda { code, env } => Callable::Lambda {
                code: *code,
                env: env.iter().map(|(l, v)| (*l, v.map_refs(to))).collect(),
            },
            f => f.clone(),
        }
    }
}

impl Query {
    pub fn map_refs(&self, to: &mut dyn Refs) -> Query {
        let two =
            |a: &Query, b: &Query, to: &mut dyn Refs| (Arc::new(a.map_refs(to)), Arc::new(b.map_refs(to)));
        match self {
            Query::Domain(_) | Query::Module(_) => self.clone(),
            Query::Of(domain, v) => Query::Of(*domain, v.map_refs(to)),
            Query::System(v) => Query::System(v.map_refs(to)),
            Query::Items(items) => Query::Items(items.iter().map(|v| v.map_refs(to)).collect()),
            Query::Where(q, f) => Query::Where(Arc::new(q.map_refs(to)), f.map_refs(to)),
            Query::Union(a, b) => {
                let (a, b) = two(a, b, to);
                Query::Union(a, b)
            }
            Query::Minus(a, b) => {
                let (a, b) = two(a, b, to);
                Query::Minus(a, b)
            }
            Query::Common(a, b) => {
                let (a, b) = two(a, b, to);
                Query::Common(a, b)
            }
        }
    }
}
