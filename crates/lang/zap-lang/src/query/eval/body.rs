//! Bodies of modules (spec sections 6 to 8): parameters, declarations in any order, guards, child instances.

mod patches;
mod record;
mod transforms;

pub(in super::super) use patches::parameter;
pub use patches::{Stated, stated_by};
pub use record::record;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use zap_base::diag::Span;
use zap_syntax::ast::{
    self, Body as ArmBody, EntryKind, Expr, ExprKind, Let, ModuleBody, PatternKind, Record, Stmt, StmtKind,
};

use super::super::super::codes as front;
use super::super::super::program::{DefId, DefKind, FileIx, Space};
use super::super::super::sig::{ModuleSig, ParamSig};
use super::super::super::ty::Ty;
use super::super::codes;
use super::super::facts::{Fact, Identity, Site};
use super::super::fragment::{
    Assertion, Bearer, Cell, CellRole, Child, Finding, Fragment, Guard, Link, Match, Narrows, Patched, Point,
    PointRole, Resolved,
};
use super::super::patch::{At, Patch, PatchKind};
use super::super::path::{Key, Path};
use super::super::quantity::Quantity;
use super::super::value::{CellRef, Loc, MeaningRef, Phase, PointRef, Refs, Struct, Sym, Value};
use super::super::world::World;
use super::code::instance_call;
use super::early::Asked;
use super::points::{Place, later_message, points_of};
use super::{Eval, coerce};

/// What a module is elaborated with. Two calls with equal arguments give one fragment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Args {
    /// By parameter. A quantity is its phase-1 value, [`Value::Later`] where it has none; an object of the caller is a
    /// stub, numbered in [`Args::stubs`] or [`Args::stub_cells`].
    pub values: Vec<(Arc<str>, Value)>,
    /// The `with` bindings around the call, for the modules inside.
    pub ambient: Vec<(Arc<str>, Value)>,
    pub stubs: Vec<DefId>,
    pub stub_cells: u32,
    /// The values found for `resolved` parameters below, by path and name (spec 8.1).
    pub resolved: BTreeMap<Path, Quantity>,
    /// What the scopes around say about this instance's inside, the outermost first, relative to the instance.
    pub patches: Vec<Patch>,
    /// The call of a root with [`Args::values`]. No instance around it states them, so it states its quantities itself.
    pub root: Option<Loc>,
}

/// A `with` in force.
struct With<'a> {
    name: &'a str,
    value: &'a Expr,
    file: FileIx,
    outer: Withs<'a>,
    found: RefCell<Option<Value>>,
}

type Withs<'a> = Option<Rc<With<'a>>>;

#[derive(Clone, Copy)]
enum What<'a> {
    Stmt(&'a Stmt),
    /// The arm of a `match` statement.
    Expr(&'a Expr),
}

pub(super) struct Item<'a> {
    what: What<'a>,
    file: FileIx,
    guard: Option<u32>,
    withs: Withs<'a>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    Pending,
    Running,
    Done,
}

/// The module a call names, with the arguments its value brought along.
type Called = (DefId, Vec<(Arc<str>, Value)>);
/// An argument of a child, from its `let` or from a patch.
#[derive(Clone)]
struct Given {
    name: Arc<str>,
    value: Value,
    loc: Loc,
    /// How many instances above this one it is stated.
    up: u32,
}
/// A child instance while its module elaborates.
pub(super) struct Kid<'a> {
    pub path: Path,
    stmt: Loc,
    pub call: &'a Expr,
    record: Option<&'a Record>,
    /// `index` of a collection: its declaration, its value, the keys of the collection.
    index: Option<(Span, Value, Rc<Vec<Key>>)>,
    pub file: FileIx,
    guard: Option<u32>,
    withs: Withs<'a>,
    sealed: bool,
    pub state: State,
    /// Its port block has been read.
    connected: bool,
    module: Option<Option<Called>>,
    pub body: Option<Arc<Fragment>>,
    given: Vec<Given>,
    /// The parameters by name, for conditions read before it is built.
    known: Option<Vec<(Arc<str>, Value)>>,
    pub fitted: bool,
    style: Option<Value>,
    made: Option<Loc>,
    patched: Vec<Patched>,
    /// What a copy in a transform says about its inside.
    inside: Vec<Patch>,
    /// The first step of the transforms that sees it.
    from: usize,
    /// The transforms that changed it, with their scopes.
    touched: Vec<((FileIx, u32, u32), Loc)>,
    said: transforms::Said,
    /// Its arguments are evaluated and patched.
    written: bool,
}

#[derive(Default)]
pub(super) struct Body<'a> {
    pub items: Vec<Item<'a>>,
    states: Vec<State>,
    /// The item that declares a name.
    slots: BTreeMap<Span, usize>,
    /// The items whose values are being made, each for the one before it.
    running: Vec<usize>,
    pub kids: Vec<Kid<'a>>,
    /// The last children are here only while the condition of a query is read.
    pub guests: usize,
    /// How many items have been searched for patches.
    listed: usize,
    /// The queries that decided structure.
    pub asked: Vec<Asked>,
    /// While such a query is answered: whether its answer needed a name that waits for it.
    pub asking: Option<bool>,
    pub guard: Option<u32>,
    withs: Withs<'a>,
    /// Statements run in order.
    pub code: bool,
    /// Parameters without a phase-1 value that structure asked for.
    needs: BTreeSet<u32>,
    noted: bool,
    /// A `resolved` parameter has no value yet, so what is undecided is no mistake.
    pub(super) open: bool,
    paths: BTreeMap<Path, Loc>,
    ambient: Vec<(Arc<str>, Value)>,
    resolved: BTreeMap<Path, Quantity>,
    /// [`Args::root`].
    root: Option<Loc>,
    /// Records of interface values whose points exist.
    pub later_records: Vec<(Value, &'a Record, FileIx)>,
    /// The statement a meaning's body speaks for.
    pub origin: Option<Loc>,
    /// The purpose whose meaning is being applied.
    pub by: Option<Arc<Identity>>,
    /// The meaning whose body is being applied.
    pub meaning: Option<MeaningRef>,
    assigns: Vec<Assign>,
    /// The `port ..inner` statements. Their ports share the place of the statement and are found by name.
    pub spreads: BTreeSet<Span>,
    /// The patches from outside and those of the statements here.
    outer: Vec<Rc<Patch>>,
    own: Vec<patches::Own<'a>>,
    /// A condition of a selector hangs on what is known later.
    late: bool,
    /// What a transform is making: the path its objects get, and its place.
    pub making: Option<transforms::Making>,
    steps: Option<Vec<Rc<Patch>>>,
}

/// `let bus = assign(mcu, I2C)`.
struct Assign {
    /// The function; its file has the fact that fixes a pin.
    def: DefId,
    child: u32,
    value: Value,
    path: Path,
    loc: Loc,
}

impl<'a> Body<'a> {
    /// The names in a `let`, the one declaration that makes instances.
    pub fn names_of(&self, item: usize) -> Option<(FileIx, Vec<&'a Expr>)> {
        let item = self.items.get(item)?;
        match item.what {
            What::Stmt(stmt) if matches!(stmt.kind, StmtKind::Let(_)) => {
                Some((item.file, super::super::walk::names(stmt)))
            }
            _ => None,
        }
    }
}
impl Body<'_> {
    /// Remembers which parameters decide something they have no value for; the caller's argument is told.
    pub fn note_needs(&mut self, of: &Value) {
        let mut cells = Vec::new();
        let mut collect = |cell, known: bool, _| cells.push((cell, known));
        match of.plain() {
            Value::Sym(s) => s.cells(&mut collect),
            Value::Cond(c) => c.cells(&mut collect),
            Value::Kernel(k) => k.cells(&mut collect),
            _ => {}
        }
        cells.retain(|(_, known)| !known);
        let own: Option<Vec<u32>> = cells
            .iter()
            .map(|(cell, _)| match cell {
                CellRef::Own(i) => Some(*i),
                _ => None,
            })
            .collect();
        if let Some(own) = own.filter(|o| !o.is_empty()) {
            self.needs.extend(own);
            self.noted = true;
        }
    }

    pub fn claim(&mut self, path: &Path, loc: Loc) -> Option<Loc> {
        use std::collections::btree_map::Entry;
        match self.paths.entry(path.clone()) {
            Entry::Vacant(slot) => {
                slot.insert(loc);
                None
            }
            Entry::Occupied(slot) => Some(*slot.get()),
        }
    }
}

fn built<'a>(
    path: Path,
    stmt: Loc,
    call: &'a Expr,
    file: FileIx,
    module: DefId,
    body: Option<Arc<Fragment>>,
) -> Kid<'a> {
    Kid {
        path,
        stmt,
        call,
        record: None,
        index: None,
        file,
        guard: None,
        withs: None,
        sealed: false,
        state: State::Done,
        connected: true,
        module: Some(Some((module, Vec::new()))),
        body,
        given: Vec::new(),
        known: None,
        fitted: true,
        style: None,
        made: None,
        patched: Vec::new(),
        inside: Vec::new(),
        from: 0,
        touched: Vec::new(),
        said: transforms::Said::default(),
        written: true,
    }
}
/// What a derived module sets, with the place that says so.
type Preset = (Arc<str>, Value, Loc);

/// Elaborates a module with its arguments.
pub fn elaborate(w: &World<'_>, def: DefId, args: Args) -> Fragment {
    with_presets(w, def, args, Vec::new(), None)
}

/// The body of a test, run in the module it is about: the names there are in scope.
pub struct Bench {
    test: DefId,
    values: Vec<(Arc<str>, Value)>,
    assertions: RefCell<Vec<Assertion>>,
}

impl Bench {
    pub fn new(test: DefId, values: Vec<(Arc<str>, Value)>) -> Bench {
        Bench {
            test,
            values,
            assertions: RefCell::default(),
        }
    }

    /// What the test asserts, as of the last elaboration.
    pub fn assertions(self) -> Vec<Assertion> {
        self.assertions.into_inner()
    }
}

/// As [`elaborate`], with the statements of a test after those of the module. Its assertions are not among those of
/// the fragment.
pub fn elaborate_bench(w: &World<'_>, def: DefId, args: Args, bench: &Bench) -> Fragment {
    with_presets(w, def, args, Vec::new(), Some(bench))
}
fn with_presets(
    w: &World<'_>,
    def: DefId,
    args: Args,
    presets: Vec<Preset>,
    bench: Option<&Bench>,
) -> Fragment {
    let (Some(module), Some(sig)) = (w.module(def), w.signatures.modules.get(&def)) else {
        return Fragment::new(def);
    };
    let file = w.program.def(def).file;
    if let (ModuleBody::Derived(_), Some(base)) = (&module.body, sig.base) {
        return derived(w, (def, base), args, presets, bench);
    }
    let mut eval = Eval::new(w, file, Some(def));
    eval.body.ambient = args.ambient;
    eval.body.resolved = args.resolved;
    eval.body.root = args.root;
    eval.body.outer = args.patches.into_iter().map(Rc::new).collect();
    let origin = w.loc(file, module.name.span);
    for kind in args.stubs {
        eval.out.points.push(Point {
            path: Path::root(),
            kind,
            role: PointRole::Stub,
            loc: origin,
            unused: false,
        });
    }
    if eval.header(def, sig, args.values, &presets, args.stub_cells) {
        eval.module(module, sig, bench);
        if module.external {
            eval.external_body(def, module, sig);
        }
    }
    eval.finish(module, sig)
}

/// `module B = A with { p: v }`: `A` with presets. What the record says about the inside are patches.
fn derived(
    w: &World<'_>,
    (def, base): (DefId, DefId),
    args: Args,
    mut presets: Vec<Preset>,
    bench: Option<&Bench>,
) -> Fragment {
    let patches::Derived {
        presets: more,
        inside,
        findings,
        reads,
    } = patches::derived_entries(w, def).unwrap_or_default();
    for (name, value, loc) in more {
        // A module derived from this one has the last word.
        if !presets.iter().any(|(n, ..)| *n == name) {
            presets.push((name, value, loc));
        }
    }
    let targets: Vec<Loc> = inside
        .iter()
        .filter(|p| p.needs_target())
        .map(|p| p.loc)
        .collect();
    let mut args = args;
    args.patches.extend(inside);
    let mut eval = Eval::new(w, w.program.def(def).file, Some(def));
    if let Some(module) = w.module(def) {
        eval.title(Path::root(), module.title.as_ref());
    }
    let mut out = with_presets(w, base, args, presets, bench);
    out.targets.extend(targets);
    out.findings.extend(findings);
    out.reads.extend(reads);
    out.findings.extend(eval.out.findings);
    out.reads.extend(eval.out.reads);
    if !eval.out.titles.is_empty() {
        out.titles.retain(|t| !t.of.is_root());
        out.titles.extend(eval.out.titles);
    }
    out.module = def;
    out
}
fn is_quantity(ty: &Ty) -> bool {
    matches!(ty, Ty::Quantity(_))
}

impl World<'_> {
    /// The number of the field of a parameter or `out`, known from the signature.
    fn fixed_cell(sig: &ModuleSig, name: &str) -> Option<(u32, bool)> {
        let params = sig.params.iter().filter(|p| is_quantity(&p.ty));
        let params = params.map(|p| (p.name.as_deref().unwrap_or(""), true));
        let outs = sig.outs.iter().filter(|o| is_quantity(&o.ty));
        let all = params.chain(outs.map(|o| (o.name.as_str(), false)));
        let (index, (_, param)) = all.enumerate().find(|(_, (n, _))| *n == name)?;
        Some((u32::try_from(index).ok()?, param))
    }

    fn fixed_cells(sig: &ModuleSig) -> u32 {
        let params = sig.params.iter().filter(|p| is_quantity(&p.ty)).count();
        let outs = sig.outs.iter().filter(|o| is_quantity(&o.ty)).count();
        u32::try_from(params + outs).unwrap_or(u32::MAX)
    }

    /// The names of all ambient parameters; no other `with` has a reader.
    fn is_ambient(&self, name: &str) -> bool {
        let params = self.signatures.modules.values().flat_map(|m| &m.params);
        params.filter(|p| p.ambient).any(|p| p.is(name))
    }
}

/// Moves the values of a caller into a child: its objects become stubs.
#[derive(Default)]
struct Down {
    points: Vec<PointRef>,
    cells: Vec<CellRef>,
    first_cell: u32,
}

fn place_in<T: PartialEq>(items: &mut Vec<T>, item: T) -> u32 {
    let at = items.iter().position(|i| *i == item).unwrap_or_else(|| {
        items.push(item);
        items.len() - 1
    });
    u32::try_from(at).unwrap_or(u32::MAX)
}

impl Refs for Down {
    fn instance(&mut self, _: u32) -> Value {
        Value::Later(Phase::Selection)
    }
    fn point(&mut self, point: PointRef) -> Value {
        Value::Point(PointRef::Own(place_in(&mut self.points, point)))
    }
    fn cell(&mut self, cell: CellRef, known: Option<&Arc<Quantity>>) -> Sym {
        let cell = match cell {
            CellRef::Net(point, field) => {
                CellRef::Net(PointRef::Own(place_in(&mut self.points, point)), field)
            }
            cell => CellRef::Own(self.first_cell + place_in(&mut self.cells, cell)),
        };
        Sym::Cell(cell, known.cloned())
    }
    fn object(&mut self, path: &Path) -> Value {
        Value::Object(path.clone())
    }
    fn fact(&mut self, path: &Path, _: &Arc<Struct>) -> Value {
        Value::Object(path.clone())
    }
}

/// Moves the values of a child to its caller.
struct Up<'x> {
    child: u32,
    path: Path,
    body: &'x Fragment,
}

impl Refs for Up<'_> {
    fn instance(&mut self, child: u32) -> Value {
        match self.body.children.get(child as usize) {
            Some(child) => Value::Object(self.path.join(&child.path)),
            None => Value::Error,
        }
    }
    fn point(&mut self, point: PointRef) -> Value {
        match point {
            PointRef::Own(i) => Value::Point(PointRef::Child(self.child, i)),
            point => match self.body.point(point) {
                Some((path, _)) => Value::Object(self.path.join(&path)),
                None => Value::Error,
            },
        }
    }
    fn cell(&mut self, cell: CellRef, known: Option<&Arc<Quantity>>) -> Sym {
        let cell = match cell {
            CellRef::Own(i) => CellRef::Child(self.child, i),
            CellRef::Net(PointRef::Own(i), field) => CellRef::Net(PointRef::Child(self.child, i), field),
            _ => return Sym::Later(Phase::Fields),
        };
        Sym::Cell(cell, known.cloned())
    }
    fn object(&mut self, path: &Path) -> Value {
        Value::Object(self.path.join(path))
    }
    fn fact(&mut self, path: &Path, fact: &Arc<Struct>) -> Value {
        Value::Fact(self.path.join(path), Arc::clone(fact))
    }
}

impl<'a> Eval<'a, '_> {
    // ---- header -----------------------------------------------------------------------------------------------------------

    /// Binds the parameters. The fields of parameters and `out`s come first, then the caller's.
    fn header(
        &mut self,
        def: DefId,
        sig: &ModuleSig,
        mut values: Vec<(Arc<str>, Value)>,
        presets: &[Preset],
        stubs: u32,
    ) -> bool {
        let named = |p: &ParamSig| p.name.clone().unwrap_or_default();
        for param in sig.params.iter().filter(|p| is_quantity(&p.ty)) {
            let loc = self.w.loc(self.file, param.span);
            self.cell(Path::name(named(param)), CellRole::Parameter, loc);
        }
        for out in sig.outs.iter().filter(|o| is_quantity(&o.ty)) {
            let loc = self.w.loc(self.file, out.span);
            self.cell(Path::name(out.name.as_str()), CellRole::Out, loc);
        }
        for _ in 0..stubs {
            let loc = self
                .out
                .cells
                .first()
                .map_or(self.w.loc(self.file, self.w.program.def(def).span), |c| c.loc);
            self.cell(Path::root(), CellRole::Stub, loc);
        }
        let mut complete = true;
        for param in &sig.params {
            let name: Arc<str> = named(param).into();
            let given = values
                .iter()
                .position(|(n, _)| *n == name)
                .map(|i| values.swap_remove(i).1);
            let preset = presets.iter().find(|(n, ..)| *n == name);
            if let Some((_, _, by)) = preset.filter(|_| given.is_none()) {
                self.out.presets.push(Patched {
                    name: Arc::clone(&name),
                    kind: PatchKind::Preset,
                    patch: by.part(At::Whole),
                    by: *by,
                    up: 0,
                });
            }
            let value = if is_quantity(&param.ty) {
                self.quantity_param(def, sig, param, given, preset)
            } else {
                let given = given.or_else(|| preset.map(|(_, v, _)| v.clone()));
                match (given, param.default) {
                    (Some(value), _) => coerce(value, &param.ty),
                    (None, Some(default)) => self.default_value(self.file, def, default, &param.ty),
                    // The front end reports a missing argument.
                    (None, None) => {
                        complete = false;
                        Value::Error
                    }
                }
            };
            self.locals.insert(param.span, value.clone());
            self.out.members.push((name, value));
        }
        complete
    }

    fn quantity_param(
        &mut self,
        def: DefId,
        sig: &ModuleSig,
        param: &ParamSig,
        given: Option<Value>,
        preset: Option<&Preset>,
    ) -> Value {
        let name = param.name.as_deref().unwrap_or("");
        let Some((index, _)) = World::fixed_cell(sig, name) else {
            return Value::Error;
        };
        let cell = CellRef::Own(index);
        let known = match given {
            // The first round of a `resolved` parameter: every value is still open (spec 8.1).
            Some(Value::Later(Phase::Selection)) => {
                self.body.open = true;
                Some(Quantity::ENTIRE)
            }
            Some(value) => {
                if let Some(loc) = self.body.root {
                    self.relate(Some(&Sym::Cell(cell, None).into()), &value, Narrows::Left, loc);
                }
                self.sym(&value).and_then(|s| s.known())
            }
            None => {
                let own = match (preset, param.default) {
                    (Some((_, value, loc)), _) => Some((value.clone(), *loc)),
                    (None, Some(default)) => {
                        let value = self.default_value(self.file, def, default, &param.ty);
                        Some((value, self.w.loc(self.file, param.span)))
                    }
                    (None, None) => None,
                };
                own.and_then(|(value, loc)| {
                    let left = Value::from(Sym::Cell(cell, None));
                    self.relate(Some(&left), &value, Narrows::Left, loc);
                    self.sym(&value).and_then(|s| s.known())
                })
            }
        };
        Sym::Cell(cell, known.map(Arc::new)).into()
    }

    // ---- the body ------------------------------------------------------------------------------------------------------------

    fn module(&mut self, module: &'a ast::Module, sig: &ModuleSig, bench: Option<&Bench>) {
        let mut parts = vec![(self.file, module.body.stmts())];
        let program = self.w.program;
        let files = program.facet_files(self.file).map(|(_, ix)| ix);
        for ix in files.filter(|ix| self.w.signatures.facet_modules.get(ix) == Some(&self.out.module)) {
            parts.push((ix, &program.file(ix).ast.stmts));
        }
        let origin = Bearer::Instance;
        for written in &module.is {
            if let Some(meaning) = self.meaning(written) {
                let loc = self.w.loc(self.file, written.span);
                self.out.meanings.push(super::super::fragment::Stated {
                    meaning: meaning.clone(),
                    on: origin,
                    offer: false,
                    loc,
                });
                self.imply(&meaning, &Value::Object(Path::root()), loc);
            }
        }
        self.ports(module, sig);
        let first_out = self.out.members.len();
        for out in &sig.outs {
            let is_stated =
                module.body.stmts().iter().any(
                    |s| matches!(&s.kind, StmtKind::Out(o) if o.name.span == out.span && o.value.is_some()),
                );
            let value = match World::fixed_cell(sig, &out.name).filter(|(_, param)| !param) {
                Some((index, _)) => Some(Sym::Cell(CellRef::Own(index), None).into()),
                // It may read what the body declares, so its statement gives the value.
                None => (!is_stated).then_some(Value::Later(Phase::Fields)),
            };
            if let Some(value) = &value {
                self.locals.insert(out.span, value.clone());
            }
            let value = value.unwrap_or(Value::Error);
            self.out.members.push((out.name.as_str().into(), value));
        }
        let mut deferred = VecDeque::new();
        let mut blocks: Vec<&'a [Stmt]> = Vec::new();
        for (file, stmts) in parts {
            self.flatten(stmts, file, None, None, &mut deferred);
            blocks.push(stmts);
        }
        self.open_all(deferred, module);
        let mut next = 0;
        while next < self.body.items.len() {
            self.declare(next);
            next += 1;
        }
        for (out, i) in sig.outs.iter().zip(first_out..) {
            if let (Some(value), Some(member)) = (self.locals.get(&out.span), self.out.members.get_mut(i)) {
                member.1 = value.clone();
            }
        }
        for next in 0..self.body.items.len() {
            let Item {
                what,
                file,
                guard,
                ref withs,
            } = self.body.items[next];
            let withs = withs.clone();
            self.placed(file, guard, withs, |s| match what {
                What::Stmt(stmt) => s.effect(stmt),
                What::Expr(e) => s.effect_expr(e),
            });
        }
        if let Some(bench) = bench {
            self.bench(bench);
        }
        let mut kid = 0;
        while kid < self.body.kids.len() {
            self.connect_kid(kid);
            kid += 1;
        }
        self.title(Path::root(), module.title.as_ref());
        self.pending_records();
        self.disconnect();
        self.transform_all();
        self.patch_facts();
        self.check_moves(&blocks);
        self.ask_again();
    }

    fn bench(&mut self, bench: &Bench) {
        let test = bench.test;
        let (Some(module), Some(sig)) = (self.w.module(test), self.w.signatures.modules.get(&test)) else {
            return;
        };
        for param in &sig.params {
            let given = bench.values.iter().find(|(n, _)| param.is(n));
            let value = given.map_or(Value::Error, |(_, v)| v.clone());
            self.locals.insert(param.span, value);
        }
        let first = self.out.assertions.len();
        let code = std::mem::replace(&mut self.body.code, true);
        self.placed(self.w.program.def(test).file, None, None, |s| {
            s.run_effects(module.body.stmts())
        });
        self.body.code = code;
        bench.assertions.replace(self.out.assertions.split_off(first));
    }
    fn ports(&mut self, module: &'a ast::Module, sig: &ModuleSig) {
        for stmt in module.body.stmts().iter().filter(|s| !s.broken) {
            match &stmt.kind {
                StmtKind::Port(port) => {
                    let Some(member) = sig.ports.iter().find(|m| m.span == port.name.span) else {
                        continue;
                    };
                    let present = present(port.record.as_ref());
                    let place = Place {
                        path: Path::name(port.name.name.as_str()),
                        role: PointRole::Port,
                        loc: self.w.loc(self.file, stmt.span),
                        unused: port.unused,
                    };
                    let value = self.make(&member.ty, Some(&port.ty), &present, &place);
                    self.locals.insert(member.span, value.clone());
                    self.out.members.push((member.name.as_str().into(), value));
                }
                StmtKind::PortAll(inner) => {
                    let value = self.eval(inner);
                    let Value::Module(inner) = value.plain() else {
                        continue;
                    };
                    self.ports_of(inner.def, inner.args.clone(), stmt.span);
                }
                _ => {}
            }
        }
    }

    /// `port ..inner`: the ports of the argument, with its own parameters where they decide how many there are.
    fn ports_of(&mut self, def: DefId, args: Vec<(Arc<str>, Value)>, at: Span) {
        if self.w.is_unusable(def) {
            return;
        }
        let inner = elaborate(
            self.w,
            def,
            Args {
                values: args,
                ..Args::default()
            },
        );
        let Some(sig) = self.w.signatures.modules.get(&def) else {
            return;
        };
        self.body.spreads.insert(at);
        let loc = self.w.loc(self.file, at);
        for port in &sig.ports {
            let Some(value) = inner.member(&port.name) else {
                continue;
            };
            let mut copy = Copy {
                body: &inner,
                out: &mut self.out,
                loc,
            };
            let value = value.map_refs(&mut copy);
            self.out.members.push((port.name.as_str().into(), value));
        }
    }

    /// Lists the statements that hold, and registers the names they declare.
    fn flatten(
        &mut self,
        stmts: &'a [Stmt],
        file: FileIx,
        guard: Option<u32>,
        mut withs: Withs<'a>,
        deferred: &mut VecDeque<Item<'a>>,
    ) {
        // Without a block a binding holds in the whole body around it.
        for stmt in stmts.iter().filter(|s| !s.broken) {
            if let StmtKind::With {
                name,
                value,
                body: None,
            } = &stmt.kind
            {
                withs = bind_with(&name.name, value, file, withs);
            }
        }
        for stmt in stmts.iter().filter(|s| !s.broken) {
            let item = Item {
                what: What::Stmt(stmt),
                file,
                guard,
                withs: withs.clone(),
            };
            match &stmt.kind {
                StmtKind::With {
                    name,
                    value,
                    body: Some(body),
                } => {
                    let inner = bind_with(&name.name, value, file, withs.clone());
                    self.flatten(body, file, guard, inner, deferred);
                }
                StmtKind::When { .. } => deferred.push_back(item),
                StmtKind::Expr(e) if is_match_block(e) => deferred.push_back(item),
                StmtKind::Let(l) => {
                    let mut names = Vec::new();
                    super::super::super::program::bound_names(&l.pattern, &mut names);
                    for name in names {
                        self.body.slots.insert(name.span, self.body.items.len());
                    }
                    self.push(item);
                }
                StmtKind::Net(ast::Net { name, .. }) | StmtKind::Out(ast::Out { name, .. }) => {
                    self.body.slots.insert(name.span, self.body.items.len());
                    self.push(item);
                }
                _ => self.push(item),
            }
        }
    }

    fn push(&mut self, item: Item<'a>) {
        self.body.items.push(item);
        self.body.states.push(State::Pending);
    }

    /// Decides the guards of a body. The conditions that ask a query come last, in source order: by then the other
    /// guards have made their instances.
    fn open_all(&mut self, mut deferred: VecDeque<Item<'a>>, module: &'a ast::Module) {
        let mut asking = VecDeque::new();
        loop {
            // A condition may build children, so what patches them has to be there.
            self.collect_patches(module);
            if let Some(item) = deferred.pop_front() {
                self.open_item(item, &mut deferred, &mut asking);
            } else if let Some((item, held)) = asking.pop_front() {
                self.open_asking(item, &held, &mut deferred);
            } else {
                break;
            }
        }
    }

    /// Decides a `when` or `match` and lists the statements that hold.
    fn open_item(
        &mut self,
        item: Item<'a>,
        deferred: &mut VecDeque<Item<'a>>,
        asking: &mut VecDeque<(Item<'a>, Value)>,
    ) {
        let Item {
            what,
            file,
            guard,
            withs,
        } = item;
        let What::Stmt(stmt) = what else { return };
        match &stmt.kind {
            StmtKind::When { condition, body } => {
                let value = self.placed(file, guard, withs.clone(), |s| s.eval(condition));
                let Some(cond) = self.cond(&value) else { return };
                match cond.known() {
                    Some(true) => self.flatten(body, file, guard, withs, deferred),
                    Some(false) => {}
                    None if has_structure(body) => asking.push_back((
                        Item {
                            what,
                            file,
                            guard,
                            withs,
                        },
                        value,
                    )),
                    None => {
                        let index = u32::try_from(self.out.guards.len()).unwrap_or(u32::MAX);
                        self.out.guards.push(Guard {
                            condition: cond,
                            loc: self.w.loc(file, stmt.span),
                            outer: guard,
                        });
                        self.flatten(body, file, Some(index), withs, deferred);
                    }
                }
            }
            StmtKind::Expr(e) => {
                let ExprKind::Match { value, arms } = &e.kind else {
                    return;
                };
                let of = self.placed(file, guard, withs.clone(), |s| s.eval(value));
                let mut asks = false;
                if let Value::Sym(s) = of.plain() {
                    s.queries(&mut |_| asks = true);
                }
                if asks {
                    let item = Item {
                        what,
                        file,
                        guard,
                        withs,
                    };
                    asking.push_back((item, of));
                } else {
                    self.arms(file, guard, withs, (&of, value.span), arms, deferred);
                }
            }
            _ => {}
        }
    }

    /// Lists the statements of the first arm that matches.
    fn arms(
        &mut self,
        file: FileIx,
        guard: Option<u32>,
        withs: Withs<'a>,
        (of, at): (&Value, Span),
        arms: &'a [ast::Arm],
        deferred: &mut VecDeque<Item<'a>>,
    ) {
        for arm in arms {
            match self.placed(file, guard, withs.clone(), |s| s.bind(&arm.pattern, of)) {
                Some(true) => {
                    match &arm.body {
                        ArmBody::Block(stmts) => self.flatten(stmts, file, guard, withs, deferred),
                        ArmBody::Expr(e) => self.push(Item {
                            what: What::Expr(e),
                            file,
                            guard,
                            withs,
                        }),
                    }
                    return;
                }
                Some(false) => {}
                None => {
                    if !of.is_error() {
                        self.placed(file, guard, withs, |s| s.too_late(of, at));
                    }
                    return;
                }
            }
        }
    }

    /// Opens a `when` or `match` with structure that no parameter decides: a query may.
    fn open_asking(&mut self, item: Item<'a>, held: &Value, deferred: &mut VecDeque<Item<'a>>) {
        let Item {
            what: What::Stmt(stmt),
            file,
            guard,
            withs,
        } = item
        else {
            return;
        };
        let (condition, body) = match &stmt.kind {
            StmtKind::When { condition, body } => (condition, body),
            StmtKind::Expr(e) => {
                if let ExprKind::Match { value, arms } = &e.kind {
                    let at = value.span;
                    let of = self.placed(file, guard, withs.clone(), |s| s.early(held.clone(), at));
                    self.arms(file, guard, withs, (&of, at), arms, deferred);
                }
                return;
            }
            _ => return,
        };
        let at = condition.span;
        match self.placed(file, guard, withs.clone(), |s| s.decided(held, at)) {
            Some(true) => self.flatten(body, file, guard, withs, deferred),
            Some(false) => {}
            None => self.placed(file, guard, withs, |s| s.too_late(held, at)),
        }
    }
    fn placed<T>(
        &mut self,
        file: FileIx,
        guard: Option<u32>,
        withs: Withs<'a>,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let guard = std::mem::replace(&mut self.body.guard, guard);
        let withs = std::mem::replace(&mut self.body.withs, withs);
        let out = self.in_file(file, f);
        self.body.withs = withs;
        self.body.guard = guard;
        out
    }

    /// Whether a name is bound, or declared by a statement that can be looked at.
    pub(super) fn knows(&self, span: Span) -> bool {
        self.locals.contains_key(&span) || self.body.slots.contains_key(&span)
    }

    /// The value of a name whose declaration has not been looked at yet.
    pub(super) fn force(&mut self, span: Span) -> Value {
        let Some(&item) = self.body.slots.get(&span) else {
            return Value::Error;
        };
        if self.body.states[item] == State::Running {
            match &mut self.body.asking {
                Some(is_circle) => *is_circle = true,
                None => self.needs_itself(span, item),
            }
        }
        self.declare(item);
        self.locals.get(&span).cloned().unwrap_or(Value::Error)
    }

    /// `elab.cycle` for the declaration `item` of the name at `span`, which is asked for while its value is made.
    fn needs_itself(&mut self, span: Span, item: usize) {
        let name_at = |span: &Span| {
            let text = self.w.program.file(self.body.items[item].file).text.clone();
            text.get(span.start as usize..span.end as usize)
                .unwrap_or("")
                .to_owned()
        };
        let declared = |item: usize| {
            let slot = self.body.slots.iter().find(|(_, i)| **i == item);
            slot.map(|(span, _)| format!("`{}`", name_at(span)))
        };
        let from = self.body.running.iter().position(|i| *i == item).unwrap_or(0);
        let through: Vec<String> = self.body.running[from..]
            .iter()
            .skip(1)
            .filter_map(|i| declared(*i))
            .collect();
        let name = name_at(&span);
        let message = match through.is_empty() {
            true => format!("`{name}` needs itself"),
            false => format!("`{name}` needs itself: over {}", through.join(", ")),
        };
        let loc = self.w.loc(self.body.items[item].file, span);
        let finding = Finding::error(front::ELAB_CYCLE, loc, message);
        if !self.out.findings.contains(&finding) {
            self.out.findings.push(finding);
        }
    }

    pub(super) fn declare(&mut self, index: usize) {
        if self.body.states[index] != State::Pending {
            return;
        }
        self.body.states[index] = State::Running;
        self.body.running.push(index);
        let Item {
            what,
            file,
            guard,
            ref withs,
        } = self.body.items[index];
        let withs = withs.clone();
        if let What::Stmt(stmt) = what {
            let code = std::mem::replace(&mut self.body.code, false);
            self.placed(file, guard, withs, |s| match &stmt.kind {
                StmtKind::Net(net) => {
                    let value = s.net(stmt, net);
                    s.locals.insert(net.name.span, value);
                }
                StmtKind::Let(l) => {
                    let value = s.let_value(stmt, l);
                    s.bind(&l.pattern, &value);
                }
                StmtKind::Out(out) => s.out_value(out),
                _ => {}
            });
            self.body.code = code;
        }
        self.body.running.pop();
        self.body.states[index] = State::Done;
    }

    /// The value of an `out` that is no quantity; one that is has a field, which its statement narrows.
    fn out_value(&mut self, out: &'a ast::Out) {
        let sig = self.w.signatures.modules.get(&self.out.module);
        let Some(of) = sig.and_then(|s| s.outs.iter().find(|o| o.span == out.name.span)) else {
            return;
        };
        if let Some(e) = out.value.as_ref().filter(|_| !is_quantity(&of.ty)) {
            let value = self.eval(e);
            self.locals.insert(of.span, coerce(value, &of.ty));
        }
    }

    fn net(&mut self, stmt: &'a Stmt, net: &'a ast::Net) -> Value {
        let sig = self.w.signatures.modules.get(&self.out.module);
        let known = sig
            .and_then(|s| s.nets.iter().find(|m| m.span == net.name.span))
            .map(|m| m.ty.clone());
        let ty = known.or_else(|| match &net.ty {
            Some(written) => self.point_type(written),
            None => sig.and_then(|s| s.kind.as_ref()?.net).map(Ty::Net),
        });
        let path = Path::name(net.name.name.as_str());
        self.claim(&path, stmt.span);
        let place = Place {
            path,
            role: PointRole::Net,
            loc: self.w.loc(self.file, stmt.span),
            unused: false,
        };
        let present = present(net.record.as_ref());
        ty.map_or(Value::Error, |ty| {
            self.make(&ty, net.ty.as_ref(), &present, &place)
        })
    }

    /// The type of a net in a guard, which no signature lists.
    fn point_type(&self, written: &ast::TypeExpr) -> Option<Ty> {
        match &written.kind {
            ast::TypeKind::Path { path, .. } => {
                let def = self
                    .w
                    .declared(self.file, super::super::super::Space::Value, path)?;
                match self.w.program.def(def).kind {
                    DefKind::Connection => Some(Ty::Net(def)),
                    DefKind::Interface => Some(Ty::Interface(def)),
                    _ => None,
                }
            }
            ast::TypeKind::List { element, .. } => Some(Ty::list(self.point_type(element)?)),
            ast::TypeKind::Map { value, .. } => Some(Ty::Map(
                super::TyKey::Of(Arc::new(Ty::Any)),
                Arc::new(self.point_type(value)?),
            )),
            _ => None,
        }
    }

    // ---- lets -------------------------------------------------------------------------------------------------------------------------

    pub(super) fn let_value(&mut self, stmt: &'a Stmt, l: &'a Let) -> Value {
        let path = match &l.pattern.kind {
            PatternKind::Name(path) => path.last().map(|n| Path::name(n.name.as_str())),
            PatternKind::Indexed { name, keys } => {
                let mut values: Vec<Value> = keys.iter().map(|k| self.eval(k)).collect();
                let key = if values.len() == 1 {
                    values.remove(0)
                } else {
                    Value::Tuple(values.into())
                };
                self.w
                    .key(&key)
                    .map(|key| Path::name(name.name.as_str()).key(key))
            }
            _ => None,
        };
        let path = path.map(|p| self.made_path(p));
        let call = instance_call(&l.value).filter(|call| !self.is_finished() && self.makes_instance(l, call));
        let Some(path) = path else {
            if let Some(e) = self.bundle_in(&l.value) {
                let message =
                    "a bundle that is written out needs a name for its nets: bind it with a `let` of its own";
                self.report(
                    super::super::super::codes::ELAB_ANONYMOUS_INSTANCE,
                    e.span,
                    message,
                );
                self.bind(&l.pattern, &Value::Error);
                return Value::Error;
            }
            return self.plain_let(l);
        };
        if let Some(call) = call {
            return self.instances(stmt, l, call, &path);
        }
        if let Some(value) = self.assign(l, &path) {
            return value;
        }
        let outer = self.path.replace(path.clone());
        let in_place = std::mem::take(&mut self.in_place);
        let value = self.plain_let(l);
        self.in_place = in_place;
        self.path = outer;
        let value = self.bound_facts(&value, &path);
        if self.body.code {
            self.pending_records();
            let loc = self.w.loc(self.file, stmt.span);
            self.emit(&value, loc);
        }
        value
    }

    /// A bundle that is written out in the initializer of a pattern.
    fn bundle_in<'e>(&self, e: &'e Expr) -> Option<&'e Expr> {
        match &e.kind {
            ExprKind::Tuple(items) | ExprKind::List(items) => items.iter().find_map(|e| self.bundle_in(e)),
            ExprKind::With { update: false, .. } => {
                matches!(self.w.ty(self.file, e.id), Some(Ty::Interface(_))).then_some(e)
            }
            _ => None,
        }
    }
    fn makes_instance(&self, l: &Let, call: &Expr) -> bool {
        let instance = |ty: Option<&Ty>| matches!(ty, Some(Ty::Instance(_) | Ty::AnyInstance));
        let ty = self.w.ty(self.file, call.id);
        // A module value called in the initializer of a collection has the type of the module.
        instance(ty) || instance(self.w.ty(self.file, l.value.id)) || matches!(ty, Some(Ty::Module(_)))
    }

    fn instances(&mut self, stmt: &'a Stmt, l: &'a Let, call: &'a Expr, path: &Path) -> Value {
        let mut record = None;
        let mut at = &l.value;
        loop {
            match &at.kind {
                ExprKind::With { base, record: r, .. } => {
                    record = Some(r);
                    at = base;
                }
                ExprKind::Because { value, .. } | ExprKind::Prefer { value, .. } => at = value,
                _ => break,
            }
        }
        if self.w.is_wrong(call.span) {
            self.no_instance(record);
            return Value::Error;
        }
        let add = |s: &mut Self, path: Path, index| {
            if !s.step(stmt.span) || !s.claim(&path, stmt.span) {
                return Value::Error;
            }
            let child = s.body.kids.len();
            s.body.kids.push(Kid {
                path,
                stmt: s.w.loc(s.file, stmt.span),
                call,
                record,
                index,
                file: s.file,
                guard: s.body.guard,
                withs: s.body.withs.clone(),
                sealed: l.sealed,
                state: State::Pending,
                connected: false,
                module: None,
                body: None,
                given: Vec::new(),
                known: None,
                fitted: true,
                style: None,
                made: s.made_by(),
                patched: Vec::new(),
                inside: Vec::new(),
                from: 0,
                touched: Vec::new(),
                said: transforms::Said::default(),
                written: false,
            });
            if s.body.code {
                s.build(child);
                s.connect_kid(child);
            }
            Value::Instance(u32::try_from(child).unwrap_or(u32::MAX))
        };
        let Some(written) =
            l.ty.as_ref()
                .filter(|ty| super::points::element_type(ty).is_some())
        else {
            return add(self, path.clone(), None);
        };
        let Some((keys, keyed)) = self.keys(written) else {
            self.no_instance(record);
            return Value::Error;
        };
        let of = self.key_type(written);
        let keys = Rc::new(keys);
        let items = keys.iter().map(|key| {
            let index = (written.span, self.w.key_value(key, of.as_ref()), Rc::clone(&keys));
            (key.clone(), add(self, path.key(key.clone()), Some(index)))
        });
        Value::collection(items.collect(), keyed)
    }

    fn key_type(&self, written: &ast::TypeExpr) -> Option<Ty> {
        let ast::TypeKind::Map { key, .. } = &written.kind else {
            return Some(Ty::Int);
        };
        match &**key {
            ast::MapKey::Type(ty) => match &ty.kind {
                ast::TypeKind::Path { path, .. } => {
                    let def = self
                        .w
                        .declared(self.file, super::super::super::Space::Value, path)?;
                    Some(Ty::Enum(def, Arc::from([])))
                }
                _ => None,
            },
            ast::MapKey::Keys(e) => match self.w.ty(self.file, e.id) {
                Some(Ty::List(t)) => Some((**t).clone()),
                _ => None,
            },
        }
    }

    /// A value per key, where the type is a collection and the initializer is none.
    pub(super) fn typed_let(&mut self, l: &'a Let, written: &'a ast::TypeExpr) -> Value {
        let collection = |ty: Option<&Ty>| {
            matches!(
                ty.map(Ty::plain),
                Some(Ty::List(_) | Ty::Map(..) | Ty::Set(_) | Ty::Any | Ty::Pattern) | None
            )
        };
        let each =
            super::points::element_type(written).is_some() && !collection(self.w.ty(self.file, l.value.id));
        if !each {
            let quantity = matches!(self.w.ty(self.file, l.value.id), Some(Ty::Int))
                && !matches!(&written.kind, ast::TypeKind::Path { path, .. } if path.last().is_some_and(|n| n.name == "Int"));
            let value = self.eval(&l.value);
            // `let x: Ratio = 1`: the type makes the whole number a quantity.
            return match (&value, quantity) {
                (Value::Int(i), true) => Quantity::point(*i).into(),
                _ => value,
            };
        }
        let Some((keys, keyed)) = self.keys(written) else {
            return Value::Error;
        };
        let of = self.key_type(written);
        let path = self.path.clone();
        let items = keys.into_iter().map(|key| {
            self.locals
                .insert(written.span, self.w.key_value(&key, of.as_ref()));
            self.path = path.as_ref().map(|p| p.key(key.clone()));
            (key, self.eval(&l.value))
        });
        let items = items.collect();
        self.path = path;
        Value::collection(items, keyed)
    }

    /// Facts bound by a `let` are known by its name.
    fn bound_facts(&self, value: &Value, path: &Path) -> Value {
        match value {
            Value::Struct(s) if self.w.facet(s.def).is_some() => Value::Fact(path.clone(), Arc::clone(s)),
            Value::List(items) => {
                let items = items.iter().enumerate();
                Value::List(
                    items
                        .map(|(i, v)| self.bound_facts(v, &path.key(Key::index(i))))
                        .collect(),
                )
            }
            Value::Map(entries) => {
                let entries = entries.iter();
                Value::Map(
                    entries
                        .map(|(k, v)| (k.clone(), self.bound_facts(v, &path.key(k.clone()))))
                        .collect(),
                )
            }
            v => v.clone(),
        }
    }

    // ---- children -----------------------------------------------------------------------------------------------------------------------

    pub(super) fn child_path(&self, child: u32) -> Option<Path> {
        Some(self.body.kids.get(child as usize)?.path.clone())
    }

    pub(super) fn point_path(&self, point: PointRef) -> Option<Path> {
        match point {
            PointRef::Own(i) => self.out.points.get(i as usize).map(|p| p.path.clone()),
            PointRef::Child(child, i) => {
                let kid = self.body.kids.get(child as usize)?;
                Some(kid.path.join(&kid.body.as_ref()?.points.get(i as usize)?.path))
            }
        }
    }

    pub(super) fn kind_of(&self, point: PointRef) -> Option<DefId> {
        match point {
            PointRef::Own(i) => self.out.points.get(i as usize).map(|p| p.kind),
            PointRef::Child(child, i) => {
                let body = self.body.kids.get(child as usize)?.body.as_ref()?;
                body.points.get(i as usize).map(|p| p.kind)
            }
        }
    }

    /// Reads a finished instance from outside, by its own references. `code` is what will be read; it stands for the
    /// calls of the children, which are built and not called again.
    pub(in super::super) fn reading<'w>(
        w: &'w World<'a>,
        file: FileIx,
        code: &'a Expr,
        of: &Fragment,
    ) -> Eval<'a, 'w> {
        let mut eval = Eval::new(w, file, Some(of.module));
        eval.out.points.clone_from(&of.points);
        eval.out.cells.clone_from(&of.cells);
        for child in &of.children {
            let body = (!child.broken).then(|| Arc::clone(&child.body));
            eval.body.kids.push(built(
                child.path.clone(),
                child.loc,
                code,
                file,
                child.module,
                body,
            ));
        }
        eval
    }

    /// Puts an instance beside the children.
    pub(in super::super) fn beside(
        &mut self,
        path: Path,
        code: &'a Expr,
        of: &Arc<Fragment>,
        fitted: bool,
    ) -> Value {
        let child = u32::try_from(self.body.kids.len()).unwrap_or(u32::MAX);
        let loc = self.w.loc(self.file, code.span);
        let mut kid = built(path, loc, code, self.file, of.module, Some(Arc::clone(of)));
        kid.fitted = fitted;
        self.body.kids.push(kid);
        Value::Instance(child)
    }

    /// A fact as the instance `by`, which stands beside the children, states it.
    pub(in super::super) fn fact_beside(&mut self, by: &Value, fact: &Fact) -> Value {
        let Value::Instance(child) = by else {
            return Value::Error;
        };
        let Some(kid) = self.body.kids.get(*child as usize) else {
            return Value::Error;
        };
        let Some(body) = &kid.body else {
            return Value::Error;
        };
        let mut up = Up {
            child: *child,
            path: kid.path.clone(),
            body,
        };
        Value::Fact(kid.path.clone(), Arc::new(fact.value.map_refs(&mut up)))
    }
    /// Puts a connection point beside the own ones.
    pub(in super::super) fn point_beside(&mut self, path: Path, kind: DefId, loc: Loc) -> Value {
        let point = u32::try_from(self.out.points.len()).unwrap_or(u32::MAX);
        self.out.points.push(Point {
            path,
            kind,
            role: PointRole::Net,
            loc,
            unused: false,
        });
        Value::Point(PointRef::Own(point))
    }
    /// Runs `f` where the call of a child stands, with its `index`.
    fn at_kid<T>(&mut self, child: usize, f: impl FnOnce(&mut Self) -> T) -> T {
        let kid = &self.body.kids[child];
        let (file, guard, withs) = (kid.file, kid.guard, kid.withs.clone());
        // Another element of the collection may be the one that asks for this one.
        let index = kid.index.as_ref().map(|(span, value, _)| (*span, value.clone()));
        let outer = index.map(|(span, value)| (span, self.locals.insert(span, value)));
        let out = self.placed(file, guard, withs, f);
        if let Some((span, Some(value))) = outer {
            self.locals.insert(span, value);
        }
        out
    }

    /// The module a child is an instance of, with the arguments a module value brought along.
    pub(super) fn kid_module(&mut self, child: usize) -> Option<Called> {
        if let Some(module) = &self.body.kids[child].module {
            return module.clone();
        }
        let ExprKind::Call { callee, .. } = &self.body.kids[child].call.kind else {
            return None;
        };
        let value = self.at_kid(child, |s| s.eval(callee));
        let module = match value.plain() {
            Value::Module(m) => Some((m.def, m.args.clone())),
            _ => None,
        };
        self.body.kids[child].module = Some(module.clone());
        module
    }

    pub(super) fn child_member(&mut self, child: u32, name: &str) -> Value {
        let at = child as usize;
        let Some((def, _)) = self.kid_module(at) else {
            return Value::Error;
        };
        let Some(sig) = self.w.signatures.modules.get(&def).cloned() else {
            return Value::Error;
        };
        let field = World::fixed_cell(&sig, name);
        if let Some((index, false)) = field {
            return Sym::Cell(CellRef::Child(child, index), None).into();
        }
        let kid = &self.body.kids[at];
        if kid.body.is_none()
            && let Some((_, value)) = kid.known.iter().flatten().find(|(n, _)| **n == *name)
        {
            return value.clone();
        }
        if self.body.kids[at].state == State::Pending {
            self.build(at);
        }
        let kid = &self.body.kids[at];
        if let Some(body) = &kid.body {
            if let Some(value) = body.member(name) {
                let mut up = Up {
                    child,
                    path: kid.path.clone(),
                    body,
                };
                return value.map_refs(&mut up);
            }
        } else {
            return match field {
                // Asked for by its own arguments.
                Some((index, _)) if kid.state == State::Running => {
                    Sym::Cell(CellRef::Child(child, index), None).into()
                }
                _ if kid.state == State::Running => Value::Later(Phase::Fields),
                _ => Value::Error,
            };
        }
        match name {
            "fitted" => Value::Bool(kid.fitted),
            "name" => Value::text(kid.path.to_string()),
            // Where the part stands, its placement says.
            "courtyard" | "center" | "origin" => Value::Kernel(Arc::new(super::super::value::KernelCall {
                def: None,
                name: name.into(),
                args: vec![("of".into(), Value::Instance(child))],
            })),
            _ => {
                let path = kid.path.child(name);
                Value::Object(self.moved_path(path))
            }
        }
    }

    /// Elaborates a child with its arguments.
    pub(super) fn build(&mut self, child: usize) {
        if self.body.kids[child].state != State::Pending {
            return;
        }
        self.body.kids[child].state = State::Running;
        let body = self.at_kid(child, |s| s.build_here(child));
        if let Some(body) = &body
            && body.steps > 0
        {
            self.steps = self.steps.saturating_add(body.steps);
            let at = self.body.kids[child].call.span;
            if self.steps >= self.budget() {
                self.steps = self.budget() - 1;
                self.at_kid(child, |s| s.step(at));
            }
        }
        if body.is_none() {
            let path = self.body.kids[child].path.clone();
            let all = self.patches_at(child);
            self.answer_all(&path, &all);
        }
        self.body.kids[child].body = body;
        self.body.kids[child].state = State::Done;
        self.check_fitted(child);
    }

    /// The arguments of the call of a `let`, over those its module value brought along.
    fn written_args(&mut self, call: &'a Expr, bound: Vec<(Arc<str>, Value)>) -> Option<Vec<Given>> {
        let ExprKind::Call { args: written, .. } = &call.kind else {
            return None;
        };
        let given = |s: &Self, name, value, at| Given {
            name,
            value,
            loc: s.w.loc(s.file, at),
            up: 0,
        };
        let mut out: Vec<Given> = bound
            .into_iter()
            .map(|(name, value)| given(self, name, value, call.span))
            .collect();
        for arg in written {
            let name: Arc<str> = arg.name.as_ref()?.name.as_str().into();
            let value = self.eval(&arg.value);
            out.retain(|g| g.name != name);
            out.push(given(self, name, value, arg.value.span));
        }
        Some(out)
    }

    fn build_here(&mut self, child: usize) -> Option<Arc<Fragment>> {
        let index = u32::try_from(child).ok()?;
        let (def, bound) = self.kid_module(child)?;
        if self.w.is_unusable(def) {
            self.fail(child);
            return None;
        }
        let (call, path, let_loc) = {
            let kid = &self.body.kids[child];
            (kid.call, kid.path.clone(), kid.stmt)
        };
        if !self.body.kids[child].written {
            let given = self.written_args(call, bound)?;
            self.body.kids[child].given = given;
        }
        let patches = self.patches_at(child);
        // A transform that calls again has the last word.
        if self.body.kids[child].body.is_none() {
            self.patch_child(child, &patches);
        }
        self.body.kids[child].written = true;
        // A patch may have put another module here.
        let (def, _) = self.kid_module(child)?;
        if self.w.is_unusable(def) {
            self.fail(child);
            return None;
        }
        let sig = self.w.signatures.modules.get(&def)?.clone();
        let given = self.body.kids[child].given.clone();
        let call_loc = self.w.loc(self.file, call.span);
        let mut down = Down {
            first_cell: World::fixed_cells(&sig),
            ..Down::default()
        };
        let mut args = Args::default();
        let mut said = transforms::Said::default();
        // What the caller states about the fields of the child, once it exists.
        let mut stated: Vec<(u32, Value, Loc, u32)> = Vec::new();
        for param in &sig.params {
            let Some(name) = param.name.as_deref() else {
                continue;
            };
            let mut value = given
                .iter()
                .find(|g| *g.name == *name)
                .map(|g| (g.value.clone(), g.loc, g.up));
            if value.is_none() && param.ambient {
                value = self.ambient(name).map(|v| (v, call_loc, 0));
                if value.is_none() && param.default.is_none() && !sig.presets.iter().any(|p| p == name) {
                    let message = format!(
                        "nothing binds `{name}` here; give it as an argument or with `with {name}: ..`"
                    );
                    self.report(codes::AMBIENT_UNBOUND, call.span, message);
                    self.fail(child);
                    return None;
                }
            }
            let Some((value, at, up)) = value else {
                // The front end reports a missing argument.
                let open = param.default.is_some()
                    || is_quantity(&param.ty)
                    || sig.presets.iter().any(|p| p == name);
                if !open {
                    self.fail(child);
                    return None;
                }
                continue;
            };
            if value.is_error() {
                self.fail(child);
                return None;
            }
            let value = coerce(value, &param.ty);
            if !is_quantity(&param.ty) {
                // What a patch from elsewhere gives counts at the call.
                let asked = at.span(self.w.program);
                let here = asked.file == call.span.file;
                let value = self.early(value, if here { asked } else { call.span });
                args.values.push((name.into(), value.plain().map_refs(&mut down)));
                continue;
            }
            let Some(s) = self.sym(&value) else {
                self.fail(child);
                return None;
            };
            let (cell, _) = World::fixed_cell(&sig, name)?;
            let mut known = s.known();
            if param.resolved && known.is_none() {
                let place = path.child(name);
                known = self.body.resolved.get(&place).cloned();
                said.resolved.push(Resolved {
                    path: place,
                    argument: s,
                    loc: let_loc,
                });
                args.values.push((
                    name.into(),
                    known.map_or(Value::Later(Phase::Selection), Value::from),
                ));
            } else {
                args.values.push((
                    name.into(),
                    known.map_or(Value::Later(Phase::Fields), Value::from),
                ));
            }
            stated.push((cell, value, at, up));
        }
        for (name, value) in self.ambient_bindings() {
            args.ambient.push((name, value.map_refs(&mut down)));
        }
        let part = self.w.is_component(def);
        let steps = self.steps_at(child);
        for p in patches.iter().chain(&steps) {
            if let Some(below) = p.below(&path, part, &mut down) {
                let sealed = self.is_sealed(child, p, &patches);
                args.patches.push(Patch { sealed, ..below });
            }
        }
        args.patches.extend(self.body.kids[child].inside.iter().cloned());
        args.stubs = down
            .points
            .iter()
            .map(|p| self.kind_of(*p))
            .collect::<Option<_>>()?;
        args.stub_cells = u32::try_from(down.cells.len()).ok()?;
        for (at, value) in &self.body.resolved {
            if let Some(below) = at.below(&path) {
                args.resolved.insert(below, value.clone());
            }
        }
        let body = self.w.fragment(def, args);
        let reads = body.reads.iter().map(|(p, h)| (p.clone(), *h));
        self.out.reads.extend(reads);
        if let Some(refused) = &body.refused {
            let mut finding = Finding::clone(refused);
            finding.loc = self.w.loc(self.file, call.span);
            self.out.findings.push(finding);
            self.fail(child);
            return None;
        }
        let (first_relation, first_wish) = (self.out.relations.len(), self.out.preferences.len());
        for (cell, value, loc, up) in &stated {
            let left = Value::from(Sym::Cell(CellRef::Child(index, *cell), None));
            let first = self.out.relations.len();
            self.relate(Some(&left), value, Narrows::Left, *loc);
            self.out.relations[first..].iter_mut().for_each(|r| r.up = *up);
        }
        said.relations = self.out.relations.split_off(first_relation);
        said.preferences = self.out.preferences.split_off(first_wish);
        // Structure of the child that hangs on an argument without a phase-1 value.
        for need in &body.needs {
            if let Some((_, value, at, _)) = stated.iter().find(|(cell, ..)| cell == need) {
                self.too_late_at(value, *at);
            }
        }
        let loc = self.w.loc(self.file, call.span);
        for (i, point) in down.points.iter().enumerate() {
            said.links.push(Link {
                a: *point,
                b: PointRef::Child(index, u32::try_from(i).unwrap_or(u32::MAX)),
                loc,
            });
        }
        for (i, cell) in down.cells.iter().enumerate() {
            let stub = down.first_cell + u32::try_from(i).unwrap_or(u32::MAX);
            said.joins.push((*cell, CellRef::Child(index, stub), loc));
        }
        self.body.kids[child].said = said;
        Some(body)
    }

    /// A `let` whose call has an error creates no instance; the points it names count as matched.
    fn fail(&mut self, child: usize) {
        self.no_instance(self.body.kids[child].record);
    }

    fn no_instance(&mut self, record: Option<&'a Record>) {
        let Some(record) = record else { return };
        let before = self.out.findings.len();
        for entry in &record.entries {
            let value = match &entry.kind {
                EntryKind::Named { value, .. } | EntryKind::Keyed { value, .. } => value,
                EntryKind::Value(value) => value,
                _ => continue,
            };
            if !matches!(value.kind, ExprKind::Nc | ExprKind::Record(_)) {
                let value = self.eval(value);
                self.name_broken(&[value]);
            }
        }
        self.out.findings.truncate(before);
    }

    /// The value of the innermost `with` around the statement at hand, then outward along the instance tree.
    fn ambient(&mut self, name: &str) -> Option<Value> {
        let mut at = self.body.withs.clone();
        while let Some(with) = at {
            if with.name == name {
                if let Some(value) = &*with.found.borrow() {
                    return Some(value.clone());
                }
                let value = self.placed(with.file, None, with.outer.clone(), |s| s.eval(with.value));
                *with.found.borrow_mut() = Some(value.clone());
                return Some(value).filter(|v| !v.is_error());
            }
            at = with.outer.clone();
        }
        let found = self.body.ambient.iter().find(|(n, _)| **n == *name);
        found.map(|(_, v)| v.clone())
    }

    fn ambient_bindings(&mut self) -> Vec<(Arc<str>, Value)> {
        let mut names: BTreeSet<Arc<str>> = self.body.ambient.iter().map(|(n, _)| Arc::clone(n)).collect();
        let mut at = self.body.withs.as_ref();
        while let Some(with) = at {
            names.insert(with.name.into());
            at = with.outer.as_ref();
        }
        names.retain(|n| self.w.is_ambient(n));
        names
            .into_iter()
            .filter_map(|n| self.ambient(&n).map(|v| (n, v)))
            .collect()
    }

    fn connect_kid(&mut self, child: usize) {
        if std::mem::replace(&mut self.body.kids[child].connected, true) {
            return;
        }
        self.build(child);
        let kid = &self.body.kids[child];
        let (Some(record), Some(_)) = (kid.record, &kid.body) else {
            return;
        };
        let index = u32::try_from(child).unwrap_or(u32::MAX);
        self.at_kid(child, |s| s.port_block(index, record));
    }

    fn port_block(&mut self, child: u32, record: &'a Record) {
        let def = self.kid_module(child as usize).map(|(def, _)| def);
        let ports = def
            .and_then(|d| self.w.signatures.modules.get(&d))
            .map_or(Vec::new(), |s| s.ports.clone());
        for entry in &record.entries {
            let loc = self.w.loc(self.file, entry.span);
            let (target, value) = match &entry.kind {
                EntryKind::Rest => {
                    let Some(body) = &self.body.kids[child as usize].body else {
                        return;
                    };
                    let points = body
                        .points
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| p.role == PointRole::Port);
                    let points: Vec<u32> = points.filter_map(|(i, _)| u32::try_from(i).ok()).collect();
                    let rest = points
                        .into_iter()
                        .map(|i| Match::Rest(PointRef::Child(child, i), loc));
                    self.out.matches.extend(rest);
                    continue;
                }
                EntryKind::Keyed { key, value } => {
                    for port in &ports {
                        let member = self.child_member(child, &port.name);
                        self.locals.insert(port.span, member);
                    }
                    (self.eval(key), value)
                }
                _ => match super::named_entry(entry) {
                    Some((name, value)) => {
                        let known = self.body.kids[child as usize]
                            .body
                            .as_ref()
                            .is_some_and(|b| b.member(name).is_some());
                        let target = if known {
                            self.child_member(child, name)
                        } else {
                            Value::Error
                        };
                        (target, value)
                    }
                    None => continue,
                },
            };
            // An interface written in place is the port's: `u.pwr`, and no nets of the module around it.
            let port = super::named_entry(entry).map(|(name, _)| name);
            let of_port = self
                .child_path(child)
                .zip(port)
                .map(|(path, name)| path.child(name));
            let outer = std::mem::replace(&mut self.path, of_port);
            let in_place = std::mem::replace(&mut self.in_place, true);
            self.join_port(child, &target, value, loc, entry.span);
            self.in_place = in_place;
            self.path = outer;
        }
    }

    /// Joins a port of a child; in the port block of a collection an operand with one element per key gives this
    /// child's element.
    fn join_port(&mut self, child: u32, target: &Value, e: &'a Expr, loc: Loc, at: Span) {
        let index = self.body.kids[child as usize].index.clone();
        let (Some((_, key, keys)), false) = (index, matches!(e.kind, ExprKind::Nc)) else {
            return self.join(target, e, loc, at);
        };
        if let ExprKind::Record(record) = &e.kind {
            let listed = keys.iter().enumerate().all(|(i, k)| *k == Key::index(i));
            if listed || super::chain::is_block(record, target) {
                return self.join(target, e, loc, at);
            }
            let found = self.entry_of(record, &key, &keys, at);
            match found {
                Some(value) => self.join(target, value, loc, value.span),
                None => self.name_broken(std::slice::from_ref(target)),
            }
            return;
        }
        let value = self.eval(e);
        if super::points::depth(&value) <= super::points::depth(target) {
            self.connect(target, &value, loc, at);
            return;
        }
        let items = value.elements().unwrap_or_default();
        let positional = matches!(value.plain(), Value::List(_));
        let of_list = keys.iter().enumerate().all(|(i, k)| *k == Key::index(i));
        let same = items.len() == keys.len() && items.iter().zip(keys.iter()).all(|((a, _), b)| a == b);
        if !same || positional != of_list {
            let message = format!(
                "{} instances and {} connection points: the keys differ",
                keys.len(),
                items.len()
            );
            self.report(codes::BROADCAST_KEYS, at, message);
            self.name_broken(&[value, target.clone()]);
            return;
        }
        let key = self.w.key(&key);
        if let Some((_, item)) = items.iter().find(|(k, _)| Some(k) == key.as_ref()) {
            self.connect(target, item, loc, at);
        }
    }

    pub(super) fn pending_records(&mut self) {
        while let Some((value, record, file)) = self.body.later_records.pop() {
            self.in_file(file, |s| s.narrow(&value, record));
        }
    }

    // ---- effects of statements ---------------------------------------------------------------------------------------------------------------

    /// What a statement states, once its names are declared.
    pub(super) fn effect(&mut self, stmt: &'a Stmt) {
        let loc = self.w.loc(self.file, stmt.span);
        match &stmt.kind {
            StmtKind::Port(port) => {
                let sig = self.w.signatures.modules.get(&self.out.module);
                let span = sig
                    .and_then(|s| s.ports.iter().find(|m| m.span == port.name.span))
                    .map(|m| m.span);
                let Some(value) = span.and_then(|s| self.locals.get(&s).cloned()) else {
                    return;
                };
                self.title(Path::name(port.name.name.as_str()), port.attach.title.as_ref());
                self.state(&value, &port.attach, None);
                if let Some(record) = &port.record {
                    self.narrow(&value, record);
                }
            }
            StmtKind::Net(net) => {
                let value = self.locals.get(&net.name.span).cloned().unwrap_or(Value::Error);
                self.title(Path::name(net.name.name.as_str()), net.attach.title.as_ref());
                self.state(&value, &net.attach, None);
                if let Some(record) = &net.record {
                    self.narrow(&value, record);
                }
            }
            StmtKind::Let(l) => {
                let PatternKind::Name(path) = &l.pattern.kind else {
                    return;
                };
                let Some(name) = path.last() else { return };
                if let Some(value) = self.locals.get(&name.span).cloned() {
                    self.emit(&value, loc);
                }
            }
            StmtKind::Connect(points) => {
                let values: Vec<Value> = points.iter().map(|p| self.eval(p)).collect();
                if values.iter().any(Value::is_error) {
                    self.name_broken(&values);
                    return;
                }
                // Through one of its own points, so that all of them are joined directly.
                let own = |v: &Value| matches!(points_of(v).first(), Some(PointRef::Own(_)));
                let hub = values.iter().position(own).unwrap_or(0);
                for (i, value) in values.iter().enumerate() {
                    if i != hub && !self.connect(&values[hub], value, loc, stmt.span) {
                        self.name_broken(&values);
                        return;
                    }
                }
            }
            StmtKind::Chain(links) => self.chain(links),
            StmtKind::Assert(e) => {
                let value = self.eval(e);
                if let Some(condition) = self.cond(&value) {
                    let because = match &value {
                        Value::Noted(noted) => noted.because.clone(),
                        _ => None,
                    };
                    self.out.assertions.push(Assertion {
                        condition,
                        because,
                        loc,
                        guard: self.body.guard,
                    });
                }
            }
            StmtKind::Out(out) => {
                self.title(Path::name(out.name.name.as_str()), out.title.as_ref());
                let Some(e) = &out.value else { return };
                let sig = self.w.signatures.modules.get(&self.out.module);
                if let Some((index, false)) = sig.and_then(|s| World::fixed_cell(s, &out.name.name)) {
                    let value = self.eval(e);
                    let left = Value::from(Sym::Cell(CellRef::Own(index), None));
                    self.relate(Some(&left), &value, Narrows::Left, loc);
                }
            }
            StmtKind::Relation(relation) => self.relation(relation, stmt.span),
            StmtKind::Expr(e) => self.effect_expr(e),
            StmtKind::Gen(body) => {
                let code = std::mem::replace(&mut self.body.code, true);
                self.run_effects(body);
                self.body.code = code;
            }
            // Patches, transforms and moves apply to the finished fragment.
            _ => {}
        }
    }

    fn effect_expr(&mut self, e: &'a Expr) {
        let value = self.eval(e);
        self.note_kept(&value);
        let loc = self.w.loc(self.file, e.span);
        self.emit(&value, loc);
    }

    /// Adds the facts of a value to the design (spec 8.8).
    pub(super) fn emit(&mut self, value: &Value, loc: Loc) {
        if self.finds(value, loc) {
            return;
        }
        let (identity, fact) = match value {
            Value::List(items) => return items.iter().for_each(|v| self.emit(v, loc)),
            Value::Map(entries) => return entries.iter().for_each(|(_, v)| self.emit(v, loc)),
            Value::Fact(path, s) => (Identity::Named(path.clone()), s),
            Value::Struct(s) => {
                let site = s.site.clone().unwrap_or_else(|| {
                    Arc::new(Site {
                        function: self.w.name(s.def).into(),
                        subject: None,
                        keys: Vec::new(),
                        element: None,
                    })
                });
                (Identity::Site(site), s)
            }
            _ => return,
        };
        let Some(facet) = self.w.facet(fact.def) else {
            return;
        };
        // A fact of the facet `any` belongs to the facet of the file that states it.
        let facet = match self.w.program.file(self.file).facet {
            Some((file, _)) if facet == "any" => file.name(),
            _ => facet,
        };
        let named = matches!(identity, Identity::Named(_));
        let purpose = self
            .w
            .is_std(fact.def, "design", "Purpose")
            .then(|| Arc::new(identity.clone()));
        let emitted = self.out.facts.emit(Fact {
            identity,
            facet: facet.into(),
            value: Arc::clone(fact),
            loc,
            guard: self.body.guard,
            patched: Vec::new(),
            by: self.body.by.clone(),
            meaning: self.body.meaning.clone(),
        });
        if let (Ok(()), Some(purpose)) = (&emitted, purpose) {
            self.imply_purpose(fact, purpose, loc);
        }
        // The same meaning stated on two points of one net says one thing twice.
        // A name is bound once: a fact that comes with its name again is the same one, passed on.
        if named {
            return;
        }
        if let (Err(first), None) = (emitted, self.body.origin) {
            self.out.repeated.push((loc, first));
        }
    }

    // ---- findings ------------------------------------------------------------------------------------------------------------------------------------

    /// Reports a value that structure needs earlier than it is known, here or at the argument that brought it.
    pub(super) fn too_late(&mut self, value: &Value, at: Span) {
        let loc = self.w.loc(self.file, at);
        self.too_late_at(value, loc);
    }

    fn too_late_at(&mut self, value: &Value, at: Loc) {
        let noted = std::mem::take(&mut self.body.noted);
        if self.body.open || noted && matches!(value.plain(), Value::Later(_)) {
            return;
        }
        self.body.note_needs(value);
        if std::mem::take(&mut self.body.noted) {
            return;
        }
        let phase = match value.plain() {
            Value::Later(phase) => *phase,
            Value::Sym(s) => s.later().unwrap_or(Phase::Fields),
            Value::Cond(c) => c.later().unwrap_or(Phase::Fields),
            Value::Choice(_) => Phase::Selection,
            Value::Kernel(_) => Phase::Geometry,
            Value::Error => return,
            _ => Phase::Fields,
        };
        let finding = Finding::error(codes::PHASE_TOO_LATE, at, later_message(phase));
        self.out.findings.push(finding);
    }

    // ---- pin assignment (spec 9.5) -----------------------------------------------------------------------------------------------------------------------

    /// `let bus = assign(mcu, I2C)`.
    fn assign(&mut self, l: &'a Let, path: &Path) -> Option<Value> {
        let ExprKind::Call { callee, args } = &l.value.kind else {
            return None;
        };
        let Some(super::Ref::Def(def)) = self.w.reference(self.file, callee.id) else {
            return None;
        };
        if !self.w.is_kernel(*def, "assign") {
            return None;
        }
        let part = args.first().map(|a| self.eval(&a.value))?;
        let of = args.get(1).map(|a| self.eval(&a.value))?;
        let (Value::Instance(child), Value::Type(interface)) = (part.plain(), of.plain()) else {
            return Some(Value::Error);
        };
        let written: &[ast::Arg] = match args.get(1).map(|a| &a.value.kind) {
            Some(ExprKind::Call { args, .. }) => args,
            _ => &[],
        };
        let loc = self.w.loc(self.file, l.value.span);
        let place = Place {
            path: path.clone(),
            role: PointRole::Member,
            loc,
            unused: false,
        };
        let value = self.interface(*interface, written, &[], &place);
        self.body.assigns.push(Assign {
            def: *def,
            child: *child,
            value: value.clone(),
            path: path.clone(),
            loc,
        });
        Some(value)
    }

    fn solve_assignments(&mut self) {
        let assigns = std::mem::take(&mut self.body.assigns);
        let mut requests = Vec::new();
        for assign in &assigns {
            self.build(assign.child as usize);
            let members: Vec<(PointRef, MeaningRef)> = points_of(&assign.value)
                .into_iter()
                .filter_map(|point| {
                    let stated = self
                        .out
                        .meanings
                        .iter()
                        .find(|m| !m.offer && m.on == Bearer::Point(point))?;
                    Some((point, stated.meaning.clone()))
                })
                .collect();
            requests.push(members);
        }
        let fact = assigns
            .first()
            .and_then(|a| self.w.beside(a.def, Space::Value, "PinFix"));
        let fixes = fact.map_or_else(Vec::new, |fact| self.fixed_pins(fact));
        let mut taken: BTreeSet<PointRef> = BTreeSet::new();
        for (i, assign) in assigns.iter().enumerate() {
            let offers = self.offers(assign.child);
            let others: Vec<&MeaningRef> = requests
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .flat_map(|(_, r)| r.iter().map(|(_, m)| m))
                .collect();
            let offers_of = |pin: PointRef| offers.iter().filter(move |(p, _)| *p == pin).map(|(_, m)| m);
            let is = |offer: &MeaningRef, wanted: &MeaningRef| {
                offer.def == wanted.def && offer.members == wanted.members
            };
            let mut wrong = false;
            for (member, pin, loc) in fixes
                .iter()
                .filter(|(m, ..)| requests[i].iter().any(|(p, _)| p == m))
            {
                let wanted = requests[i].iter().find(|(p, _)| p == member).map(|(_, m)| m);
                if !wanted.is_some_and(|wanted| offers_of(*pin).any(|o| is(o, wanted))) {
                    let finding = Finding::error(
                        codes::ASSIGN_NOT_OFFERED,
                        *loc,
                        "the pin does not offer this member",
                    );
                    self.out.findings.push(finding);
                    wrong = true;
                }
            }
            if wrong {
                continue;
            }
            let numbers: BTreeSet<Option<i64>> = offers.iter().map(|(_, m)| m.number).collect();
            let lost = |pin: PointRef| offers_of(pin).filter(|o| others.iter().any(|w| is(o, w))).count();
            let mut best: Option<(usize, Option<i64>, Vec<PointRef>)> = None;
            for number in numbers {
                let choices: Vec<Vec<PointRef>> = requests[i]
                    .iter()
                    .map(|(member, wanted)| {
                        let fixed = fixes.iter().find(|(m, ..)| m == member).map(|(_, pin, _)| *pin);
                        let mut pins: Vec<PointRef> = offers
                            .iter()
                            .filter(|(pin, o)| {
                                o.number == number
                                    && is(o, wanted)
                                    && !taken.contains(pin)
                                    && fixed.is_none_or(|f| f == *pin)
                            })
                            .map(|(pin, _)| *pin)
                            .collect();
                        pins.sort_by_key(|pin| (lost(*pin), self.point_path(*pin)));
                        pins
                    })
                    .collect();
                let Some(pins) = distinct(&choices) else { continue };
                let cost = pins.iter().map(|p| lost(*p)).sum();
                if best.as_ref().is_none_or(|(c, ..)| cost < *c) {
                    best = Some((cost, number, pins));
                }
            }
            let Some((_, _, pins)) = best.filter(|_| !requests[i].is_empty()) else {
                let of = self.child_path(assign.child).unwrap_or_default();
                let message = format!(
                    "no pins of `{of}` give all members of `{}` from one instance",
                    assign.path
                );
                self.out
                    .findings
                    .push(Finding::error(codes::ASSIGN_UNSATISFIABLE, assign.loc, message));
                continue;
            };
            for ((member, _), pin) in requests[i].iter().zip(pins) {
                taken.insert(pin);
                self.out.links.push(Link {
                    a: *member,
                    b: pin,
                    loc: assign.loc,
                });
            }
        }
    }

    /// What the pins of a child may become.
    fn offers(&self, child: u32) -> Vec<(PointRef, MeaningRef)> {
        let Some(body) = &self.body.kids[child as usize].body else {
            return Vec::new();
        };
        let offers = body.meanings.iter().filter(|m| m.offer);
        offers
            .filter_map(|m| match m.on {
                Bearer::Point(PointRef::Own(i)) => Some((PointRef::Child(child, i), m.meaning.clone())),
                _ => None,
            })
            .collect()
    }

    fn fixed_pins(&self, fact: DefId) -> Vec<(PointRef, PointRef, Loc)> {
        let facts = self.out.facts.of(fact);
        facts
            .filter_map(|f| match (f.value.field("member")?, f.value.field("pin")?) {
                (Value::Point(member), Value::Point(pin)) => Some((*member, *pin, f.loc)),
                _ => None,
            })
            .collect()
    }

    // ---- the finished fragment ---------------------------------------------------------------------------------------------------------------------------

    fn finish(mut self, module: &ast::Module, sig: &ModuleSig) -> Fragment {
        self.flush_said();
        self.solve_assignments();
        let part = sig.kind.as_ref().is_some_and(|k| k.name == "component") || module.external;
        self.out.exposed = u32::try_from(
            self.out
                .points
                .iter()
                .take_while(|p| matches!(p.role, PointRole::Stub | PointRole::Port))
                .count(),
        )
        .unwrap_or(u32::MAX);
        self.out.steps = self.steps;
        self.out.needs = self.body.needs.iter().copied().collect();
        self.out.open = self.body.open;
        let kids = std::mem::take(&mut self.body.kids);
        for kid in kids {
            let module = kid.module.flatten().map_or(DefId::NONE, |(def, _)| def);
            self.out.children.push(Child {
                path: kid.path,
                module,
                loc: kid.stmt,
                sealed: kid.sealed,
                broken: kid.body.is_none(),
                fitted: kid.fitted,
                style: kid.style,
                made: kid.made,
                patched: kid.patched,
                body: kid.body.unwrap_or_else(|| Arc::new(Fragment::new(module))),
            });
        }
        super::super::matching::check(self.w, &mut self.out, part);
        self.out
    }
}

/// One pin per member, no pin twice; the first in the order of the choices.
fn distinct(choices: &[Vec<PointRef>]) -> Option<Vec<PointRef>> {
    fn search(choices: &[Vec<PointRef>], used: &mut Vec<PointRef>) -> bool {
        let Some((first, rest)) = choices.split_first() else {
            return true;
        };
        for pin in first {
            if !used.contains(pin) {
                used.push(*pin);
                if search(rest, used) {
                    return true;
                }
                used.pop();
            }
        }
        false
    }
    let mut used = Vec::new();
    search(choices, &mut used).then_some(used)
}

/// Copies points of another fragment into this one as ports of its own.
struct Copy<'x> {
    body: &'x Fragment,
    out: &'x mut Fragment,
    loc: Loc,
}

impl Refs for Copy<'_> {
    fn instance(&mut self, _: u32) -> Value {
        Value::Error
    }
    fn point(&mut self, point: PointRef) -> Value {
        let Some((path, of)) = self.body.point(point) else {
            return Value::Error;
        };
        let index = u32::try_from(self.out.points.len()).unwrap_or(u32::MAX);
        self.out.points.push(Point {
            path,
            kind: of.kind,
            role: PointRole::Port,
            loc: self.loc,
            unused: of.unused,
        });
        Value::Point(PointRef::Own(index))
    }
    fn cell(&mut self, cell: CellRef, _: Option<&Arc<Quantity>>) -> Sym {
        let CellRef::Own(i) = cell else {
            return Sym::Later(Phase::Fields);
        };
        let Some(of) = self.body.cells.get(i as usize) else {
            return Sym::Later(Phase::Fields);
        };
        let index = u32::try_from(self.out.cells.len()).unwrap_or(u32::MAX);
        self.out.cells.push(Cell {
            loc: self.loc,
            ..of.clone()
        });
        Sym::Cell(CellRef::Own(index), None)
    }
    fn object(&mut self, path: &Path) -> Value {
        Value::Object(path.clone())
    }
    fn fact(&mut self, path: &Path, _: &Arc<Struct>) -> Value {
        Value::Object(path.clone())
    }
}

fn bind_with<'a>(name: &'a str, value: &'a Expr, file: FileIx, outer: Withs<'a>) -> Withs<'a> {
    Some(Rc::new(With {
        name,
        value,
        file,
        outer,
        found: RefCell::new(None),
    }))
}

/// The optional members a record after an interface type asks for: `{ nreset: Some }`.
fn present(record: Option<&Record>) -> Vec<&str> {
    let entries = record.map_or(&[][..], |r| &r.entries);
    let some = |e: &Expr| e.as_name().is_some_and(|n| n.name == "Some");
    let named = entries.iter().filter_map(super::named_entry);
    named.filter(|(_, e)| some(e)).map(|(n, _)| n).collect()
}

fn is_match_block(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Match { arms, .. } if arms.iter().any(|a| matches!(a.body, ArmBody::Block(_))))
}

/// Whether a block declares or connects something (spec 8.6).
fn has_structure(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        StmtKind::Net(_) | StmtKind::Connect(_) | StmtKind::Chain(_) | StmtKind::Gen(_) => true,
        // What other instances are made of is structure.
        _ if patches::is_patch(s) => true,
        StmtKind::Let(l) => instance_call(&l.value).is_some_and(|c| matches!(c.kind, ExprKind::Call { .. })),
        StmtKind::When { body, .. } | StmtKind::With { body: Some(body), .. } => has_structure(body),
        StmtKind::Expr(e) => match &e.kind {
            ExprKind::Match { arms, .. } => arms.iter().any(|a| match &a.body {
                ArmBody::Block(stmts) => has_structure(stmts),
                ArmBody::Expr(_) => false,
            }),
            _ => false,
        },
        _ => false,
    })
}
