//! Code over a finished design: the body of a `check` (spec section 11.1).
//!
//! Nothing narrows any more, so everything the design knows is read at once: a field is its settled set, a query the
//! list of its elements, `is` an answer. What a check looks at stands beside its evaluation as a guest, an instance as a
//! child and a net or pin as a point, whichever instance it belongs to; so all of them are named in one scope.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use zap_base::diag::Span;
use zap_base::num::Nm;
use zap_base::units::Dim;
use zap_geom::board::measure::Spot;
use zap_model::ApartSpec;
use zap_syntax::ast::{Expr, ExprId, ExprKind, FieldRole, StmtKind};

use super::super::super::facts::assembly::Assembly;
use super::super::super::program::{DefId, Space};
use super::super::super::ty::Ty;
use super::super::design::{Design, View};
use super::super::facts::Fact;
use super::super::fragment::PointRole;
use super::super::geometry::metres;
use super::super::path::{Key, Path};
use super::super::quantity::Quantity;
use super::super::select::{Element, Selection};
use super::super::sym::{self, Cells};
use super::super::value::{
    Callable, CellRef, Cond, Domain, Loc, MeaningRef, PointRef, Query, Refs, Struct, Sym, Test, Value,
};
use super::Eval;
use super::board::Board;

/// What a check gets for a parameter.
pub(in super::super::super) enum Given<'g> {
    Value(Value),
    /// Its parts are guests of the evaluation, so it becomes a value in it.
    Assembly(&'g Assembly),
}
/// Stands for the call that makes a guest: it was made long ago.
static MADE: Expr = Expr {
    id: ExprId(u32::MAX),
    span: Span::DETACHED,
    kind: ExprKind::Error,
};

/// One bound of a `require` or `provide`, at one of its points.
#[derive(Debug)]
struct Stated {
    point: Element,
    path: Path,
    net: usize,
    field: Arc<str>,
    set: Value,
    level: Value,
    because: Value,
    fact: Element,
    provides: bool,
}

/// A call of a function with parts, nets and pins alone. The design does not change under a check, so its answer
/// does not either: the rules ask the same of two parts on every net between them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Answer(DefId, Vec<Value>);

impl Answer {
    pub(super) fn of(def: DefId, args: &[(Arc<str>, Value)]) -> Option<Answer> {
        let is_element = |v: &Value| matches!(v, Value::Instance(_) | Value::Point(_));
        let args = args.iter().map(|(_, v)| is_element(v).then(|| v.clone()));
        Some(Answer(def, args.collect::<Option<Vec<Value>>>()?))
    }
}
pub(in super::super) struct Finished<'w, 'a> {
    selection: &'w Selection<'w, 'a>,
    values: BTreeMap<Element, Value>,
    /// The instance behind each child.
    kids: Vec<usize>,
    /// By position in [`Design::instances`]: the instance and those around it are fitted.
    fitted: Vec<bool>,
    /// The net or pin behind each point.
    points: Vec<Element>,
    /// Facts that were handed out. One is known again by its allocation: a value has no other trace of its statement.
    facts: BTreeMap<usize, (Arc<Struct>, Element)>,
    /// The dimension of quantities that were handed out, by their allocation, which is kept.
    dims: BTreeMap<usize, (Arc<Quantity>, Dim)>,
    stated: Option<Arc<[Stated]>>,
    /// The positions in `stated` by the net, for what is asked of every net.
    stated_at: Option<Arc<BTreeMap<usize, Vec<usize>>>>,
    /// The purposes by the system nets they name.
    purposes: Option<Rc<BTreeMap<usize, Vec<Element>>>>,
    /// The nets of a part by a meaning of its ports.
    carrying: BTreeMap<(Element, MeaningRef), Rc<[usize]>>,
    pub(super) answers: HashMap<Answer, Value>,
    /// What the check has found, with the statement that says so.
    found: Vec<(Arc<Struct>, Loc)>,
    /// The constructed board, for a rule about it.
    pub(super) board: Option<Rc<Board<'w>>>,
    /// The places on the board that were handed out, by their allocation as facts are.
    pub(super) places: Vec<(Arc<Struct>, Spot)>,
    /// The distances the check handed to the board.
    pub(super) apart: Vec<ApartSpec>,
}

impl<'w, 'a> Finished<'w, 'a> {
    pub fn new(selection: &'w Selection<'w, 'a>) -> Finished<'w, 'a> {
        Finished {
            selection,
            values: BTreeMap::new(),
            kids: Vec::new(),
            fitted: fitted(selection.design()),
            points: Vec::new(),
            facts: BTreeMap::new(),
            dims: BTreeMap::new(),
            stated: None,
            stated_at: None,
            purposes: None,
            carrying: BTreeMap::new(),
            answers: HashMap::new(),
            found: Vec::new(),
            board: None,
            places: Vec::new(),
            apart: Vec::new(),
        }
    }

    pub(super) fn design(&self) -> &'w Design {
        self.selection.design()
    }

    pub(super) fn selection(&self) -> &'w Selection<'w, 'a> {
        self.selection
    }

    /// What a point stands for: a guest itself, or the port of a child.
    fn point(&self, point: PointRef) -> Option<Element> {
        match point {
            PointRef::Own(i) => self.points.get(i as usize).copied(),
            PointRef::Child(child, i) => {
                let at = *self.kids.get(child as usize)?;
                let role = self
                    .design()
                    .instances
                    .get(at)?
                    .fragment
                    .points
                    .get(i as usize)?
                    .role;
                if role == PointRole::Port {
                    return Some(Element::Port(at, i));
                }
                self.design().net(at, PointRef::Own(i)).map(Element::Net)
            }
        }
    }

    fn net(&self, point: PointRef) -> Option<usize> {
        self.selection.net(self.point(point)?)
    }
}

impl Cells for Finished<'_, '_> {
    fn get(&self, cell: CellRef) -> Quantity {
        let design = self.design();
        let var = match cell {
            CellRef::Own(_) => None,
            CellRef::Child(child, i) => {
                let at = self.kids.get(child as usize).copied();
                at.and_then(|at| design.var(at, CellRef::Own(i)))
            }
            CellRef::Net(point, field) => self.net(point).and_then(|net| design.net_var(net, field)),
        };
        var.map_or(Quantity::ENTIRE, |var| design.value(var))
    }

    fn frozen(&self, cell: CellRef) -> Option<Quantity> {
        Some(self.get(cell))
    }
}

/// The references of the instance `at` as guests.
struct Here<'e, 'a, 'w> {
    eval: &'e mut Eval<'a, 'w>,
    at: usize,
}

impl Refs for Here<'_, '_, '_> {
    fn instance(&mut self, child: u32) -> Value {
        let design = self.eval.finished.as_ref().map(Finished::design);
        let at = design.and_then(|d| d.instances.get(self.at)?.children.get(child as usize).copied());
        at.map_or(Value::Error, |at| self.eval.guest(Element::Instance(at)))
    }

    fn point(&mut self, point: PointRef) -> Value {
        let design = self.eval.finished.as_ref().map(Finished::design);
        let Some((at, i)) = design.and_then(|d| d.point(self.at, point)) else {
            return Value::Error;
        };
        match self.eval.guest(Element::Instance(at)) {
            Value::Instance(child) => Value::Point(PointRef::Child(child, i)),
            _ => Value::Error,
        }
    }

    fn cell(&mut self, cell: CellRef, _: Option<&Arc<Quantity>>) -> Sym {
        let design = self.eval.finished.as_ref().map(Finished::design);
        Sym::Const(design.map_or(Quantity::ENTIRE, |d| d.field(self.at, cell)))
    }

    fn object(&mut self, path: &Path) -> Value {
        let of = self.eval.finished.as_ref();
        let of = of.and_then(|f| Some(f.design().instances.get(self.at)?.path.join(path)));
        of.map_or(Value::Error, |path| self.eval.object(&path))
    }

    fn fact(&mut self, path: &Path, fact: &Arc<Struct>) -> Value {
        let of = Arc::new(fact.map_refs(self));
        Value::Fact(path.clone(), of)
    }
}

/// Which instances are fitted (spec section 10.2): one that is not takes everything in it along.
fn fitted(design: &Design) -> Vec<bool> {
    let mut out = vec![true; design.instances.len()];
    for (at, of) in design.instances.iter().enumerate() {
        // A parent stands before its children.
        let around = out.get(at).copied().unwrap_or(true);
        for (child, made) in of.children.iter().zip(&of.fragment.children) {
            if let Some(fitted) = out.get_mut(*child) {
                *fitted = around && made.fitted;
            }
        }
    }
    out
}
/// A condition nothing decides.
fn undecided() -> Value {
    let any = || Arc::new(Sym::Const(Quantity::ENTIRE));
    Value::Cond(Arc::new(Cond::Test(Test::Eq, any(), any())))
}

impl<'a, 'w> Eval<'a, 'w> {
    /// Runs the body of the check `def` with the defaults of its parameters over the design of `selection`; `given`
    /// replaces defaults by name. The findings of the evaluation itself are in the fragment. A rule about the constructed
    /// board gets it as `board`.
    pub(in super::super::super) fn run_check(
        selection: &'w Selection<'w, 'a>,
        def: DefId,
        given: &[(&str, Given<'_>)],
        board: Option<Rc<Board<'w>>>,
    ) -> Option<Eval<'a, 'w>> {
        let w = selection.world();
        let (module, sig) = (w.module(def)?, w.signatures.modules.get(&def)?);
        let file = w.program.def(def).file;
        let mut eval = Eval::new(w, file, Some(def));
        eval.finished = Some(Finished {
            board,
            ..Finished::new(selection)
        });
        eval.body.code = true;
        for param in &sig.params {
            let given = given.iter().find(|(name, _)| param.is(name));
            let value = match (given, param.default) {
                (Some((_, Given::Value(value))), _) => value.clone(),
                (Some((_, Given::Assembly(assembly))), _) => assembly.value(w, &mut eval),
                (None, Some(default)) => eval.default_value(file, def, default, &param.ty),
                (None, None) => return None,
            };
            eval.locals.insert(param.span, value);
        }
        eval.run_effects(module.body.stmts());
        Some(eval)
    }

    // ---- guests --------------------------------------------------------------------------------------------------------------

    /// An element of the design as a value.
    pub(in super::super::super) fn guest(&mut self, element: Element) -> Value {
        let Some(finished) = &self.finished else {
            return Value::Error;
        };
        if let Some(value) = finished.values.get(&element) {
            return value.clone();
        }
        let design = finished.design();
        let value = match element {
            Element::Instance(at) => {
                let Some(of) = design.instances.get(at) else {
                    return Value::Error;
                };
                let fitted = finished.fitted.get(at).copied().unwrap_or(true);
                let value = self.beside(of.path.clone(), &MADE, &of.fragment, fitted);
                if let Some(finished) = &mut self.finished {
                    finished.kids.push(at);
                }
                value
            }
            Element::Net(net) => {
                let Some(net) = design.nets.get(net) else {
                    return Value::Error;
                };
                self.point_guest(element, net.name.clone(), net.kind, net.loc)
            }
            Element::Port(at, i) => {
                let of = design.instances.get(at);
                let Some((of, point)) = of.and_then(|of| Some((of, of.fragment.points.get(i as usize)?)))
                else {
                    return Value::Error;
                };
                self.point_guest(element, of.path.join(&point.path), point.kind, point.loc)
            }
            Element::Fact(at, i) => {
                let of = design.instances.get(at);
                let Some(fact) = of.and_then(|of| of.fragment.facts.iter().nth(i as usize)) else {
                    return Value::Error;
                };
                let fact = Arc::new(fact.value.map_refs(&mut Here { eval: self, at }));
                if let Some(finished) = &mut self.finished {
                    let key = Arc::as_ptr(&fact) as usize;
                    finished.facts.insert(key, (Arc::clone(&fact), element));
                }
                Value::Struct(fact)
            }
        };
        if let Some(finished) = &mut self.finished {
            finished.values.insert(element, value.clone());
        }
        value
    }

    fn point_guest(&mut self, element: Element, path: Path, kind: DefId, loc: Loc) -> Value {
        let value = self.point_beside(path, kind, loc);
        if let Some(finished) = &mut self.finished {
            finished.points.push(element);
        }
        value
    }

    /// What stands at a path of the design.
    fn object(&mut self, path: &Path) -> Value {
        let Some(finished) = &self.finished else {
            return Value::Error;
        };
        let design = finished.design();
        let found = design.instance(path).map(Element::Instance).or_else(|| {
            let net = design.nets.iter().position(|n| n.name == *path);
            net.map(Element::Net)
        });
        let found = found.or_else(|| {
            // A port, or a net inside an instance that goes by another name outside.
            design.instances.iter().enumerate().rev().find_map(|(at, of)| {
                let inside = path.below(&of.path)?;
                let i = of.fragment.points.iter().position(|p| p.path == inside)?;
                let i = u32::try_from(i).ok()?;
                match of.fragment.points.get(i as usize)?.role {
                    PointRole::Port => Some(Element::Port(at, i)),
                    _ => design.net(at, PointRef::Own(i)).map(Element::Net),
                }
            })
        });
        found.map_or_else(|| Value::Object(path.clone()), |e| self.guest(e))
    }

    /// The elements a value names, in the order it names them; those of a query in path order.
    pub(in super::super::super) fn elements_of(&mut self, value: &Value) -> Vec<Element> {
        let Some(finished) = &self.finished else {
            return Vec::new();
        };
        match value.plain() {
            Value::Instance(child) => {
                let at = finished.kids.get(*child as usize);
                at.map(|at| Element::Instance(*at)).into_iter().collect()
            }
            Value::Point(point) => finished.point(*point).into_iter().collect(),
            Value::Struct(s) | Value::Fact(_, s) => {
                let of = finished.facts.get(&(Arc::as_ptr(s) as usize));
                of.map(|(_, e)| *e).into_iter().collect()
            }
            Value::Bundle(b) => b.members.iter().flat_map(|(_, v)| self.elements_of(v)).collect(),
            Value::Some(v) => self.elements_of(v),
            Value::List(items) | Value::Tuple(items) => {
                items.iter().flat_map(|v| self.elements_of(v)).collect()
            }
            Value::Map(entries) => entries.iter().flat_map(|(_, v)| self.elements_of(v)).collect(),
            Value::Query(_) | Value::Module(_) => {
                let query = self.query(value);
                query.and_then(|q| self.select_now(&q)).unwrap_or_default()
            }
            _ => Vec::new(),
        }
    }

    // ---- queries -------------------------------------------------------------------------------------------------------------

    /// The elements of a query over the finished design in path order; `None` for what no phase knows.
    fn select_now(&mut self, query: &Query) -> Option<Vec<Element>> {
        let found = self.select_set(query)?;
        let design = self.finished.as_ref()?.design();
        let mut found: Vec<Element> = found.into_iter().collect();
        found.sort_by_cached_key(|e| (design.path(*e), *e));
        Some(found)
    }

    fn select_set(&mut self, query: &Query) -> Option<BTreeSet<Element>> {
        let selection = self.finished.as_ref()?.selection;
        let all = |s: &mut Self, items: &[Value]| -> BTreeSet<Element> {
            items.iter().flat_map(|v| s.elements_of(v)).collect()
        };
        Some(match query {
            Query::Domain(domain) => selection.domain(*domain, 0)?,
            Query::Module(def) => {
                let instances = selection.domain(Domain::Instances, 0)?;
                let is = |e: &Element| matches!(e, Element::Instance(at) if selection.derives(*at, *def));
                instances.into_iter().filter(is).collect()
            }
            Query::Of(domain, of) => {
                let mut out = BTreeSet::new();
                for element in self.elements_of(of) {
                    out.extend(selection.of(*domain, element)?);
                }
                out
            }
            Query::System(of) => {
                let nets: Vec<usize> = self
                    .elements_of(of)
                    .into_iter()
                    .filter_map(|e| selection.net(e))
                    .collect();
                nets.into_iter()
                    .flat_map(|net| selection.system(net))
                    .map(Element::Net)
                    .collect()
            }
            Query::Items(items) => all(self, items),
            Query::Where(of, condition) => {
                let mut out = BTreeSet::new();
                for element in self.select_set(of)? {
                    if !self.step(Span::DETACHED) {
                        return None;
                    }
                    if self.is_selected(condition, element) {
                        out.insert(element);
                    }
                }
                out
            }
            Query::Union(a, b) => &self.select_set(a)? | &self.select_set(b)?,
            Query::Minus(a, b) | Query::Common(a, b) => {
                let (mut a, mut b) = (self.select_set(a)?, self.select_set(b)?);
                // A pin beside nets stands for the net it is on.
                let is_net = |e: &Element| matches!(e, Element::Net(_));
                if a.iter().any(is_net) || b.iter().any(is_net) {
                    let on = |e: Element| selection.net(e).map_or(e, Element::Net);
                    a = a.into_iter().map(on).collect();
                    b = b.into_iter().map(on).collect();
                }
                if matches!(query, Query::Minus(..)) {
                    &a - &b
                } else {
                    &a & &b
                }
            }
        })
    }

    fn is_selected(&mut self, condition: &Callable, element: Element) -> bool {
        let subject = self.guest(element);
        let held = self.apply(condition, &[subject], Span::DETACHED);
        self.cond(&held).and_then(|c| c.known()) == Some(true)
    }

    /// What a loop or a method goes over; `None` where the design is not finished or the value is no collection.
    pub(super) fn listed(&mut self, over: &Value) -> Option<Vec<Value>> {
        self.finished.as_ref()?;
        if let Some(items) = over.elements() {
            return Some(items.into_iter().map(|(_, v)| v).collect());
        }
        if !matches!(over.plain(), Value::Query(_) | Value::Module(_)) {
            return None;
        }
        let query = self.query(over)?;
        let found = self.select_now(&query)?;
        Some(found.into_iter().map(|e| self.guest(e)).collect())
    }

    // ---- reading -------------------------------------------------------------------------------------------------------------

    /// A value with every field in it as the set it settled to.
    pub(super) fn settled(&self, value: Value) -> Value {
        let Some(finished) = &self.finished else {
            return value;
        };
        match &value {
            Value::Sym(s) if s.later().is_none() && !s.has_query() => s.eval(finished).into(),
            Value::Cond(c) if c.later().is_none() && !c.has_query() => {
                c.eval(finished).map_or_else(undecided, Value::Bool)
            }
            Value::Noted(noted) => self.settled(noted.value.clone()),
            Value::Some(v) => Value::Some(Arc::new(self.settled((**v).clone()))),
            Value::List(items) => Value::List(items.iter().map(|v| self.settled(v.clone())).collect()),
            _ => value,
        }
    }

    /// A member that only a finished design has.
    pub(super) fn finished_member(&mut self, base: &Value, name: &str) -> Option<Value> {
        self.finished.as_ref()?;
        match base.plain() {
            Value::Point(point) => match name {
                "name" => self.point_path(*point).map(|p| Value::text(p.to_string())),
                "fields" => {
                    let sig = self.w.signatures.interfaces.get(&self.kind_of(*point)?)?;
                    let names = sig.fields.iter().map(|f| Value::text(f.name.as_str()));
                    Some(Value::List(names.collect()))
                }
                _ => None,
            },
            Value::Query(_) | Value::Module(_) => {
                let items = Value::List(self.listed(base)?.into());
                Some(self.member(&items, name, Span::DETACHED))
            }
            _ => None,
        }
    }

    /// `is` over what the design states. A pin that a query found is asked itself; every other point stands for its net.
    pub(super) fn meant(&mut self, subject: &Value, meanings: &[MeaningRef]) -> Option<Value> {
        let selection = self.finished.as_ref()?.selection;
        let itself = matches!(subject.plain(), Value::Point(PointRef::Own(_)));
        let mut out = Some(true);
        for element in self.elements_of(subject) {
            let element = match selection.net(element) {
                Some(net) if !itself => Element::Net(net),
                _ => element,
            };
            for meaning in meanings {
                out = sym::kleene_and(out, selection.has(element, meaning));
            }
        }
        Some(out.map_or_else(undecided, Value::Bool))
    }

    /// Whether two points are the same: two pins that queries found are compared as pins, others by their nets.
    pub(super) fn same_point(&self, a: &Value, b: &Value) -> Option<bool> {
        let finished = self.finished.as_ref()?;
        let (Value::Point(a), Value::Point(b)) = (a.plain(), b.plain()) else {
            return None;
        };
        if let (PointRef::Own(_), PointRef::Own(_)) = (a, b)
            && let (Some(a @ Element::Port(..)), Some(b @ Element::Port(..))) =
                (finished.point(*a), finished.point(*b))
        {
            return Some(a == b);
        }
        Some(finished.net(*a)? == finished.net(*b)?)
    }

    // ---- text ----------------------------------------------------------------------------------------------------------------

    /// A value inside a text: objects by their path, quantities with their unit where it is known.
    pub(in super::super::super) fn display(&self, value: &Value, dim: Option<Dim>) -> Option<String> {
        let finished = self.finished.as_ref()?;
        Some(match value.plain() {
            Value::Str(s) | Value::Date(s) => s.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Int(i) => i.to_string(),
            Value::Quantity(q) => {
                let known = finished.dims.get(&(Arc::as_ptr(q) as usize)).map(|(_, d)| *d);
                match known.or(dim) {
                    Some(dim) => {
                        let parts = q.parts().iter().copied();
                        zap_model::field::ValueSet::quantity_parts(dim, parts).to_string()
                    }
                    None => q.to_string(),
                }
            }
            Value::Variant { def, index, .. } => self.w.variant(*def, *index)?.to_owned(),
            Value::Meaning(m, _) => {
                let mut text = self.w.name(m.def).to_owned();
                for member in &m.members {
                    text.push('.');
                    text.push_str(member);
                }
                text
            }
            Value::Some(v) => self.display(v, dim)?,
            Value::List(items) => {
                let items: Option<Vec<String>> = items.iter().map(|v| self.display(v, dim)).collect();
                items?.join(", ")
            }
            v => self.value_path(v)?.to_string(),
        })
    }

    /// The arguments of a text as strings, so that it needs no scope later.
    pub(super) fn text_args(&self, args: &Value) -> Value {
        match args.plain() {
            Value::Map(entries) => {
                let entries = entries.iter().map(|(k, v)| {
                    let text = self.display(v, None);
                    (k.clone(), text.map_or_else(|| v.clone(), Value::text))
                });
                Value::Map(entries.collect())
            }
            v => v.clone(),
        }
    }

    /// The nets that `part` has ports with `meaning` on, in the order of the ports. A rule about signals asks for the
    /// rails of the same parts on every net.
    fn nets_with(&mut self, part: Element, meaning: &MeaningRef) -> Option<Rc<[usize]>> {
        let finished = self.finished.as_mut()?;
        let key = (part, meaning.clone());
        if let Some(nets) = finished.carrying.get(&key) {
            return Some(Rc::clone(nets));
        }
        let selection = finished.selection;
        let mut seen = BTreeSet::new();
        let ports = selection.of(Domain::Ports, part)?.into_iter();
        let nets = ports
            .filter(|p| selection.has(*p, meaning) == Some(true))
            .filter_map(|p| selection.net(p))
            .filter(|net| seen.insert(*net));
        let nets: Rc<[usize]> = nets.collect();
        finished.carrying.insert(key, Rc::clone(&nets));
        Some(nets)
    }
    // ---- functions of std::check ------------------------------------------------------------------------------------------------

    /// The answer of a function of `std::check` that asks the design; `None` for every other function.
    pub(super) fn ask_design(&mut self, def: DefId, args: &[(Arc<str>, Value)], at: Span) -> Option<Value> {
        let selection = self.finished.as_ref()?.selection;
        let name = self.w.name(def);
        if !self.w.is_kernel(def, name) || !self.w.is_std(def, "check", name) {
            return None;
        }
        let arg = |i: usize| args.get(i).map(|(_, v)| v.clone()).unwrap_or(Value::Error);
        let net_of = |s: &mut Self, v: &Value| s.elements_of(v).into_iter().find_map(|e| selection.net(e));
        let design = selection.design();
        Some(match name {
            "provided" | "drawn" => {
                let (net, field) = (net_of(self, &arg(0))?, arg(1));
                let Value::Str(field) = field.plain() else {
                    return None;
                };
                self.total_of(def, net, field, name == "provided")
            }
            // Only rules that found something ask, so a clean design does not pay for the search.
            "stated_at" => {
                let (net, field) = (net_of(self, &arg(0))?, arg(1));
                let Value::Str(field) = field.plain() else {
                    return None;
                };
                let index = self.field_index(net, field)?;
                let places = design.statements_of(design.net_var(net, index)?);
                let number = |n: usize| Value::Int(i64::try_from(n).unwrap_or(i64::MAX));
                // No element of a design is a relation: `facts::rules` reads the pair where a label has it for a subject.
                let place = |(at, i)| Value::Tuple([number(at), number(i)].into());
                Value::List(places.into_iter().map(place).collect())
            }
            "requirements" => {
                let (net, field) = (net_of(self, &arg(0))?, arg(1));
                let Value::Str(field) = field.plain() else {
                    return None;
                };
                let of = self.beside_def(def, "RequirementOf")?;
                let stated = self.stated();
                let mine = stated
                    .iter()
                    .filter(|s| !s.provides && s.net == net && s.field == *field);
                Value::List(mine.map(|s| self.stated_value(of, s)).collect())
            }
            "required" => {
                let field = arg(0);
                let Value::Str(field) = field.plain() else {
                    return None;
                };
                let of = self.beside_def(def, "RequirementOf")?;
                let stated = self.stated();
                // Every pin on a bus may say so again.
                let mut seen: BTreeMap<usize, Vec<&Value>> = BTreeMap::new();
                let mut out = Vec::new();
                for s in stated.iter().filter(|s| !s.provides && s.field == *field) {
                    let known = seen.entry(s.net).or_default();
                    if !known.contains(&&s.set) {
                        known.push(&s.set);
                        out.push(self.stated_value(of, s));
                    }
                }
                Value::List(out.into())
            }
            "adds_up" => {
                let (net, field) = (net_of(self, &arg(0))?, arg(1));
                let Value::Str(field) = field.plain() else {
                    return None;
                };
                Value::Bool(self.role(net, field) == Some(FieldRole::Through))
            }
            "is_potential" => {
                let (net, field) = (net_of(self, &arg(0))?, arg(1));
                let Value::Str(field) = field.plain() else {
                    return None;
                };
                Value::Bool(self.role(net, field) == Some(FieldRole::Across))
            }
            "pairs_of" => {
                let (a, b) = (self.listed(&arg(0))?, self.listed(&arg(1))?);
                let mut seen = BTreeSet::new();
                let mut out = Vec::new();
                for x in &a {
                    for y in &b {
                        if !self.step(at) {
                            return Some(Value::Error);
                        }
                        let (i, j) = (self.elements_of(x), self.elements_of(y));
                        if i != j && seen.insert(if i < j { (i, j) } else { (j, i) }) {
                            out.push(Value::Tuple([x.clone(), y.clone()].into()));
                        }
                    }
                }
                Value::List(out.into())
            }
            "net_of" => net_of(self, &arg(0)).map_or(Value::None, |net| self.guest(Element::Net(net))),
            "parts_of" => {
                let mut parts = Vec::new();
                for element in self.elements_of(&arg(0)) {
                    if let Element::Port(part, _) = element
                        && !parts.contains(&part)
                    {
                        parts.push(part);
                    }
                }
                Value::List(
                    parts
                        .into_iter()
                        .map(|p| self.guest(Element::Instance(p)))
                        .collect(),
                )
            }
            "made_from" => {
                let of = self.query(&arg(1))?;
                let part = self.elements_of(&arg(0)).first().copied();
                Value::Bool(match (part, &of) {
                    (Some(Element::Instance(at)), Query::Module(def)) => selection.derives(at, *def),
                    (Some(part), of) => self.select_set(of)?.contains(&part),
                    (None, _) => false,
                })
            }
            "first_on_each" => {
                let (parts, meaning) = (self.elements_of(&arg(0)), arg(1));
                let Value::Meaning(meaning, _) = meaning.plain() else {
                    return Some(Value::Error);
                };
                let mut seen = BTreeSet::new();
                let mut out = Vec::new();
                for part in parts {
                    let nets = self.nets_with(part, meaning)?;
                    let nets = nets.iter().filter_map(|net| selection.system_class(*net));
                    if seen.insert(nets.collect::<BTreeSet<usize>>()) {
                        out.push(self.guest(part));
                    }
                }
                Value::List(out.into())
            }
            "nets_with" => {
                let meaning = arg(1);
                let Value::Meaning(meaning, _) = meaning.plain() else {
                    return Some(Value::Error);
                };
                let part = self.elements_of(&arg(0)).first().copied()?;
                let nets = self.nets_with(part, meaning)?;
                let nets = nets.iter().map(|net| self.guest(Element::Net(*net)));
                Value::List(nets.collect())
            }
            "demands" => self.demands(def),
            "purposes_on" => {
                let net = net_of(self, &arg(0))?;
                let here = selection
                    .system_class(net)
                    .and_then(|c| self.purposes().get(&c).cloned());
                Value::List(here.into_iter().flatten().map(|p| self.guest(p)).collect())
            }
            "pins_on" => {
                let net = net_of(self, &arg(0))?;
                let mut pins: Vec<Element> = Vec::new();
                for net in selection.system(net) {
                    pins.extend(selection.of(Domain::Pins, Element::Net(net))?);
                }
                pins.sort_by_cached_key(|e| (design.path(*e), *e));
                Value::List(pins.into_iter().map(|p| self.guest(p)).collect())
            }
            "same_system" => {
                let (a, b) = (net_of(self, &arg(0))?, net_of(self, &arg(1))?);
                Value::Bool(selection.system_class(a) == selection.system_class(b))
            }
            "same_board" => {
                let (a, b) = (net_of(self, &arg(0))?, net_of(self, &arg(1))?);
                Value::Bool(self.is_same_board(design, a, b))
            }
            "leads" => {
                let net = net_of(self, &arg(0))?;
                Value::Bool(selection.system(net).first() == Some(&net))
            }
            "is_outside" => {
                let net = net_of(self, &arg(0))?;
                Value::Bool(self.is_outside(net))
            }
            "joined_by" => {
                let nets: Vec<usize> = self
                    .elements_of(&arg(0))
                    .into_iter()
                    .filter_map(|e| selection.net(e))
                    .collect();
                let parts = self.elements_of(&arg(1));
                self.joined(&nets, &parts)
            }
            "means" => {
                let (Value::Meaning(a, _), Value::Meaning(b, _)) =
                    (arg(0).plain().clone(), arg(1).plain().clone())
                else {
                    return Some(Value::Bool(false));
                };
                Value::Bool(a == b)
            }
            "has_meaning" => {
                let (subject, meaning) = (arg(0), arg(1));
                let Value::Meaning(meaning, _) = meaning.plain() else {
                    return Some(Value::Error);
                };
                let net = net_of(self, &subject).map(Element::Net);
                let of = net.or_else(|| self.elements_of(&subject).first().copied());
                let has = of.and_then(|e| selection.has(e, meaning));
                has.map_or_else(undecided, Value::Bool)
            }
            "purpose_call" => {
                let part = self.elements_of(&arg(0)).first().copied();
                let net = net_of(self, &arg(2))?;
                let Some(Element::Instance(part)) = part else {
                    return Some(Value::None);
                };
                let call = self
                    .display(&arg(1), None)
                    .and_then(|by| purpose_call(design, part, &by, net));
                call.map_or(Value::None, |text| Value::Some(Arc::new(Value::text(text))))
            }
            "arguments" => match arg(0).plain() {
                Value::Meaning(_, args) => {
                    let points = args.iter().map(|(_, v)| v.clone());
                    Value::List(points.filter(|v| matches!(v.plain(), Value::Point(_))).collect())
                }
                _ => Value::Error,
            },
            "keep_apart" | "potentials" => return self.ask_spacing(def, args, at),
            _ => return self.ask_board(def, args, at),
        })
    }

    /// The obligations in force by net and by what they ask for.
    fn demands(&mut self, beside: DefId) -> Value {
        let (Some(selection), Some(demand)) = (
            self.finished.as_ref().map(|f| f.selection),
            self.beside_def(beside, "Demand"),
        ) else {
            return Value::Error;
        };
        let design = selection.design();
        let def = self.w.program.std_def("design", Space::Value, "Obligation");
        // A net has few meanings that ask for something, so a list of them is enough.
        let mut by_net: BTreeMap<usize, Vec<(Value, Vec<Value>)>> = BTreeMap::new();
        for (at, of) in design.instances.iter().enumerate() {
            for (i, fact) in of.fragment.facts.iter().enumerate() {
                let Ok(i) = u32::try_from(i) else { continue };
                if Some(fact.value.def) != def || !design.settled.applies(at, fact.guard) {
                    continue;
                }
                let value = self.guest(Element::Fact(at, i));
                let Value::Struct(stated) = &value else { continue };
                let (Some(subject), Some(by)) = (stated.field("subject"), stated.field("by")) else {
                    continue;
                };
                let net = self.elements_of(subject).first().and_then(|e| selection.net(*e));
                let (Some(net), Value::Meaning(asked, _)) = (net, by.plain()) else {
                    continue;
                };
                let known = by_net.entry(net).or_default();
                let same = known
                    .iter_mut()
                    .find(|(k, _)| matches!(k.plain(), Value::Meaning(k, _) if k == asked));
                match same {
                    Some((_, all)) => all.push(value.clone()),
                    None => known.push((by.clone(), vec![value.clone()])),
                }
            }
        }
        let mut out = Vec::new();
        for (net, asked) in by_net {
            for (by, stated) in asked {
                let fields = vec![
                    ("net".into(), self.guest(Element::Net(net))),
                    ("by".into(), by),
                    ("stated".into(), Value::List(stated.into())),
                ];
                out.push(plain_struct(demand, fields));
            }
        }
        Value::List(out.into())
    }

    /// The purposes in force by the system nets their meanings name.
    fn purposes(&mut self) -> Rc<BTreeMap<usize, Vec<Element>>> {
        let Some(finished) = &self.finished else {
            return Rc::default();
        };
        if let Some(known) = &finished.purposes {
            return Rc::clone(known);
        }
        let selection = finished.selection;
        let design = selection.design();
        let def = self.w.program.std_def("design", Space::Value, "Purpose");
        let mut out: BTreeMap<usize, Vec<Element>> = BTreeMap::new();
        for (at, of) in design.instances.iter().enumerate() {
            for (i, fact) in of.fragment.facts.iter().enumerate() {
                let Ok(i) = u32::try_from(i) else { continue };
                if Some(fact.value.def) != def || !design.settled.applies(at, fact.guard) {
                    continue;
                }
                let purpose = Element::Fact(at, i);
                let Value::Struct(stated) = self.guest(purpose) else {
                    continue;
                };
                let Some(Value::Meaning(_, args)) = stated.field("meaning").map(Value::plain) else {
                    continue;
                };
                let mut on = BTreeSet::new();
                for (_, arg) in args.iter() {
                    let nets = self.elements_of(arg).into_iter().filter_map(|e| selection.net(e));
                    on.extend(nets.filter_map(|n| selection.system_class(n)));
                }
                for class in on {
                    out.entry(class).or_default().push(purpose);
                }
            }
        }
        let out = Rc::new(out);
        if let Some(finished) = &mut self.finished {
            finished.purposes = Some(Rc::clone(&out));
        }
        out
    }

    fn beside_def(&self, def: DefId, name: &str) -> Option<DefId> {
        self.w.beside(def, Space::Value, name)
    }

    pub(super) fn is_across(&self, net: usize, field: &str) -> bool {
        self.role(net, field) == Some(FieldRole::Across)
    }

    fn role(&self, net: usize, field: &str) -> Option<FieldRole> {
        let kind = self.finished.as_ref()?.design().nets.get(net)?.kind;
        match &self.w.program.stmt(kind).kind {
            StmtKind::Connection(c) => c.fields.iter().find(|f| f.name.name == field).map(|f| f.role),
            _ => None,
        }
    }

    /// The boards of the panel that the root is; none where it is no panel. Each of them is cut out and stands alone.
    pub(super) fn panel_boards(&self, design: &Design) -> Vec<usize> {
        let kind = |i: usize| {
            let of = design.instances.get(i)?;
            Some(self.w.module(of.fragment.module)?.kind.name.as_str())
        };
        let root = design.instances.first().filter(|_| kind(0) == Some("panel"));
        let children = root.into_iter().flat_map(|root| root.children.iter().copied());
        children.filter(|i| kind(*i) == Some("board")).collect()
    }

    /// Whether two nets are on one board when a panel is broken apart.
    pub(super) fn is_same_board(&self, design: &Design, a: usize, b: usize) -> bool {
        let boards = self.panel_boards(design);
        // By the first point of each: a net of two boards is no net of either alone.
        let board = |net: usize| {
            let (at, _) = *design.nets.get(net)?.points.first()?;
            boards.iter().find(|i| design.subtree(**i).contains(&at))
        };
        match (board(a), board(b)) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        }
    }
    /// The groups in which parts and conductors join nets, each with its nets in the order given.
    fn joined(&mut self, nets: &[usize], parts: &[Element]) -> Value {
        let Some(design) = self.finished.as_ref().map(Finished::design) else {
            return Value::Error;
        };
        let place: BTreeMap<usize, usize> = nets.iter().enumerate().map(|(i, net)| (*net, i)).collect();
        let mut groups = super::super::union::Classes::new(nets.len());
        if let Some(selection) = self.finished.as_ref().map(|f| f.selection) {
            let mut first: BTreeMap<Option<usize>, usize> = BTreeMap::new();
            for (i, net) in nets.iter().enumerate() {
                let of = *first.entry(selection.system_class(*net)).or_insert(i);
                groups.join(of, i);
            }
        }
        for part in parts {
            let Element::Instance(at) = part else { continue };
            let points = design.instances.get(*at).map_or(0, |i| i.fragment.points.len());
            let on = (0..points).filter_map(|i| {
                let net = design.net(*at, PointRef::Own(u32::try_from(i).ok()?))?;
                place.get(&net).copied()
            });
            let on: Vec<usize> = on.collect();
            on.windows(2).for_each(|w| groups.join(w[0], w[1]));
        }
        let mut out: BTreeMap<usize, Vec<Value>> = BTreeMap::new();
        let mut first: BTreeMap<usize, usize> = BTreeMap::new();
        for (i, net) in nets.iter().enumerate() {
            let of = groups.find(i);
            let group = *first.entry(of).or_insert(i);
            let value = self.guest(Element::Net(*net));
            out.entry(group).or_default().push(value);
        }
        Value::List(out.into_values().map(|g| Value::List(g.into())).collect())
    }

    // ---- what pins require and provide -------------------------------------------------------------------------------------------

    /// Every bound of every `require` and `provide`, in path order of the points.
    fn stated(&mut self) -> Arc<[Stated]> {
        if let Some(stated) = self.finished.as_ref().and_then(|f| f.stated.clone()) {
            return stated;
        }
        let mut out = Vec::new();
        if let Some(selection) = self.finished.as_ref().map(|f| f.selection) {
            let design = selection.design();
            let std = |name: &str| self.w.program.std_def("electrical", Space::Value, name);
            let (require, provide) = (std("Requirement"), std("Provision"));
            for (at, of) in design.instances.iter().enumerate() {
                // What is not fitted requires and provides nothing.
                let fitted = self.finished.as_ref().and_then(|f| f.fitted.get(at)).copied();
                if fitted == Some(false) {
                    continue;
                }
                for (i, fact) in of.fragment.facts.iter().enumerate() {
                    let def = Some(fact.value.def);
                    if (def == require || def == provide)
                        && design.settled.applies(at, fact.guard)
                        && let Ok(i) = u32::try_from(i)
                    {
                        self.bounds_of(at, Element::Fact(at, i), fact, def == provide, &mut out);
                    }
                }
            }
        }
        out.sort_by(|a, b| (&a.path, a.fact).cmp(&(&b.path, b.fact)));
        let out: Arc<[Stated]> = out.into();
        if let Some(finished) = &mut self.finished {
            finished.stated = Some(Arc::clone(&out));
        }
        out
    }

    fn stated_at(&mut self) -> Arc<BTreeMap<usize, Vec<usize>>> {
        if let Some(places) = self.finished.as_ref().and_then(|f| f.stated_at.clone()) {
            return places;
        }
        let mut out: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (i, s) in self.stated().iter().enumerate() {
            out.entry(s.net).or_default().push(i);
        }
        let out = Arc::new(out);
        if let Some(finished) = &mut self.finished {
            finished.stated_at = Some(Arc::clone(&out));
        }
        out
    }

    fn bounds_of(&mut self, at: usize, element: Element, fact: &Fact, provides: bool, out: &mut Vec<Stated>) {
        let Some(selection) = self.finished.as_ref().map(|f| f.selection) else {
            return;
        };
        let design = selection.design();
        let field = |name| fact.value.field(name).cloned().unwrap_or(Value::None);
        let bounds = field("bounds").elements().unwrap_or_default();
        for point in selection.named(at, &field("at")) {
            let (Some(net), Some(path)) = (selection.net(point), design.path(point)) else {
                continue;
            };
            for (key, bound) in &bounds {
                let Key::Name(name) = key else { continue };
                let Some(set) = sym::sym(bound).filter(|s| s.later().is_none() && !s.has_query()) else {
                    continue;
                };
                let set = self.measured(net, name, set.eval(&View { design, at }));
                out.push(Stated {
                    point,
                    path: path.clone(),
                    net,
                    field: Arc::clone(name),
                    set,
                    level: field("level"),
                    because: field("because"),
                    fact: element,
                    provides,
                });
            }
        }
    }

    /// A set of a field of a net, which knows its unit from now on.
    fn measured(&mut self, net: usize, field: &str, set: Quantity) -> Value {
        let set = Arc::new(set);
        let kind = self
            .finished
            .as_ref()
            .and_then(|f| f.design().nets.get(net))
            .map(|n| n.kind);
        let sig = kind.and_then(|k| self.w.signatures.interfaces.get(&k));
        let ty = sig
            .and_then(|s| s.fields.iter().find(|f| f.name == field))
            .map(|f| &f.ty);
        if let Some(dim) = ty.and_then(|t| super::super::super::facts::dim_of_type(self.w, t))
            && let Some(finished) = &mut self.finished
        {
            finished
                .dims
                .insert(Arc::as_ptr(&set) as usize, (Arc::clone(&set), dim));
        }
        Value::Quantity(set)
    }

    /// Shows the unit of a quantity in texts.
    pub(super) fn knows_dim(&mut self, of: &Arc<Quantity>, dim: Dim) {
        if let Some(finished) = &mut self.finished {
            finished
                .dims
                .insert(Arc::as_ptr(of) as usize, (Arc::clone(of), dim));
        }
    }
    /// Remembers the unit of a quantity that a declaration types, for texts.
    pub(super) fn learn(&mut self, value: &Value, ty: &Ty) {
        let of = match value.plain() {
            Value::Some(inner) => return self.learn(inner, ty),
            Value::Quantity(of) => of,
            _ => return,
        };
        let Some(finished) = &self.finished else { return };
        if finished.dims.contains_key(&(Arc::as_ptr(of) as usize)) {
            return;
        }
        let dim = super::super::super::facts::dim_of_type(self.w, ty);
        if let Some(dim) = dim.filter(|d| *d != Dim::NONE) {
            self.knows_dim(of, dim);
        }
    }
    /// A length that shows its unit in texts.
    pub(super) fn length(&mut self, of: Nm) -> Value {
        let value = metres(of);
        if let (Value::Quantity(q), Some(finished)) = (&value, &mut self.finished) {
            let key = Arc::as_ptr(q) as usize;
            finished.dims.insert(key, (Arc::clone(q), Dim::LENGTH));
        }
        value
    }
    fn stated_value(&mut self, def: DefId, of: &Stated) -> Value {
        let point = self.guest(of.point);
        let fact = self.guest(of.fact);
        let mut fields = vec![("point".into(), point), ("set".into(), of.set.clone())];
        if !of.provides {
            fields.push(("level".into(), of.level.clone()));
        }
        fields.push(("because".into(), of.because.clone()));
        fields.push(("stated".into(), fact));
        plain_struct(def, fields)
    }

    /// `provided` and `drawn`: what the sources of a net hold or deliver in a field, or what its consumers draw.
    pub(super) fn total_of(&mut self, def: DefId, net: usize, field: &Arc<str>, provides: bool) -> Value {
        let (Some(def), Some(one)) = (
            self.beside_def(def, "Carried"),
            self.beside_def(def, if provides { "ProvisionOf" } else { "RequirementOf" }),
        ) else {
            return Value::Error;
        };
        let sums = self.role(net, field) == Some(FieldRole::Through);
        let stated = self.stated();
        let operating = |s: &Stated| match &s.level {
            Value::Variant { def, index, .. } => self.w.variant(*def, *index) == Some("operating"),
            _ => true,
        };
        let places = self.stated_at();
        let here = places
            .get(&net)
            .into_iter()
            .flatten()
            .filter_map(|i| stated.get(*i));
        let mine = here.filter(|s| s.field == *field && s.provides == provides);
        let mine: Vec<&Stated> = mine.filter(|s| provides || operating(s)).collect();
        let set_of = |s: &Stated| match &s.set {
            Value::Quantity(q) => (**q).clone(),
            _ => Quantity::ENTIRE,
        };
        let mut known = !mine.is_empty();
        let mut set = mine.iter().map(|s| set_of(s)).reduce(|a, b| {
            if sums {
                Quantity::from(a.hull()).add(&b.hull().into())
            } else {
                a.union(&b)
            }
        });
        if set.is_none() && provides {
            // Without a source the net counts as carrying what it settled to, where that says something.
            let index = self.field_index(net, field);
            let design = self.finished.as_ref().map(Finished::design);
            let settled = design.and_then(|d| Some(d.value(d.net_var(net, index?)?)));
            set = settled.filter(|s| !s.is_empty() && s.hull().is_bounded());
            known = set.is_some();
        }
        if !provides {
            // Without a most they can draw, no source is known to be too weak.
            known = set.as_ref().is_some_and(|s| s.hull().upper().is_some());
        }
        // Nothing lies outside a requirement where nothing is known.
        let set = set.unwrap_or_else(|| Quantity::of([]));
        let set = self.measured(net, field, set);
        let by = mine.iter().map(|s| self.stated_value(one, s)).collect();
        plain_struct(
            def,
            vec![
                ("set".into(), set),
                ("known".into(), Value::Bool(known)),
                ("by".into(), Value::List(by)),
            ],
        )
    }

    fn field_index(&self, net: usize, field: &str) -> Option<u16> {
        let kind = self.finished.as_ref()?.design().nets.get(net)?.kind;
        let sig = self.w.signatures.interfaces.get(&kind)?;
        u16::try_from(sig.fields.iter().position(|f| f.name == field)?).ok()
    }

    /// Takes the findings a check states; it states nothing else. `false` outside a check.
    pub(super) fn finds(&mut self, value: &Value, loc: Loc) -> bool {
        if self.finished.is_none() {
            return false;
        }
        match value {
            Value::List(items) => items.iter().for_each(|v| {
                self.finds(v, loc);
            }),
            Value::Struct(s) | Value::Fact(_, s) if self.w.is_std(s.def, "check", "Finding") => {
                if let Some(finished) = &mut self.finished {
                    finished.found.push((Arc::clone(s), loc));
                }
            }
            _ => {}
        }
        true
    }

    /// Whether the evaluation reads a finished design, in which nothing is made any more.
    pub(super) fn is_finished(&self) -> bool {
        self.finished.is_some()
    }
    /// What is wrong with the evaluation itself.
    pub(in super::super::super) fn findings(&self) -> &[super::super::fragment::Finding] {
        &self.out.findings
    }

    /// The distances the check handed to the board.
    pub(in super::super::super) fn apart(self) -> Vec<ApartSpec> {
        self.finished.map_or_else(Vec::new, |f| f.apart)
    }
    /// The findings the check stated, in the order it did.
    pub(in super::super::super) fn found(&self) -> Vec<(Arc<Struct>, Loc)> {
        self.finished.as_ref().map_or_else(Vec::new, |f| f.found.clone())
    }

    /// What a condition says in a finished design. Nothing decides it later, so an undecided one does not hold.
    pub(super) fn decided_now(&self, cond: &Cond) -> Option<bool> {
        let finished = self.finished.as_ref()?;
        match cond.eval(finished) {
            Some(held) => Some(held),
            None if cond.later().is_some() || cond.has_query() => None,
            None => Some(false),
        }
    }

    /// `a in b` between settled sets: a set that only overlaps `b` is not in it.
    pub(super) fn contained(&self, a: &Value, b: &Value) -> Option<Value> {
        self.finished.as_ref()?;
        let (a, b) = (sym::sym(a)?.known()?, sym::sym(b)?.known()?);
        Some(Value::Bool(b.contains(&a)))
    }
}

/// The statement that gives a part its purpose, in the names of the module around it.
fn purpose_call(design: &Design, part: usize, by: &str, net: usize) -> Option<String> {
    let (around, of) = design
        .instances
        .iter()
        .enumerate()
        .find(|(_, i)| i.children.contains(&part))?;
    let child = of.children.iter().position(|c| *c == part)?;
    let named = of.fragment.children.get(child)?.path.to_string();
    let mut points = of.fragment.points.iter().enumerate();
    let own = points.find_map(|(i, point)| {
        let own = PointRef::Own(u32::try_from(i).ok()?);
        let here = point.role.is_named() && design.net(around, own) == Some(net);
        here.then(|| point.path.to_string())
    });
    // A net without a name of its own is that of a pin on it.
    let pin = || {
        let others = of.children.iter().zip(&of.fragment.children);
        let mut others = others.filter(|(at, _)| **at != part);
        others.find_map(|(at, other)| {
            let mut points = design.instances.get(*at)?.fragment.points.iter().enumerate();
            points.find_map(|(i, point)| {
                let own = PointRef::Own(u32::try_from(i).ok()?);
                let here = point.role.is_named() && design.net(*at, own) == Some(net);
                here.then(|| format!("{}.{}", other.path, point.path))
            })
        })
    };
    let net = own.or_else(pin)?;
    // Names the compiler made for what has none cannot be written.
    let written = |name: &str| {
        name.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '[' | ']'))
    };
    (written(&named) && written(&net)).then(|| format!("purpose({named}, {by}({net}))"))
}
pub(super) fn plain_struct(def: DefId, fields: Vec<(Arc<str>, Value)>) -> Value {
    Value::Struct(Arc::new(Struct {
        def,
        fields,
        site: None,
        call: None,
    }))
}
