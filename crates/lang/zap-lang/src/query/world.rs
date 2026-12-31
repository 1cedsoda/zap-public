//! A checked program as elaboration reads it, with what every instance shares: file constants and unit scales.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use zap_base::diag::{FileId, Span};
use zap_base::num::Bound;
use zap_base::world::{Bytes, RootedPath};
use zap_syntax::ast::{self, Expr, ExprId, ExprKind, StmtKind};

use super::super::program::{DefId, DefKind, FileIx, Program, Space};
use super::super::ty::Ty;
use super::super::units::{Suffix, Units};
use super::super::{Checked, FileTypes, Ref, Signatures};
use super::design::Design;
use super::eval::{Args, Eval, elaborate};
use super::external;
use super::fragment::{Finding, Fragment};
use super::outside::{Outside, Reads};
use super::path::Key;
use super::scale::{Scale, number};
use super::settle::Chosen;
use super::value::{Callable, Code, Loc, Value};

/// A constant, what is wrong with it and the files it was made from.
type Constant = (Value, Arc<[Finding]>, Reads);

/// The value of one unit of each currency in USD, by its name.
pub type Rates = BTreeMap<Arc<str>, Bound>;

type Functions<'a> = HashMap<(FileIx, u32), Rc<[&'a Expr]>>;
pub struct World<'a> {
    pub program: &'a Program,
    pub units: &'a Units,
    pub signatures: &'a Signatures,
    pub types: &'a [Arc<FileTypes>],
    /// What the front end reports as an error.
    errors: Vec<Span>,
    constants: RefCell<BTreeMap<DefId, Constant>>,
    busy: RefCell<BTreeSet<DefId>>,
    scales: RefCell<BTreeMap<DefId, Option<Scale>>>,
    /// What one unit of a currency is worth in USD, by the name of the unit: an input of the context.
    rates: RefCell<Rates>,
    /// By declaration, all that it mentions, directly or through others.
    reached: RefCell<BTreeMap<DefId, Arc<BTreeSet<DefId>>>>,
    /// By the place in the program: the functions of a statement by their number, which no edit of another statement
    /// changes.
    functions: RefCell<Functions<'a>>,
    /// The files by the number their spans have.
    files: HashMap<FileId, FileIx>,
    /// The lambdas evaluated so far, by their handle.
    lambdas: RefCell<BTreeMap<Code, &'a Expr>>,
    /// What the lambdas depend on.
    #[cfg(feature = "comemo")]
    lambda_keys: RefCell<BTreeMap<Code, u128>>,
    fragments: RefCell<HashMap<(DefId, Args), Arc<Fragment>>>,
    pub(super) outside: Outside<'a>,
    /// What selection says about fields. No fragment reads it: it comes in when the design settles.
    pub(super) chosen: &'a [Chosen],

    /// The design before the last edit, for the next one to share with: speed, never another result.
    pub(super) earlier: Option<&'a Design>,
    /// What [`external::attempt`] said when this build began.
    pub(super) attempt: u64,
    /// The files read so far.
    pub(super) contents: RefCell<BTreeMap<RootedPath, Option<Bytes>>>,
    /// The fragments of earlier builds may be used.
    #[cfg(feature = "comemo")]
    keys: Option<&'a super::super::keys::Keys>,
}

impl core::fmt::Debug for World<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("World").finish_non_exhaustive()
    }
}
impl<'a> World<'a> {
    pub fn new(checked: &'a Checked) -> World<'a> {
        World {
            program: &checked.program,
            units: &checked.units,
            signatures: &checked.signatures,
            types: &checked.types,
            errors: checked
                .diagnostics
                .iter()
                .filter(|d| d.is_error())
                .map(|d| d.span)
                .collect(),
            constants: RefCell::default(),
            busy: RefCell::default(),
            scales: RefCell::default(),
            rates: RefCell::default(),
            reached: RefCell::default(),
            functions: RefCell::default(),
            files: checked
                .program
                .file_ixs()
                .map(|ix| (checked.program.file(ix).id, ix))
                .collect(),
            lambdas: RefCell::default(),
            #[cfg(feature = "comemo")]
            lambda_keys: RefCell::default(),
            fragments: RefCell::default(),
            outside: Outside::default(),
            chosen: &[],

            earlier: None,
            attempt: external::attempt(),
            contents: RefCell::default(),
            #[cfg(feature = "comemo")]
            keys: None,
        }
    }

    #[cfg(feature = "comemo")]
    pub(in super::super) fn with_keys(checked: &'a Checked, keys: &'a super::super::keys::Keys) -> World<'a> {
        World {
            keys: Some(keys),
            ..World::new(checked)
        }
    }

    /// With files and what reads them.
    #[must_use]
    pub fn with_outside(self, outside: Outside<'a>) -> World<'a> {
        World { outside, ..self }
    }

    /// With the parts that are put on the board: every design built here has their values in its fields, so its
    /// assertions and guards are judged with them.
    #[must_use]
    pub fn with_chosen(self, chosen: &'a [Chosen]) -> World<'a> {
        World { chosen, ..self }
    }
    /// With a design of the program before an edit of it.
    #[must_use]
    pub(in super::super) fn after(self, earlier: Option<&'a Design>) -> World<'a> {
        World { earlier, ..self }
    }

    /// The fingerprint of a lambda, made once.
    #[cfg(feature = "comemo")]
    pub(in super::super) fn lambda_key(&self, code: Code, make: impl FnOnce() -> u128) -> u128 {
        if let Some(found) = self.lambda_keys.borrow().get(&code) {
            return *found;
        }
        let key = make();
        self.lambda_keys.borrow_mut().insert(code, key);
        key
    }
    /// A module elaborated with its arguments; equal calls share the result.
    pub fn fragment(&self, def: DefId, args: Args) -> Arc<Fragment> {
        let key = (def, args);
        if let Some(found) = self.fragments.borrow().get(&key) {
            return Arc::clone(found);
        }
        let made = self.make(def, &key.1);
        self.fragments.borrow_mut().insert(key, Arc::clone(&made));
        made
    }
    /// Whether what stands behind `names`, expressions of `file`, can make instances of one of `modules`.
    pub(super) fn may_make(&self, file: FileIx, names: &[&Expr], modules: &[DefId]) -> bool {
        let mentioned = names.iter().filter_map(|e| match self.reference(file, e.id)? {
            Ref::Def(def) => Some(*def),
            _ => None,
        });
        mentioned.into_iter().any(|def| {
            let reached = self.reached(def);
            reached
                .iter()
                .any(|r| modules.iter().any(|m| self.derives(*r, *m)))
        })
    }

    fn reached(&self, def: DefId) -> Arc<BTreeSet<DefId>> {
        if let Some(found) = self.reached.borrow().get(&def) {
            return Arc::clone(found);
        }
        let mut out = BTreeSet::from([def]);
        let mut open = vec![def];
        while let Some(at) = open.pop() {
            let file = self.program.def(at).file;
            for name in super::walk::names(self.program.stmt(at)) {
                if let Some(Ref::Def(to)) = self.reference(file, name.id)
                    && out.insert(*to)
                {
                    open.push(*to);
                }
            }
        }
        let out = Arc::new(out);
        self.reached.borrow_mut().insert(def, Arc::clone(&out));
        out
    }
    /// Whether a declaration cannot be followed: it is on a circle, or a syntax error hides whether it is.
    pub fn is_unusable(&self, def: DefId) -> bool {
        self.signatures.circular.contains(&def) || self.program.stmt(def).broken
    }
    /// Whether the front end found an error inside `span`.
    pub fn is_wrong(&self, span: Span) -> bool {
        let inside = |e: &&Span| e.file == span.file && span.start <= e.start && e.end <= span.end;
        self.errors.iter().any(|e| inside(&e))
    }

    #[cfg(feature = "comemo")]
    fn make(&self, def: DefId, args: &Args) -> Arc<Fragment> {
        match self.keys {
            Some(keys) => super::super::incr::fragment(self, keys, def, args),
            None => Arc::new(elaborate(self, def, args.clone())),
        }
    }

    #[cfg(not(feature = "comemo"))]
    fn make(&self, def: DefId, args: &Args) -> Arc<Fragment> {
        Arc::new(elaborate(self, def, args.clone()))
    }

    pub fn ty(&self, file: FileIx, id: ExprId) -> Option<&'a Ty> {
        self.types.get(file.0 as usize)?.ty(id)
    }

    pub fn reference(&self, file: FileIx, id: ExprId) -> Option<&'a Ref> {
        self.types.get(file.0 as usize)?.refs.get(&id)
    }

    /// The variant that the name at `span` in a pattern means; every other name there binds.
    pub fn named_variant(&self, file: FileIx, span: Span) -> Option<(DefId, usize)> {
        self.types.get(file.0 as usize)?.variants.get(&span).copied()
    }

    pub fn loc(&self, file: FileIx, span: Span) -> Loc {
        Loc::of(self.program, file, span)
    }

    pub fn name(&self, def: DefId) -> &'a str {
        &self.program.def(def).name
    }

    /// `None` also for [`DefId::NONE`]: what a name that is not found stands for has no kind.
    pub fn module(&self, def: DefId) -> Option<&'a ast::Module> {
        if def == DefId::NONE {
            return None;
        }
        match &self.program.stmt(def).kind {
            StmtKind::Module(m) => Some(m),
            _ => None,
        }
    }

    /// Whether `def` is the declaration `std::<file>::<name>`.
    pub fn is_std(&self, def: DefId, file: &str, name: &str) -> bool {
        let of = self.program.def(def);
        of.name == name
            && self.program.is_std_module(of.file, file)
            && self.program.file(of.file).declared(of.kind.space(), name).first() == Some(&def)
    }

    /// Whether `def` is the function `name` of the standard library that the compiler itself provides.
    pub fn is_kernel(&self, def: DefId, name: &str) -> bool {
        let of = self.program.def(def);
        of.name == name
            && self.program.is_std(of.file)
            && matches!(&self.program.stmt(def).kind, StmtKind::Fn(f) if f.external)
    }

    /// A name of the file that declares `def`: what a medium says about its own connection kind.
    pub fn beside(&self, def: DefId, space: Space, name: &str) -> Option<DefId> {
        let file = self.program.file(self.program.def(def).file);
        file.declared(space, name).first().copied()
    }
    /// The facet of a fact type; `None` for any other struct.
    pub fn facet(&self, def: DefId) -> Option<&'a str> {
        self.signatures.structs.get(&def)?.fact.as_deref()
    }

    /// What a function of the program gives for these arguments, the defaults for those left out.
    pub fn apply(&self, def: DefId, values: &[Value]) -> Value {
        let mut eval = Eval::new(self, self.program.def(def).file, None);
        eval.apply(&Callable::Fn(def), values, self.program.def(def).span)
    }

    /// The value of a file-level `let`.
    pub fn constant(&self, def: DefId) -> Value {
        if let Some((value, ..)) = self.constants.borrow().get(&def) {
            return value.clone();
        }
        // The front end reports a circle.
        if !self.busy.borrow_mut().insert(def) {
            return Value::Error;
        }
        let file = self.program.def(def).file;
        let mut eval = Eval::new(self, file, None);
        let value = match &self.program.stmt(def).kind {
            StmtKind::Let(l) if !self.program.stmt(def).broken => eval.plain_let(l),
            _ => Value::Error,
        };
        self.busy.borrow_mut().remove(&def);
        let found: Arc<[Finding]> = eval.out.findings.into();
        let made = (value.clone(), found, eval.out.reads);
        self.constants.borrow_mut().insert(def, made);
        value
    }

    /// The files a constant that has been evaluated was made from.
    pub(super) fn constant_reads(&self, def: DefId) -> Reads {
        let constants = self.constants.borrow();
        constants
            .get(&def)
            .map_or_else(Reads::new, |(_, _, reads)| reads.clone())
    }
    /// What is wrong with the file-level constants, read by a module or not.
    pub fn constant_findings(&self) -> Vec<Finding> {
        for def in self.program.def_ids() {
            let of = self.program.def(def);
            if of.kind == DefKind::Let && !self.program.is_std(of.file) {
                self.constant(def);
            }
        }
        let constants = self.constants.borrow();
        constants
            .values()
            .flat_map(|(_, found, _)| found.iter().cloned())
            .collect()
    }

    /// The value of a literal with a unit, in coherent units. `None` for a currency without a rate.
    pub fn quantity(&self, text: &str, suffix: &Suffix, difference: bool) -> Option<Bound> {
        let prefix = match &suffix.prefix {
            None => Bound::ONE,
            Some(prefix) => self.prefix(suffix.unit, prefix)?,
        };
        self.scale(suffix.unit)?.apply(number(text), prefix, difference)
    }

    fn prefix(&self, unit: DefId, name: &str) -> Option<Bound> {
        let groups = &self.units.unit(unit)?.prefix_groups;
        groups.iter().find_map(|group| {
            let StmtKind::Prefixes { value, .. } = &self.program.stmt(*group).kind else {
                return None;
            };
            let ExprKind::Record(record) = &value.kind else {
                return None;
            };
            let value = record.entries.iter().find_map(|e| match &e.kind {
                ast::EntryKind::Named { name: n, value } if n.name == name => Some(value),
                _ => None,
            })?;
            self.plain_number(*group, value)
        })
    }

    /// Takes the exchange rates of a context (its field `rates`). Everything evaluated without them is forgotten.
    pub(in super::super) fn set_rates(&self, rates: Option<&Value>) {
        let mut out = Rates::new();
        for (key, rate) in rates.and_then(Value::elements).unwrap_or_default() {
            let known = super::sym::sym(&rate).and_then(|s| s.known());
            if let (Key::Name(unit), Some(rate)) = (key, known.and_then(|q| q.single())) {
                out.insert(unit, rate);
            }
        }
        if *self.rates.borrow() != out {
            *self.rates.borrow_mut() = out;
            self.scales.borrow_mut().clear();
            self.constants.borrow_mut().clear();
            self.fragments.borrow_mut().clear();
        }
    }

    pub(in super::super) fn rates(&self) -> Rates {
        self.rates.borrow().clone()
    }

    /// Whether the unit is a currency that `Context.rates` says nothing about.
    pub(super) fn lacks_rate(&self, unit: DefId) -> bool {
        matches!(self.scale(unit), Some(Scale::Rate))
    }

    fn scale(&self, unit: DefId) -> Option<Scale> {
        let def = self.units.unit(unit)?.scale;
        if let Some(scale) = self.scales.borrow().get(&def) {
            return *scale;
        }
        let scale = self.read_scale(def);
        self.scales.borrow_mut().insert(def, scale);
        scale
    }

    fn read_scale(&self, def: DefId) -> Option<Scale> {
        let StmtKind::Unit(unit) = &self.program.stmt(def).kind else {
            return None;
        };
        match &unit.value.kind {
            ExprKind::Name(_) => Some(match self.rates.borrow().get(self.name(def)) {
                Some(rate) => Scale::Linear {
                    factor: *rate,
                    offset: Bound::ZERO,
                },
                None => Scale::Rate,
            }),
            ExprKind::Call { args, .. } => {
                let named = |name: &str| {
                    let arg = args
                        .iter()
                        .find(|a| a.name.as_ref().is_some_and(|n| n.name == name))?;
                    self.plain_number(def, &arg.value)
                };
                Some(Scale::Log {
                    per: named("per")?,
                    reference: named("reference")?,
                })
            }
            _ => Some(Scale::Linear {
                factor: self.plain_number(def, &unit.value)?,
                offset: match &unit.offset {
                    Some(offset) => self.plain_number(def, offset)?,
                    None => Bound::ZERO,
                },
            }),
        }
    }

    fn plain_number(&self, def: DefId, e: &'a Expr) -> Option<Bound> {
        let mut eval = Eval::new(self, self.program.def(def).file, None);
        let value = eval.eval(e);
        eval.sym(&value)?.known()?.single()
    }

    // ---- keys and lambdas ----------------------------------------------------------------------------------------------

    /// A value as the key of a collection.
    pub fn key(&self, value: &Value) -> Option<Key> {
        match value.plain() {
            Value::Variant { def, index, .. } => {
                Some(Key::Variant(*index, self.variant(*def, *index)?.into()))
            }
            Value::Tuple(items) => Some(Key::Tuple(
                items.iter().map(|v| self.key(v)).collect::<Option<_>>()?,
            )),
            v => v.as_key(),
        }
    }

    /// A key as a value; `of` is the key type.
    pub fn key_value(&self, key: &Key, of: Option<&Ty>) -> Value {
        match key {
            Key::Int(i) => Value::Int(*i),
            Key::Name(name) => Value::Str(Arc::clone(name)),
            Key::Variant(index, _) => match of {
                Some(Ty::Enum(def, _)) => Value::Variant {
                    def: *def,
                    index: *index,
                    data: Arc::from([]),
                },
                _ => Value::Error,
            },
            Key::Tuple(keys) => {
                let types: &[Ty] = match of {
                    Some(Ty::Tuple(types)) => types,
                    _ => &[],
                };
                let items = keys.iter().enumerate();
                Value::Tuple(items.map(|(i, k)| self.key_value(k, types.get(i))).collect())
            }
        }
    }

    pub fn variant(&self, def: DefId, index: u32) -> Option<&'a str> {
        let (_, variants) = self.signatures.enums.get(&def)?;
        Some(&variants.get(index as usize)?.name)
    }

    pub(super) fn register(&self, file: FileIx, e: &'a Expr) -> Code {
        let stmt = self.loc(file, e.span).stmt;
        let all = self.functions(file, stmt);
        // Functions in types are not listed; such a one lives as long as this world.
        let at = all
            .iter()
            .position(|f| f.id == e.id)
            .unwrap_or(all.len() + e.id.0 as usize);
        let code = Code {
            file,
            stmt,
            expr: u32::try_from(at).unwrap_or(u32::MAX),
        };
        self.lambdas.borrow_mut().insert(code, e);
        code
    }

    pub(in super::super) fn lambda(&self, code: Code) -> Option<&'a Expr> {
        if let Some(e) = self.lambdas.borrow().get(&code) {
            return Some(e);
        }
        self.functions(code.file, code.stmt)
            .get(code.expr as usize)
            .copied()
    }

    fn functions(&self, file: FileIx, stmt: u32) -> Rc<[&'a Expr]> {
        let known = self.functions.borrow().get(&(file, stmt)).cloned();
        known.unwrap_or_else(|| {
            let of = self.program.file(file).ast.stmts.get(stmt as usize);
            let all: Rc<[&'a Expr]> = of.map_or_else(Vec::new, super::walk::functions).into();
            self.functions.borrow_mut().insert((file, stmt), Rc::clone(&all));
            all
        })
    }

    /// The file whose places have this number.
    pub(super) fn file_of(&self, id: FileId) -> Option<FileIx> {
        self.files.get(&id).copied()
    }
}
