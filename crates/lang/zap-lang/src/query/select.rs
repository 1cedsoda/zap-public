//! What a query selects in a settled design (spec section 9.7), and whether something has a meaning (9.2).
//!
//! A query is written in one instance and names its parts by the references of that instance. The condition of `where`
//! is evaluated with the element put beside them, under the first number that is free, so it reads the element as it
//! would read a net or a child of its own.

use crate::{Space, Ty};
use std::cell::{Cell, OnceCell};
use std::collections::{BTreeSet, HashMap};

use zap_base::diag::Span;
use zap_syntax::ast::StmtKind;

use super::super::program::DefId;
use super::conductor::Systems;
use super::design::Design;
use super::eval::Eval;
use super::eval::points_of;
use super::facts::{Fact, Identity};
use super::fragment::{Bearer, Finding, Fragment, PointRole};
use super::path::Path;
use super::quantity::Quantity;
use super::sym::Cells;
use super::value::{Callable, CellRef, Cond, Domain, MeaningRef, PointRef, Query, Value};
use super::world::World;

/// Something a query selects. The order is that of the design: nets by name, the rest from the root inwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Element {
    /// By position in [`Design::nets`].
    Net(usize),
    /// By position in [`Design::instances`].
    Instance(usize),
    /// A port, by its instance and its position in [`Fragment::points`].
    Port(usize, u32),
    /// A fact, by its instance and its position in [`Fragment::facts`].
    Fact(usize, u32),
}

type Elements = BTreeSet<Element>;

/// The answers to queries over one design.
#[derive(Debug)]
pub struct Selection<'s, 'a> {
    w: &'s World<'a>,
    design: &'s Design,
    /// By net: the meanings stated on it with all they imply.
    meanings: OnceCell<Vec<Vec<MeaningRef>>>,
    /// By instance: the meanings stated on it and on each of its points, with all they imply.
    own: OnceCell<Vec<HashMap<Bearer, Vec<MeaningRef>>>>,
    systems: OnceCell<Systems>,
    /// The condition of a derived meaning is being read; another derived one has no value in it.
    deriving: Cell<bool>,
}

impl<'s, 'a> Selection<'s, 'a> {
    pub fn new(w: &'s World<'a>, design: &'s Design) -> Selection<'s, 'a> {
        Selection {
            w,
            design,
            meanings: OnceCell::new(),
            own: OnceCell::new(),
            systems: OnceCell::new(),
            deriving: Cell::new(false),
        }
    }

    /// The text a function of a context makes from an instance and a number, with what is wrong with it.
    pub fn text_of(&self, f: &Callable, instance: usize, n: i64) -> (Option<String>, Vec<Finding>) {
        let nothing = (None, Vec::new());
        let Some(of) = self.design.instances.get(instance) else {
            return nothing;
        };
        let Some(root) = self.design.instances.first() else {
            return nothing;
        };
        // A lambda stands for the calls it reads; a named function is read from the context that names it.
        let code = match f {
            Callable::Lambda { code, .. } => self.w.lambda(*code).map(|e| (code.file, e)),
            _ => self.design.context.chain.iter().find_map(|def| {
                let stmts = self.w.module(*def)?.body.stmts();
                let entry = stmts.iter().find_map(|s| match &s.kind {
                    StmtKind::Entry { name, value } if name.name == "designators" => Some(value),
                    _ => None,
                });
                Some((self.w.program.def(*def).file, entry?))
            }),
        };
        let Some((file, code)) = code else {
            return nothing;
        };
        let mut eval = Eval::reading(self.w, file, code, &root.fragment);
        let part = eval.beside(of.path.clone(), code, &of.fragment, of.fitted);
        let text = match eval.apply(f, &[part, Value::Int(n)], code.span).plain() {
            Value::Str(text) => Some(text.to_string()),
            _ => None,
        };
        (text, eval.out.findings)
    }

    pub(super) fn design(&self) -> &'s Design {
        self.design
    }

    pub(super) fn world(&self) -> &'s World<'a> {
        self.w
    }

    /// The elements a value of the instance `at` names.
    pub(super) fn named(&self, at: usize, value: &Value) -> Vec<Element> {
        let found = self.scope(at).elements(value);
        found.unwrap_or_default().into_iter().collect()
    }

    /// Whether an instance is one of the module `def` or of one derived from it.
    pub(super) fn derives(&self, at: usize, def: DefId) -> bool {
        self.fragment(at).is_some_and(|f| self.w.derives(f.module, def))
    }

    /// The number of the system net a net belongs to.
    pub(super) fn system_class(&self, net: usize) -> Option<usize> {
        let systems = self.systems.get_or_init(|| self.design.systems(self.w));
        systems.class(net)
    }

    /// The nets that conductors join to a net.
    pub(super) fn system(&self, net: usize) -> Vec<usize> {
        let systems = self.systems.get_or_init(|| self.design.systems(self.w));
        systems.with(net).collect()
    }

    /// The elements of a query written in the instance `at`. `None` if it asks for something that is not known yet: a
    /// value of a later phase, or tracks. An element whose condition is undecided is left out.
    pub fn select(&self, at: usize, query: &Query) -> Option<Vec<Element>> {
        Some(self.scope(at).select(query)?.into_iter().collect())
    }

    /// The names of the instance `at`, for conditions that hold queries.
    pub(super) fn scope(&self, at: usize) -> Scope<'_, 's, 'a> {
        Scope {
            of: self,
            at,
            element: None,
            waits: Cell::new(false),
            untyped: Cell::new(false),
        }
    }

    /// Whether an element has a meaning, itself or by one that implies it. A port has those stated on itself.
    pub fn has(&self, element: Element, meaning: &MeaningRef) -> Option<bool> {
        let StmtKind::Meaning(decl) = &self.w.program.stmt(meaning.def).kind else {
            return None;
        };
        if let Some(condition) = &decl.derived {
            let Some(net) = self.net(element) else {
                return Some(false);
            };
            if self.deriving.replace(true) {
                return None;
            }
            let file = self.w.program.def(meaning.def).file;
            let held = match Eval::new(self.w, file, None).eval(condition) {
                Value::Query(q) => match &*q {
                    Query::Where(_, f) => self.scope(0).holds(f, Element::Net(net)).flatten(),
                    _ => None,
                },
                _ => None,
            };
            self.deriving.set(false);
            return held;
        }
        let is = |m: &MeaningRef| {
            m.def == meaning.def
                && m.members == meaning.members
                && (meaning.number.is_none() || m.number == meaning.number)
        };
        let stated = |at: usize, on: Bearer| {
            let all = self.own().get(at)?.get(&on);
            Some(all.is_some_and(|all| all.iter().any(is)))
        };
        match element {
            Element::Net(net) => Some(self.meanings().get(net)?.iter().any(is)),
            Element::Instance(at) => stated(at, Bearer::Instance),
            Element::Port(at, i) => stated(at, Bearer::Point(PointRef::Own(i))),
            Element::Fact(..) => Some(false),
        }
    }

    /// Rules ask for each pin of a part, and a part may have a thousand.
    fn own(&self) -> &[HashMap<Bearer, Vec<MeaningRef>>] {
        self.own.get_or_init(|| {
            let instances = self.design.instances.iter();
            let of = instances.map(|instance| {
                let mut out: HashMap<Bearer, Vec<MeaningRef>> = HashMap::new();
                for m in instance.fragment.meanings.iter().filter(|m| !m.offer) {
                    out.entry(m.on).or_default().extend(self.w.implied(&m.meaning));
                }
                out
            });
            of.collect()
        })
    }
    fn meanings(&self) -> &[Vec<MeaningRef>] {
        self.meanings.get_or_init(|| {
            let mut out = vec![Vec::new(); self.design.nets.len()];
            for (net, stated) in self.design.stated() {
                let Some(all) = out.get_mut(net) else { continue };
                for (_, meaning, _) in stated {
                    for m in self.w.implied(meaning) {
                        if !all.contains(&m) {
                            all.push(m);
                        }
                    }
                }
            }
            out
        })
    }

    fn fact(&self, at: usize, i: u32) -> Option<&'s Fact> {
        self.fragment(at)?.facts.iter().nth(i as usize)
    }
    fn fragment(&self, at: usize) -> Option<&'s Fragment> {
        self.design.instances.get(at).map(|i| &*i.fragment)
    }

    /// The net an element is or is on.
    pub(in super::super) fn net(&self, element: Element) -> Option<usize> {
        match element {
            Element::Net(net) => Some(net),
            Element::Port(at, i) => self.design.net(at, PointRef::Own(i)),
            Element::Instance(_) | Element::Fact(..) => None,
        }
    }

    // ---- what there is ---------------------------------------------------------------------------------------------------

    /// The ports of one instance.
    fn ports(&self, at: usize) -> impl Iterator<Item = Element> + 's {
        let points = self.fragment(at).map_or(&[][..], |f| &f.points);
        let ports = points
            .iter()
            .enumerate()
            .filter(|(_, p)| p.role == PointRole::Port);
        ports.filter_map(move |(i, _)| Some(Element::Port(at, u32::try_from(i).ok()?)))
    }

    /// The elements of a domain in the instance `at` and below; `None` for what this phase does not know.
    pub(super) fn domain(&self, domain: Domain, at: usize) -> Option<Elements> {
        let all = self.design.subtree(at);
        Some(match domain {
            Domain::Instances => all
                .filter(|i| *i != at && self.fragment(*i).is_some_and(|f| self.w.module_exists(f.module)))
                .map(Element::Instance)
                .collect(),
            Domain::Ports => all.flat_map(|i| self.ports(i)).collect(),
            Domain::Pins => all
                .filter(|i| self.fragment(*i).is_some_and(|f| self.w.is_component(f.module)))
                .flat_map(|i| self.ports(i))
                .collect(),
            Domain::Nets => all.flat_map(|i| self.nets(i)).collect(),
            Domain::Of(kind) => {
                let of = |e: &Element| match e {
                    Element::Net(net) => self.design.nets.get(*net).is_some_and(|n| n.kind == kind),
                    _ => false,
                };
                all.flat_map(|i| self.nets(i)).filter(of).collect()
            }
            Domain::Facts(def) => all.flat_map(|i| self.facts(i, def)).collect(),
            Domain::All => return None,
        })
    }

    /// The facts of one type that one instance states and whose guard holds.
    fn facts(&self, at: usize, def: DefId) -> impl Iterator<Item = Element> + '_ {
        let all = self
            .fragment(at)
            .into_iter()
            .flat_map(|f| f.facts.iter().enumerate());
        let of = all.filter(move |(_, f)| f.value.def == def && self.design.settled.applies(at, f.guard));
        of.filter_map(move |(i, _)| Some(Element::Fact(at, u32::try_from(i).ok()?)))
    }
    /// The nets with a point of their own in one instance; an argument's net belongs to the caller.
    fn nets(&self, at: usize) -> impl Iterator<Item = Element> + '_ {
        let points = self.fragment(at).map_or(&[][..], |f| &f.points);
        let own = points.iter().enumerate().filter(|(_, p)| p.role.is_named());
        own.filter_map(move |(i, _)| {
            let net = self.design.net(at, PointRef::Own(u32::try_from(i).ok()?))?;
            self.design.nets.get(net).map(|_| Element::Net(net))
        })
    }

    /// `pins of x`, of an instance.
    pub(super) fn of(&self, domain: Domain, element: Element) -> Option<Elements> {
        match (domain, element) {
            // The pins are the ports of the parts inside; the ports are its own.
            (Domain::Ports, Element::Instance(at)) => Some(self.ports(at).collect()),
            (_, Element::Instance(at)) => self.domain(domain, at),
            // The pins on the net.
            (Domain::Pins, element) => {
                let points = &self.design.nets.get(self.net(element)?)?.points;
                let is_pin = |(at, i): &&(usize, u32)| {
                    let of = self.fragment(*at);
                    let role = of.and_then(|f| f.points.get(*i as usize)).map(|p| p.role);
                    role == Some(PointRole::Port) && of.is_some_and(|f| self.w.is_component(f.module))
                };
                let pins = points.iter().filter(is_pin);
                Some(pins.map(|(at, i)| Element::Port(*at, *i)).collect())
            }
            _ => None,
        }
    }
}

/// The names of an instance, and the element a condition speaks about.
pub(super) struct Scope<'r, 's, 'a> {
    of: &'r Selection<'s, 'a>,
    at: usize,
    element: Option<Element>,
    /// A query had no answer.
    waits: Cell<bool>,
    /// It asked for `all` where nothing says of what.
    untyped: Cell<bool>,
}

impl Scope<'_, '_, '_> {
    /// Whether what was asked so far depends on something a later phase finds.
    pub fn waits(&self) -> bool {
        self.waits.get()
    }

    /// Whether no phase will answer: `all` stands where no type is expected.
    pub fn is_untyped(&self) -> bool {
        self.untyped.get()
    }

    fn select(&self, query: &Query) -> Option<Elements> {
        match query {
            Query::Domain(Domain::All) => {
                self.untyped.set(true);
                None
            }
            Query::Domain(domain) => self.of.domain(*domain, self.at),
            Query::Module(def) => {
                let instances = self.of.domain(Domain::Instances, self.at)?;
                let is = |e: &Element| match e {
                    Element::Instance(i) => {
                        let module = self.of.fragment(*i).map(|f| f.module);
                        module.is_some_and(|m| self.of.w.derives(m, *def))
                    }
                    _ => false,
                };
                Some(instances.into_iter().filter(is).collect())
            }
            Query::Of(domain, of) => {
                let mut out = Elements::new();
                for element in self.elements(of)? {
                    out.extend(self.of.of(*domain, element)?);
                }
                Some(out)
            }
            Query::System(of) => {
                let systems = self.of.systems.get_or_init(|| self.of.design.systems(self.of.w));
                let nets = self.elements(of)?.into_iter().filter_map(|e| self.of.net(e));
                Some(nets.flat_map(|net| systems.with(net)).map(Element::Net).collect())
            }
            Query::Items(items) => self.all(items.iter()),
            Query::Where(of, condition) => {
                let mut out = Elements::new();
                for element in self.select(of)? {
                    if self.holds(condition, element)? == Some(true) {
                        out.insert(element);
                    }
                }
                Some(out)
            }
            Query::Union(a, b) => self.pair(a, b).map(|(a, b)| &a | &b),
            Query::Minus(a, b) => self.pair(a, b).map(|(a, b)| &a - &b),
            Query::Common(a, b) => self.pair(a, b).map(|(a, b)| &a & &b),
        }
    }

    /// Two selections to compare. A port given for a net (`nets - vin`) stands for the net it is on.
    fn pair(&self, a: &Query, b: &Query) -> Option<(Elements, Elements)> {
        let (a, b) = (self.select(a)?, self.select(b)?);
        let nets = |s: &Elements| s.iter().any(|e| matches!(e, Element::Net(_)));
        if !nets(&a) && !nets(&b) {
            return Some((a, b));
        }
        let on = |s: Elements| {
            s.into_iter()
                .map(|e| self.of.net(e).map_or(e, Element::Net))
                .collect()
        };
        Some((on(a), on(b)))
    }

    fn all<'v>(&self, values: impl Iterator<Item = &'v Value>) -> Option<Elements> {
        let mut out = Elements::new();
        for value in values {
            out.extend(self.elements(value)?);
        }
        Some(out)
    }

    /// The elements a value names.
    fn elements(&self, value: &Value) -> Option<Elements> {
        match value.plain() {
            Value::Instance(child) => Some(Elements::from([self.child(*child)?])),
            Value::Point(_) | Value::Bundle(_) => {
                points_of(value).into_iter().map(|p| self.point(p)).collect()
            }
            Value::List(items) => self.all(items.iter()),
            Value::Map(entries) => self.all(entries.iter().map(|(_, v)| v)),
            Value::Query(q) => self.select(q),
            Value::Module(m) => self.select(&Query::Module(m.def)),
            Value::Object(path) => {
                let path = self.of.design.instances.get(self.at)?.path.join(path);
                let found: Elements = self.of.design.named(&path).map(Element::Instance).collect();
                (!found.is_empty()).then_some(found)
            }
            _ => None,
        }
    }

    /// Whether the condition of a `where` holds for an element: undecided is `Some(None)`, not known yet `None`.
    fn holds(&self, condition: &Callable, element: Element) -> Option<Option<bool>> {
        let Callable::Lambda { code, .. } = condition else {
            return None;
        };
        // What a fact names, it names as the instance that states it; that one stands beside the children.
        let beside = match element {
            Element::Fact(at, _) => Element::Instance(at),
            element => element,
        };
        let inside = Scope {
            element: Some(beside),
            waits: Cell::new(false),
            untyped: Cell::new(false),
            ..*self
        };
        let here = self.of.design.instances.get(self.at)?;
        let expression = self.of.w.lambda(*code)?;
        let mut eval = Eval::reading(self.of.w, code.file, expression, &here.fragment);
        let subject = match element {
            Element::Instance(i) | Element::Fact(i, _) => {
                let of = self.of.design.instances.get(i)?;
                let path = of.path.below(&here.path).unwrap_or_else(|| of.path.clone());
                let instance = eval.beside(path, expression, &of.fragment, of.fitted);
                match element {
                    Element::Fact(_, fact) => eval.fact_beside(&instance, self.of.fact(i, fact)?),
                    _ => instance,
                }
            }
            Element::Net(net) => {
                let net = self.of.design.nets.get(net)?;
                eval.point_beside(net.name.clone(), net.kind, net.loc)
            }
            Element::Port(at, i) => {
                let point = self.of.fragment(at)?.points.get(i as usize)?;
                eval.point_beside(point.path.clone(), point.kind, point.loc)
            }
        };
        let held = eval.apply(condition, &[subject], Span::DETACHED);
        match held.plain() {
            Value::Bool(b) => Some(Some(*b)),
            Value::Cond(c) => inside.answer(c),
            _ => None,
        }
    }

    /// The answer to a condition: undecided is `Some(None)`, not known yet `None`.
    pub fn answer(&self, condition: &Cond) -> Option<Option<bool>> {
        let held = condition.eval(self);
        let later = held.is_none() && (self.waits() || condition.later().is_some());
        (!later).then_some(held)
    }

    // ---- references ------------------------------------------------------------------------------------------------------

    fn child(&self, child: u32) -> Option<Element> {
        let children = &self.of.design.instances.get(self.at)?.children;
        match self.element {
            Some(e @ Element::Instance(_)) if child as usize == children.len() => Some(e),
            _ => children.get(child as usize).copied().map(Element::Instance),
        }
    }

    fn point(&self, point: PointRef) -> Option<Element> {
        let (at, i) = match (point, self.element) {
            (PointRef::Own(i), Some(e @ (Element::Net(_) | Element::Port(..))))
                if i as usize == self.of.fragment(self.at)?.points.len() =>
            {
                return Some(e);
            }
            (PointRef::Own(i), _) => (self.at, i),
            (PointRef::Child(child, i), _) => match self.child(child)? {
                Element::Instance(at) => (at, i),
                _ => return None,
            },
        };
        match self.of.fragment(at)?.points.get(i as usize)?.role {
            PointRole::Port => Some(Element::Port(at, i)),
            _ => self.of.design.net(at, PointRef::Own(i)).map(Element::Net),
        }
    }

    fn var(&self, cell: CellRef) -> Option<usize> {
        match cell {
            CellRef::Own(_) => self.of.design.var(self.at, cell),
            CellRef::Child(child, i) => match self.child(child)? {
                Element::Instance(at) => self.of.design.var(at, CellRef::Own(i)),
                _ => None,
            },
            CellRef::Net(point, field) => {
                let net = self.of.net(self.point(point)?)?;
                self.of.design.net_var(net, field)
            }
        }
    }
}

impl Cells for Scope<'_, '_, '_> {
    fn get(&self, cell: CellRef) -> Quantity {
        self.var(cell)
            .map_or(Quantity::ENTIRE, |var| self.of.design.value(var))
    }

    fn frozen(&self, cell: CellRef) -> Option<Quantity> {
        Some(self.get(cell))
    }

    fn len(&self, query: &Query) -> Option<usize> {
        let found = self.select(query);
        self.waits.set(self.waits() || found.is_none());
        found.map(|f| f.len())
    }

    fn is(&self, subject: &Value, meanings: &[MeaningRef]) -> Option<bool> {
        let Some(subjects) = self.elements(subject) else {
            self.waits.set(true);
            return None;
        };
        let mut out = Some(true);
        for subject in subjects {
            // `p is M` asks about the net of `p`; only a query over ports asks about the ports.
            let subject = match self.of.net(subject) {
                Some(net) if self.element != Some(subject) => Element::Net(net),
                _ => subject,
            };
            for meaning in meanings {
                out = super::sym::kleene_and(out, self.of.has(subject, meaning));
            }
        }
        out
    }
}

impl World<'_> {
    /// Whether the module `def` is `base` or derived from it.
    ///
    /// Of `std::symbol::SymbolDefaults` it is every component whose drawing a `Symbol` names.
    pub fn derives(&self, def: DefId, base: DefId) -> bool {
        let modules = &self.signatures.modules;
        if self.is_symbol_defaults(base) {
            let symbol = self.program.std_def("symbol", Space::Value, "Symbol");
            let param = modules.get(&def).and_then(|sig| sig.param("symbol"));
            return self.is_component(def)
                && param.is_some_and(|p| matches!(&p.ty, Ty::Enum(of, _) if Some(*of) == symbol));
        }
        let mut at = Some(def);
        // The front end reports a circle; no chain is longer than there are modules.
        for _ in 0..=modules.len() {
            let Some(m) = at else { return false };
            let sig = modules.get(&m);
            // Who asks for a part means what is bought for it too.
            if m == base || sig.is_some_and(|s| s.stands_for == Some(base)) {
                return true;
            }
            at = sig.and_then(|s| s.base);
        }
        false
    }
    pub fn is_symbol_defaults(&self, def: DefId) -> bool {
        self.is_std(def, "symbol", "SymbolDefaults")
    }

    fn module_exists(&self, def: DefId) -> bool {
        self.signatures.modules.contains_key(&def)
    }
}

impl Design {
    /// What a query written in the instance `at` selects ([`Selection::select`]).
    pub fn select(&self, w: &World<'_>, at: usize, query: &Query) -> Option<Vec<Element>> {
        Selection::new(w, self).select(at, query)
    }

    /// The path of an element; of a fact without a name that of its instance.
    pub fn path(&self, element: Element) -> Option<Path> {
        match element {
            Element::Net(net) => self.nets.get(net).map(|n| n.name.clone()),
            Element::Instance(at) => self.instances.get(at).map(|i| i.path.clone()),
            Element::Port(at, i) => {
                let of = self.instances.get(at)?;
                Some(of.path.join(&of.fragment.points.get(i as usize)?.path))
            }
            Element::Fact(at, i) => {
                let of = self.instances.get(at)?;
                Some(match &of.fragment.facts.iter().nth(i as usize)?.identity {
                    Identity::Named(name) => of.path.join(name),
                    Identity::Site(_) => of.path.clone(),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests;
