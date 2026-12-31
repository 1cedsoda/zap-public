//! Patches while a module elaborates (spec section 8.10): which ones reach a child, and what they make of it.
//!
//! A patch of this body is evaluated when the first child it may concern is built, not before: its value may read
//! another child. What comes from outside is in [`Args::patches`](super::Args) already.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use zap_base::diag::{Severity, Span};
use zap_syntax::ast::{
    self, Arg, BinaryOp, Change, EntryKind, Expr, ExprKind, ModuleBody, PatternKind, Record, Stmt, StmtKind,
    StringPart,
};

use super::super::super::super::Ref;
use super::super::super::super::codes as front;
use super::super::super::super::program::{DefId, FileIx, Space};
use super::super::super::super::sig::ModuleSig;
use super::super::super::super::ty::Ty;
use super::super::super::codes;
use super::super::super::context::Field;
use super::super::super::facts::{Fact, Identity};
use super::super::super::fragment::{Bearer, Finding, Fragment, Match, Move, Patched, PointRole};
use super::super::super::geometry::Places;
use super::super::super::outside::Reads;
use super::super::super::patch::{
    At, FactPattern, Hit, Part, Patch, PatchKind, Pattern, Selector, Setting, What,
};
use super::super::super::path::Path;
use super::super::super::sym::{kleene_and, kleene_or};
use super::super::super::value::{
    Callable, CellRef, Cond, Domain, FactCall, Loc, MeaningRef, PointRef, Query, Struct, Sym, Value,
};
use super::super::super::world::World;
use super::super::{Eval, coerce, named_entry, written_path};
use super::{Args, Given, Item, Kid, Preset, State, What as Written, Withs, is_quantity};

/// A patch statement of this body.
pub(super) struct Own<'a> {
    pub stmt: &'a Stmt,
    file: FileIx,
    withs: Withs<'a>,
    pub loc: Loc,
    /// Its target, where that is written as a path: only what the path meets asks for the values.
    path: Option<Pattern>,
    state: State,
    patches: Vec<Rc<Patch>>,
}

/// What a selector is asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Who {
    Kid(usize),
    Port(usize, u32),
    Net(u32),
}

/// What patches make of the arguments of a child.
struct Outcome {
    given: Vec<Given>,
    patched: Vec<Patched>,
    fitted: bool,
    style: Option<Value>,
}

/// How [`Child::patched`](super::super::super::fragment::Child::patched) calls the style of a symbol: no parameter has a
/// dot in its name.
const STYLE: &str = "symbol.style";

/// The module `module B = A with { .. }` is derived from, and its record.
pub(super) fn derivation<'a>(w: &World<'a>, def: DefId) -> Option<(DefId, &'a Record)> {
    let ModuleBody::Derived(e) = &w.module(def)?.body else {
        return None;
    };
    let ExprKind::With { record, .. } = &e.kind else {
        return None;
    };
    Some((w.signatures.modules.get(&def)?.base?, record))
}

/// What a derived module says: presets of the parameters, and patches of the inside.
#[derive(Default)]
pub(super) struct Derived {
    pub presets: Vec<Preset>,
    pub inside: Vec<Patch>,
    pub findings: Vec<Finding>,
    pub reads: Reads,
}

pub(super) fn derived_entries(w: &World<'_>, def: DefId) -> Option<Derived> {
    let (base, record) = derivation(w, def)?;
    let file = w.program.def(def).file;
    let loc = Loc::patch(file, w.loc(file, w.module(def)?.name.span).stmt, 0, At::Whole);
    let mut eval = Eval::new(w, file, None);
    let (settings, inside) = eval.record_patches(record, Some(&Pattern::default()), loc);
    let sig = w.signatures.modules.get(&base)?;
    let presets = settings.into_iter().filter_map(|s| {
        let param = sig.param(&s.name)?;
        Some((s.name, coerce(s.value, &param.ty), s.entry))
    });
    let patches = inside.into_iter().map(|(loc, what)| Patch {
        loc,
        up: 1,
        sealed: false,
        kind: PatchKind::Preset,
        what,
    });
    Some(Derived {
        presets: presets.collect(),
        inside: patches.collect(),
        findings: eval.out.findings,
        reads: eval.out.reads,
    })
}

/// What a parameter of a module is when nobody gives it a value.
pub(in super::super::super) fn parameter(w: &World<'_>, def: DefId, name: &str) -> Option<Value> {
    if let Some((base, _)) = derivation(w, def) {
        let presets = derived_entries(w, def)?.presets;
        let own = presets.into_iter().find(|(n, ..)| **n == *name);
        return own
            .map(|(_, value, _)| value)
            .or_else(|| parameter(w, base, name));
    }
    let sig = w.signatures.modules.get(&def)?;
    Eval::new(w, w.program.def(def).file, None).default_of(def, sig.param(name)?)
}

/// The patches a context states with those of the ones it extends, as the arguments of what they apply to: relative to
/// the instance they are put on, the outermost first.
pub fn stated_by(w: &World<'_>, def: DefId) -> Vec<Patch> {
    let chain = super::super::super::context::chain(w, def);
    chain
        .into_iter()
        .flat_map(|d| Stated::new(w, d).finish().0)
        .collect()
}

/// The statements of one context, without what it extends. The names of the root module stand for its objects.
pub struct Stated<'a, 'w> {
    eval: Eval<'a, 'w>,
    module: Option<&'a ast::Module>,
}

impl core::fmt::Debug for Stated<'_, '_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.eval.fmt(f)
    }
}

impl<'a, 'w> Stated<'a, 'w> {
    pub fn new(w: &'w World<'a>, def: DefId) -> Stated<'a, 'w> {
        let file = w.program.def(def).file;
        let mut eval = Eval::new(w, file, None);
        eval.out.module = def;
        eval.outside = true;
        let module = w.module(def);
        if let Some(module) = module {
            let mut deferred = std::collections::VecDeque::new();
            eval.flatten(module.body.stmts(), file, None, None, &mut deferred);
            eval.open_all(deferred, module);
        }
        Stated { eval, module }
    }

    fn entries(&self) -> impl Iterator<Item = (&'a str, &'a Expr)> + use<'a> {
        let stmts = self.module.map_or(&[][..], |m| m.body.stmts());
        stmts.iter().filter(|s| !s.broken).filter_map(|s| match &s.kind {
            StmtKind::Entry { name, value } => Some((name.name.as_str(), value)),
            _ => None,
        })
    }

    /// The fields it states.
    pub fn names(&self) -> Vec<&'a str> {
        self.entries().map(|(name, _)| name).collect()
    }

    pub fn entry(&mut self, name: &str) -> Option<Field> {
        let (name, e) = self.entries().find(|(n, _)| *n == name)?;
        if self.eval.w.is_wrong(e.span) {
            return None;
        }
        let w = self.eval.w;
        let of = w.program.std_def("build", Space::Value, "Context")?;
        let field = w
            .signatures
            .structs
            .get(&of)?
            .fields
            .iter()
            .find(|f| f.is(name))?;
        let value = coerce(self.eval.operand(e), &field.ty);
        Some(Field {
            name: name.into(),
            value,
            loc: Some(w.loc(self.eval.file, e.span)),
        })
    }

    /// The module that `root` names, with its arguments and where they stand.
    pub fn root(&mut self) -> Option<(DefId, Args)> {
        let (_, e) = self.entries().find(|(n, _)| *n == "root")?;
        let (callee, args) = match &e.kind {
            ExprKind::Call { callee, args } => (&**callee, args.as_slice()),
            _ => (e, &[][..]),
        };
        let Value::Module(root) = self.eval.eval(callee) else {
            return None;
        };
        let mut values = root.args.clone();
        for arg in args {
            let value = self.eval.eval(&arg.value);
            values.push((arg.name.as_ref()?.name.as_str().into(), value));
        }
        let args = Args {
            values,
            root: Some(self.eval.w.loc(self.eval.file, e.span)),
            ..Args::default()
        };
        Some((root.def, args))
    }

    /// The `designate` statements of the context.
    pub fn designations(&mut self) -> Vec<(Arc<Struct>, Loc)> {
        self.structs(|e| is_call(e, "designate"))
    }

    /// The other facts that the context states about the root and what is below it.
    pub fn facts(&mut self) -> Vec<Fact> {
        let of = self.structs(|e| !is_call(e, "designate")).into_iter();
        of.filter_map(|(value, loc)| {
            Some(Fact {
                identity: Identity::Site(Arc::clone(value.site.as_ref()?)),
                facet: "any".into(),
                value,
                loc,
                guard: None,
                patched: Vec::new(),
                by: None,
                meaning: None,
            })
        })
        .collect()
    }

    /// The statements among `which` that are a struct.
    fn structs(&mut self, which: impl Fn(&Expr) -> bool) -> Vec<(Arc<Struct>, Loc)> {
        let stmts = self.module.map_or(&[][..], |m| m.body.stmts());
        let mut out = Vec::new();
        for stmt in stmts.iter().filter(|s| !s.broken) {
            let StmtKind::Expr(e) = &stmt.kind else { continue };
            if !which(e) || self.eval.w.is_wrong(e.span) {
                continue;
            }
            if let Value::Struct(s) | Value::Fact(_, s) = self.eval.eval(e) {
                out.push((s, self.eval.w.loc(self.eval.file, e.span)));
            }
        }
        out
    }
    /// The patches on the root, and what is wrong with the statements.
    pub fn finish(mut self) -> (Vec<Patch>, Vec<Finding>) {
        let mut out = Vec::new();
        for i in 0..self.eval.body.own.len() {
            let own = self.eval.own(i);
            for p in &own {
                self.reads_design(p);
            }
            out.extend(own.iter().map(|p| Patch {
                up: 1,
                ..(**p).clone()
            }));
        }
        (out, self.eval.out.findings)
    }

    /// The root is built from what the context says, so no argument of it can wait for an object of the design. A fact
    /// may name one: it is read when the design stands.
    fn reads_design(&mut self, p: &Patch) {
        let settings = match &p.what {
            What::Set { settings, .. } | What::Default { settings, .. } => settings,
            _ => return,
        };
        for s in settings {
            if matches!(s.value.plain(), Value::Object(_)) {
                let message = "a context says how the design is built and cannot read a value from it";
                self.eval
                    .out
                    .findings
                    .push(Finding::error(codes::PHASE_TOO_LATE, s.entry, message));
            }
        }
    }
}
impl<'a> Eval<'a, '_> {
    // ---- what this body states -------------------------------------------------------------------------------------------

    /// Lists the patches, moves and waivers among the statements that have been opened since the last time.
    pub(super) fn collect_patches(&mut self, module: &'a ast::Module) {
        let interesting = |s: &Stmt| {
            is_patch(s)
                || matches!(s.kind, StmtKind::Moved { .. })
                || matches!(&s.kind, StmtKind::Expr(e) if is_call(e, "waive"))
        };
        let from = std::mem::replace(&mut self.body.listed, self.body.items.len());
        let items = self.body.items[from..].iter().filter_map(|item| match item {
            Item {
                what: Written::Stmt(stmt),
                file,
                guard: None,
                withs,
            } if interesting(stmt) => Some((*stmt, *file, withs.clone())),
            _ => None,
        });
        let items: Vec<_> = items.collect();
        if items.is_empty() {
            return;
        }
        let decl = self.w.loc(self.file, module.name.span).stmt;
        let numbers: Vec<Span> = match self.w.program.file(self.file).ast.stmts.get(decl as usize) {
            Some(stmt) => super::super::super::walk::patches(stmt)
                .iter()
                .map(|s| s.span)
                .collect(),
            None => return,
        };
        for (stmt, file, _) in &items {
            if let StmtKind::Moved { old, new } = &stmt.kind
                && let (Some(old), Some(new)) = (self.pattern(old), self.pattern(new))
            {
                let loc = self.w.loc(*file, stmt.span);
                self.out.moves.push(Move { old, new, loc });
            }
        }
        let first = self.body.own.len();
        for (stmt, file, withs) in items {
            let plain = self.w.loc(file, stmt.span);
            let number = numbers.iter().position(|s| *s == stmt.span);
            let loc = match number.and_then(|n| u32::try_from(n).ok()) {
                Some(n) => Loc::patch(self.file, decl, n, At::Whole),
                None => plain,
            };
            let mut own = Own {
                stmt,
                file,
                withs: withs.clone(),
                loc,
                path: None,
                state: State::Pending,
                patches: Vec::new(),
            };
            match &stmt.kind {
                StmtKind::Expr(e) => {
                    let targets = self.placed(file, None, withs, |s| s.unsealed(e));
                    own.state = State::Done;
                    own.patches = targets.into_iter().map(|p| own.patch(What::Unseal(p))).collect();
                    if own.patches.is_empty() {
                        continue;
                    }
                }
                StmtKind::Override { target, .. } | StmtKind::Transform { target, .. } => {
                    own.path = self.placed(file, None, withs, |s| match fact_ref(target) {
                        Some((fact, _)) => fact
                            .instance
                            .as_ref()
                            .map_or(Some(Pattern::default()), |e| s.pattern(e)),
                        None => s.pattern(target),
                    });
                    if own.path.is_some() {
                        self.out.targets.push(loc);
                    }
                }
                StmtKind::Disconnect(_) => self.out.targets.push(loc),
                StmtKind::Moved { .. } => continue,
                _ => {}
            }
            own.path = own.path.map(|p| self.moved(p));
            self.body.own.push(own);
        }
        self.reach_back(first);
    }

    /// A condition may need children before it opens a patch of them: they were made without it, and with it the
    /// condition might be another one.
    fn reach_back(&mut self, first: usize) {
        let kids = self.body.kids.iter().enumerate();
        let made: Vec<usize> = kids
            .filter(|(_, k)| k.state != State::Pending)
            .map(|(i, _)| i)
            .collect();
        if made.is_empty() {
            return;
        }
        for i in first..self.body.own.len() {
            // Transforms change what is finished anyway.
            if matches!(self.body.own[i].stmt.kind, StmtKind::Transform { .. }) {
                continue;
            }
            for p in self.own(i) {
                let Some(kid) = made.iter().find(|k| self.may_reach(&p, **k)) else {
                    continue;
                };
                self.answered(p.loc);
                let path = self.body.kids[*kid].path.to_string();
                let message = format!("`{path}` was needed to decide whether this patch of it applies");
                self.out
                    .findings
                    .push(Finding::error(front::ELAB_CYCLE, p.loc, message));
            }
        }
    }

    /// Whether a patch can change a child or something inside it.
    fn may_reach(&self, p: &Patch, kid: usize) -> bool {
        fn contains(w: &World<'_>, body: &Fragment, def: DefId) -> bool {
            w.derives(body.module, def) || body.children.iter().any(|c| contains(w, &c.body, def))
        }
        let Kid { path, body, .. } = &self.body.kids[kid];
        let has = |def: DefId| {
            self.kid_def(kid).is_some_and(|m| self.w.derives(m, def))
                || body.as_ref().is_some_and(|b| contains(self.w, b, def))
        };
        fn selects(s: &Selector, path: &Path, has: &dyn Fn(DefId) -> bool) -> bool {
            match s {
                Selector::Nothing => false,
                Selector::Domain(d) => *d != Domain::Nets,
                Selector::Module(def) => has(*def),
                Selector::Path(p) => p.against(path) != Hit::No,
                Selector::Inside(p) => p.against(path) != Hit::No || p.covers(path),
                Selector::Where(of, _) | Selector::Minus(of, _) => selects(of, path, has),
                Selector::Union(a, b) => selects(a, path, has) || selects(b, path, has),
                Selector::Common(a, b) => selects(a, path, has) && selects(b, path, has),
            }
        }
        match &p.what {
            What::Default { module, .. } => has(*module),
            What::Library { from, .. } => has(*from),
            What::Chosen { at, .. } => at.against(path) != Hit::No,
            What::Set { target, .. } | What::Replace { target, .. } => selects(target, path, &has),
            What::Fact { at, .. } | What::Unseal(at) => at.against(path) != Hit::No,
            // Those between children are cut at the end.
            What::Disconnect(a, b) => {
                let inside = |p: &Pattern| matches!(p.against(path), Hit::Below(_));
                inside(a) && inside(b)
            }
            What::Rewrite { .. } | What::Whole(_) | What::Series { .. } => false,
        }
    }
    /// The targets of `waive("sealed.patch", at: ..)`.
    fn unsealed(&mut self, e: &'a Expr) -> Vec<Pattern> {
        let ExprKind::Call { callee, args } = &e.kind else {
            return Vec::new();
        };
        if !matches!(self.w.reference(self.file, callee.id), Some(Ref::Def(def)) if self.w.is_std(*def, "design", "waive"))
        {
            return Vec::new();
        }
        let named = |name: &str| {
            args.iter()
                .find(|a| a.name.as_ref().is_some_and(|n| n.name == name))
        };
        let code = named("code").or_else(|| args.first().filter(|a| a.name.is_none()));
        let sealed = code.is_some_and(|c| {
            matches!(&c.value.kind, ExprKind::String(parts)
            if matches!(parts.as_slice(), [StringPart::Text(t)] if *t == codes::SEALED_PATCH.as_str()))
        });
        let Some(at) = named("at").filter(|_| sealed) else {
            return Vec::new();
        };
        let targets: Vec<&'a Expr> = match &at.value.kind {
            ExprKind::List(items) => items.iter().collect(),
            _ => vec![&at.value],
        };
        let found: Vec<Pattern> = targets.into_iter().filter_map(|e| self.pattern(e)).collect();
        found.into_iter().map(|p| self.moved(p)).collect()
    }

    /// The patches of the statement `i`, evaluated once.
    pub(super) fn own(&mut self, i: usize) -> Vec<Rc<Patch>> {
        match self.body.own[i].state {
            State::Done => return self.body.own[i].patches.clone(),
            State::Running => {
                let loc = self.body.own[i].loc;
                let message = "this patch reads an instance that it applies to";
                self.out
                    .findings
                    .push(Finding::error(codes::PHASE_TOO_LATE, loc, message));
                return Vec::new();
            }
            State::Pending => {}
        }
        self.body.own[i].state = State::Running;
        let own = &self.body.own[i];
        let (stmt, file, loc, path) = (own.stmt, own.file, own.loc, own.path.clone());
        let withs = own.withs.clone();
        let code = std::mem::replace(&mut self.body.code, false);
        let making = self.body.making.take();
        let found = self.placed(file, None, withs, |s| s.evaluated(stmt, loc, path));
        self.body.making = making;
        self.body.code = code;
        // What is wrong with the statement has been said; it is no question of a target any more.
        if found.is_empty() {
            self.answered(loc);
        }
        let own = &mut self.body.own[i];
        own.patches = found.into_iter().map(|what| own.patch(what)).collect();
        own.state = State::Done;
        own.patches.clone()
    }

    fn evaluated(&mut self, stmt: &'a Stmt, loc: Loc, path: Option<Pattern>) -> Vec<What> {
        match &stmt.kind {
            StmtKind::Default { call, filter } => {
                let (callee, args): (&'a Expr, &'a [Arg]) = match &call.kind {
                    ExprKind::Call { callee, args } => (callee, args),
                    _ => (call, &[]),
                };
                let std = |name| self.w.program.std_def("symbol", Space::Value, name);
                let named = self.w.reference(self.file, callee.id);
                let is_symbol = matches!(named, Some(Ref::Def(def)) if std("Symbol") == Some(*def));
                let module = match is_symbol {
                    // Its condition is reported where it is written.
                    true if filter.is_some() => None,
                    true => std("SymbolDefaults"),
                    false => match self.eval(callee) {
                        Value::Module(module) => Some(module.def),
                        _ => None,
                    },
                };
                let Some(module) = module else {
                    return Vec::new();
                };
                let mut settings = Vec::new();
                for (i, arg) in args.iter().enumerate() {
                    let Some(name) = arg.name.as_ref().filter(|_| !self.w.is_wrong(arg.span)) else {
                        continue;
                    };
                    settings.push(Setting {
                        name: name.name.as_str().into(),
                        value: self.eval(&arg.value),
                        entry: loc.part(entry(i)),
                    });
                }
                let filter = filter.as_ref().map(|f| {
                    let f = self.closure(f);
                    self.carried(&f)
                });
                vec![What::Default {
                    module,
                    settings,
                    filter,
                }]
            }
            StmtKind::Override { target, change } => {
                if let Some((fact, field)) = fact_ref(target) {
                    let Change::Set(record) = change else {
                        return Vec::new();
                    };
                    if field.is_some() {
                        return Vec::new();
                    }
                    let (settings, _) = self.record_patches(record, None, loc);
                    let fact = self.fact_pattern(fact);
                    let at = path.unwrap_or_default();
                    return vec![What::Fact { at, fact, settings }];
                }
                let base = path.clone();
                let target = match path {
                    Some(path) => Selector::Path(path),
                    None => self.selector(target),
                };
                match change {
                    Change::Set(record) => {
                        let (settings, inside) = self.record_patches(record, base.as_ref(), loc);
                        let mut out: Vec<What> = inside.into_iter().map(|(_, what)| what).collect();
                        if !settings.is_empty() || out.is_empty() {
                            out.push(What::Set { target, settings });
                        }
                        out
                    }
                    Change::Replace(e) => self
                        .replacement(target, e, loc.part(At::By))
                        .into_iter()
                        .collect(),
                }
            }
            StmtKind::Disconnect(args) => {
                let points: Vec<Pattern> = args.iter().filter_map(|a| self.pattern(&a.value)).collect();
                match <[Pattern; 2]>::try_from(points) {
                    Ok([a, b]) => vec![What::Disconnect(self.moved(a), self.moved(b))],
                    Err(_) => Vec::new(),
                }
            }
            StmtKind::Transform { target, function } => {
                if self.w.is_wrong(function.span) {
                    return Vec::new();
                }
                let Value::Function(f) = self.eval(function).plain().clone() else {
                    return Vec::new();
                };
                let f = self.carried(&f);
                if is_all(target) {
                    return vec![What::Whole(f)];
                }
                let target = match path {
                    Some(path) => Selector::Path(path),
                    None => self.selector(target),
                };
                vec![What::Rewrite {
                    target,
                    function: Some(f),
                    whole: false,
                }]
            }
            _ => Vec::new(),
        }
    }

    fn replacement(&mut self, target: Selector, e: &'a Expr, entry: Loc) -> Option<What> {
        if self.w.is_wrong(e.span) {
            return None;
        }
        match self.eval(e).plain() {
            Value::Module(by) => Some(What::Replace {
                target,
                by: (**by).clone(),
                entry,
            }),
            _ => None,
        }
    }

    /// The entries of a patch: values of parameters, and patches of what is inside `base`.
    pub(super) fn record_patches(
        &mut self,
        record: &'a Record,
        base: Option<&Pattern>,
        loc: Loc,
    ) -> (Vec<Setting>, Vec<(Loc, What)>) {
        let mut settings = Vec::new();
        let mut inside = Vec::new();
        for (i, written) in record.entries.iter().enumerate() {
            if self.w.is_wrong(written.span) {
                continue;
            }
            let at = loc.part(entry(i));
            let loc_of = at;
            if let Some((name, value)) = named_entry(written) {
                settings.push(Setting {
                    name: name.into(),
                    value: self.eval(value),
                    entry: at,
                });
                continue;
            }
            let below = |p: Pattern| base.map(|b| Pattern(b.0.iter().cloned().chain(p.0).collect()));
            match &written.kind {
                EntryKind::Keyed { key, value } => {
                    let ExprKind::Member { base: of, member } = &key.kind else {
                        continue;
                    };
                    let setting = Setting {
                        name: member.name.as_str().into(),
                        value: self.eval(value),
                        entry: at,
                    };
                    if let ExprKind::Fact(fact) = &of.kind {
                        let of = fact
                            .instance
                            .as_ref()
                            .map_or(Some(Pattern::default()), |e| self.pattern(e));
                        if let Some(at) = of.and_then(below) {
                            let fact = self.fact_pattern(fact);
                            let settings = vec![setting];
                            inside.push((loc_of, What::Fact { at, fact, settings }));
                        }
                    } else if let Some(target) = self.pattern(of).and_then(below) {
                        let what = What::Set {
                            target: Selector::Path(target),
                            settings: vec![setting],
                        };
                        inside.push((loc_of, what));
                    }
                }
                EntryKind::Replace { target, value } => {
                    if let Some(target) = self.pattern(target).and_then(below) {
                        inside.extend(
                            self.replacement(Selector::Path(target), value, at)
                                .map(|what| (loc_of, what)),
                        );
                    }
                }
                _ => {}
            }
        }
        (settings, inside)
    }

    // ---- targets ---------------------------------------------------------------------------------------------------------

    /// A path as written, with values for its keys. `None` for anything else, a query among it.
    pub(super) fn pattern(&mut self, e: &'a Expr) -> Option<Pattern> {
        self.pattern_of(e, 0)
    }

    fn pattern_of(&mut self, e: &'a Expr, depth: u32) -> Option<Pattern> {
        // A circle of names is a finding of the front end.
        if depth > 32 {
            return None;
        }
        if is_all(e) {
            return None;
        }
        match &e.kind {
            ExprKind::Name(path) => {
                let [name] = path.as_slice() else { return None };
                match self.w.reference(self.file, e.id) {
                    Some(Ref::Local(span)) => {
                        let ty = self.w.ty(self.file, e.id);
                        if matches!(ty, Some(Ty::Set(_) | Ty::Module(_) | Ty::AnyModule(_))) {
                            return None;
                        }
                        if let Some(of) = self.alias(*span) {
                            return self.pattern_of(of, depth + 1);
                        }
                    }
                    Some(Ref::Def(_) | Ref::Builtin(_) | Ref::Variant(..)) => return None,
                    _ => {}
                }
                Some(Pattern(vec![Part::Name(name.name.as_str().into())]))
            }
            ExprKind::Member { base, member } => Some(
                self.pattern_of(base, depth)?
                    .join(Part::Name(member.name.as_str().into())),
            ),
            ExprKind::Fact(fact) if fact.site.is_none() && fact.keys.is_empty() && fact.facet.is_none() => {
                let of = match &fact.instance {
                    Some(e) => self.pattern_of(e, depth)?,
                    None => Pattern::default(),
                };
                Some(of.join(Part::Made(fact.name.name.as_str().into())))
            }
            ExprKind::Index { base, keys } => {
                let of = self.pattern_of(base, depth)?;
                let part = match keys.as_slice() {
                    [
                        Expr {
                            kind: ExprKind::All, ..
                        },
                    ] => Part::Any,
                    [
                        Expr {
                            kind:
                                ExprKind::Binary {
                                    op: BinaryOp::Range,
                                    left,
                                    right,
                                    ..
                                },
                            ..
                        },
                    ] => match (self.eval(left).plain(), self.eval(right).plain()) {
                        (Value::Int(from), Value::Int(to)) => Part::Range(*from, *to),
                        _ => return None,
                    },
                    keys => {
                        let mut values: Vec<Value> = keys.iter().map(|k| self.eval(k)).collect();
                        let key = match values.len() {
                            1 => values.remove(0),
                            _ => Value::Tuple(values.into()),
                        };
                        Part::Key(self.w.key(&key)?)
                    }
                };
                Some(of.join(part))
            }
            _ => None,
        }
    }

    /// What a name stands for, if its `let` makes no instance: a path, or a list of them.
    fn alias(&self, span: Span) -> Option<&'a Expr> {
        fn names(e: &Expr) -> bool {
            match &e.kind {
                ExprKind::Name(_) | ExprKind::Member { .. } | ExprKind::Index { .. } => true,
                ExprKind::List(items) => !items.is_empty() && items.iter().all(names),
                _ => false,
            }
        }
        let Written::Stmt(stmt) = self.body.items.get(*self.body.slots.get(&span)?)?.what else {
            return None;
        };
        let StmtKind::Let(l) = &stmt.kind else { return None };
        (matches!(l.pattern.kind, PatternKind::Name(_)) && names(&l.value)).then_some(&l.value)
    }

    fn selector(&mut self, e: &'a Expr) -> Selector {
        if let Some(path) = self.pattern(e) {
            return Selector::Path(self.moved(path));
        }
        match &e.kind {
            ExprKind::Where { query, condition } => {
                let of = self.selector(query);
                let f = self.closure(condition);
                Selector::Where(Arc::new(of), self.carried(&f))
            }
            ExprKind::Of { query, of } if query.as_name().is_some_and(|n| n.name == "instances") => {
                match self.pattern(of) {
                    Some(path) => Selector::Inside(self.moved(path)),
                    None => Selector::Nothing,
                }
            }
            ExprKind::Binary { op, left, right, .. } => {
                let (a, b) = (Arc::new(self.selector(left)), Arc::new(self.selector(right)));
                match op {
                    BinaryOp::Add | BinaryOp::Union => Selector::Union(a, b),
                    BinaryOp::Sub => Selector::Minus(a, b),
                    BinaryOp::Intersect => Selector::Common(a, b),
                    _ => Selector::Nothing,
                }
            }
            ExprKind::List(items) => {
                let parts: Vec<Selector> = items.iter().map(|e| self.selector(e)).collect();
                parts
                    .into_iter()
                    .reduce(|a, b| Selector::Union(Arc::new(a), Arc::new(b)))
                    .unwrap_or(Selector::Nothing)
            }
            _ => {
                let value = self.eval(e);
                self.selector_of(&value)
            }
        }
    }

    /// A selector from a value: a query with a name, a module parameter.
    pub(super) fn selector_of(&mut self, value: &Value) -> Selector {
        let of_query = |s: &mut Self, q: &Query| match q {
            Query::Domain(d) => Selector::Domain(*d),
            Query::Module(def) => Selector::Module(*def),
            Query::Of(Domain::Instances, v) => match s.value_path(v) {
                Some(path) => Selector::Inside(Pattern::exact(&path)),
                None => Selector::Nothing,
            },
            // What conductors join is known only after layout; no patch can wait for it.
            Query::Of(..) | Query::System(_) => Selector::Nothing,
            Query::Items(items) => items
                .iter()
                .map(|v| match s.value_path(v) {
                    Some(path) => Selector::Path(Pattern::exact(&path)),
                    None if matches!(v.plain(), Value::Point(_) | Value::Bundle(_) | Value::Fact(..)) => {
                        Selector::Nothing
                    }
                    None => s.selector_of(v),
                })
                .reduce(|a, b| Selector::Union(Arc::new(a), Arc::new(b)))
                .unwrap_or(Selector::Nothing),
            Query::Where(q, f) => {
                let of = s.selector_of(&Value::Query(Arc::clone(q)));
                Selector::Where(Arc::new(of), s.carried(f))
            }
            Query::Union(a, b) | Query::Minus(a, b) | Query::Common(a, b) => {
                let a = Arc::new(s.selector_of(&Value::Query(Arc::clone(a))));
                let b = Arc::new(s.selector_of(&Value::Query(Arc::clone(b))));
                match q {
                    Query::Union(..) => Selector::Union(a, b),
                    Query::Minus(..) => Selector::Minus(a, b),
                    _ => Selector::Common(a, b),
                }
            }
        };
        match self.query(value) {
            Some(q) => of_query(self, &q),
            None => Selector::Nothing,
        }
    }

    fn fact_pattern(&mut self, fact: &'a ast::FactRef) -> FactPattern {
        // Names of the instance that states the fact: they mean nothing here.
        let path = |e: &Expr| written_path(e).map(|p| p.to_string());
        let subject = match &fact.site {
            None => None,
            Some(ast::Site::Path(e)) => Some(path(e).unwrap_or_default()),
            Some(ast::Site::List(items)) => {
                let items: Vec<String> = items.iter().map(|e| path(e).unwrap_or_default()).collect();
                Some(format!("[{}]", items.join(", ")))
            }
            Some(ast::Site::Text(text)) => Some(format!("{text:?}")),
        };
        let mut keys = Vec::new();
        for arg in &fact.keys {
            let Some(name) = &arg.name else { continue };
            let text = path(&arg.value).or_else(|| {
                let value = self.eval(&arg.value);
                let written = self.w.program.file(self.file).text.get(range(arg.value.span));
                self.show(&value).or_else(|| written.map(str::to_owned))
            });
            keys.push((name.name.as_str().into(), text.unwrap_or_default().into()));
        }
        FactPattern {
            facet: fact.facet.as_ref().map(|f| f.name.as_str().into()),
            name: fact.name.name.as_str().into(),
            subject: subject.map(Arc::from),
            keys,
        }
    }

    // ---- functions that travel ---------------------------------------------------------------------------------------------

    /// A function with the names around it that it uses and no others: it travels into other instances, and every name
    /// would be one more reason to elaborate them again.
    pub(super) fn carried(&mut self, f: &Callable) -> Callable {
        let Callable::Lambda { code, env } = f else {
            return f.clone();
        };
        let Some(e) = self.w.lambda(*code) else {
            return f.clone();
        };
        let mut used: Vec<Span> = super::super::super::walk::within(e)
            .iter()
            .filter_map(|e| match self.w.reference(code.file, e.id) {
                Some(Ref::Local(span)) => Some(*span),
                _ => None,
            })
            .filter(|s| !(s.file == e.span.file && e.span.start <= s.start && s.end <= e.span.end))
            .collect();
        used.sort_by_key(|s| (s.file, s.start));
        used.dedup();
        let mut carried = Vec::new();
        for span in used {
            let known = env.iter().find(|(loc, _)| loc.span(self.w.program) == span);
            if let Some(known) = known {
                carried.push(known.clone());
            } else if self.body.slots.contains_key(&span) || self.locals.contains_key(&span) {
                let value = self.local(span);
                carried.push((self.w.loc(code.file, span), value));
            }
        }
        Callable::Lambda {
            code: *code,
            env: carried.into(),
        }
    }

    // ---- what reaches a child ------------------------------------------------------------------------------------------------

    /// Everything said about a child or its inside, the outermost scope first. Transforms are not among it.
    pub(super) fn patches_at(&mut self, child: usize) -> Vec<Rc<Patch>> {
        let path = self.body.kids[child].path.clone();
        let steps = |p: &Patch| {
            matches!(
                p.what,
                What::Rewrite { .. } | What::Whole(_) | What::Series { .. }
            )
        };
        let mut out: Vec<Rc<Patch>> = self.body.outer.iter().filter(|p| !steps(p)).cloned().collect();
        for i in 0..self.body.own.len() {
            let own = &self.body.own[i];
            let misses = own.path.as_ref().is_some_and(|p| p.against(&path) == Hit::No);
            if !misses && !matches!(own.stmt.kind, StmtKind::Transform { .. }) {
                out.extend(self.own(i));
            }
        }
        out
    }

    /// Whether a patch may not change a child: a `sealed let` stands between them and no waiver names it. A waiver
    /// that lets it through has had its use.
    pub(super) fn is_sealed(&mut self, child: usize, p: &Patch, all: &[Rc<Patch>]) -> bool {
        let kid = &self.body.kids[child];
        if !(p.sealed || kid.sealed && p.up > 0) {
            return false;
        }
        let names =
            |q: &&Rc<Patch>| matches!(&q.what, What::Unseal(at) if at.against(&kid.path) == Hit::Here);
        let Some(waiver) = all.iter().find(names).map(|q| q.loc) else {
            return true;
        };
        if !matches!(p.what, What::Default { .. } | What::Unseal(_)) {
            self.answered(waiver);
        }
        false
    }

    pub(super) fn report_sealed(&mut self, path: &Path, p: &Patch) {
        let message = format!("`{path}` is sealed: patching it from outside needs a waiver that names it");
        let hint = format!("waive(\"sealed.patch\", at: {path}, because: \"..\")");
        self.out
            .findings
            .push(Finding::error(codes::SEALED_PATCH, p.loc, message).with_hint(hint));
    }

    /// Notes that a patch has found something.
    pub(super) fn answered(&mut self, loc: Loc) {
        if !self.out.used.contains(&loc) {
            self.out.used.push(loc);
        }
    }

    /// The patches with a target inside a child that has an error count as answered.
    pub(super) fn answer_all(&mut self, path: &Path, all: &[Rc<Patch>]) {
        for p in all {
            let target = match &p.what {
                What::Set {
                    target: Selector::Path(t),
                    ..
                }
                | What::Replace {
                    target: Selector::Path(t),
                    ..
                }
                | What::Fact { at: t, .. }
                | What::Disconnect(t, _) => t,
                _ => continue,
            };
            if target.against(path) != Hit::No {
                self.answered(p.loc);
            }
        }
    }

    /// Whether a patch selects something, with a finding where that hangs on what is known later.
    pub(super) fn hits(&mut self, target: &Selector, who: Who, p: &Patch) -> bool {
        self.body.late = false;
        let hit = self.selects(target, who) == Some(true);
        if std::mem::take(&mut self.body.late) {
            let message =
                "which instances a patch applies to is decided by their parameters; this is known only later";
            let finding = Finding::error(codes::PHASE_TOO_LATE, p.loc.part(At::Target), message);
            self.out.findings.push(finding);
        }
        if hit && p.needs_target() {
            self.answered(p.loc);
        }
        hit
    }

    fn selects(&mut self, s: &Selector, who: Who) -> Option<bool> {
        Some(match (s, who) {
            (Selector::Nothing, _) => false,
            (Selector::Domain(d), Who::Kid(_)) => *d == Domain::Instances,
            (Selector::Domain(d), Who::Port(kid, _)) => match d {
                Domain::Ports => true,
                Domain::Pins => self.kid_def(kid).is_some_and(|def| self.w.is_component(def)),
                _ => false,
            },
            (Selector::Domain(d), Who::Net(_)) => *d == Domain::Nets,
            (Selector::Module(def), Who::Kid(kid)) => {
                self.kid_def(kid).is_some_and(|m| self.w.derives(m, *def))
            }
            (Selector::Module(_) | Selector::Inside(_), Who::Port(..) | Who::Net(_)) => false,
            (Selector::Path(p), who) => {
                let path = match who {
                    Who::Kid(kid) => Some(self.body.kids[kid].path.clone()),
                    Who::Port(kid, i) => self.point_path(PointRef::Child(u32::try_from(kid).ok()?, i)),
                    Who::Net(i) => self.point_path(PointRef::Own(i)),
                };
                path.is_some_and(|path| p.against(&path) == Hit::Here)
            }
            (Selector::Inside(p), Who::Kid(kid)) => {
                let path = &self.body.kids[kid].path;
                p.against(path) != Hit::Here && p.covers(path)
            }
            (Selector::Where(of, f), who) => {
                if self.selects(of, who) != Some(true) {
                    return Some(false);
                }
                return self.matches_now(f, who);
            }
            (Selector::Union(a, b), who) => return kleene_or(self.selects(a, who), self.selects(b, who)),
            (Selector::Common(a, b), who) => return kleene_and(self.selects(a, who), self.selects(b, who)),
            (Selector::Minus(a, b), who) => {
                let (a, b) = (self.selects(a, who), self.selects(b, who));
                return kleene_and(a, b.map(|b| !b));
            }
        })
    }

    fn kid_def(&self, kid: usize) -> Option<DefId> {
        self.body
            .kids
            .get(kid)?
            .module
            .as_ref()?
            .as_ref()
            .map(|(def, _)| *def)
    }

    /// The condition of a query about one element, by what is known before the fields settle.
    pub(super) fn matches_now(&mut self, f: &Callable, who: Who) -> Option<bool> {
        let element = match who {
            Who::Kid(kid) => {
                if self.body.kids[kid].body.is_none() && self.body.kids[kid].known.is_none() {
                    let known = self.known_values(kid);
                    self.body.kids[kid].known = Some(known);
                }
                Value::Instance(u32::try_from(kid).ok()?)
            }
            Who::Port(kid, i) => Value::Point(PointRef::Child(u32::try_from(kid).ok()?, i)),
            Who::Net(i) => Value::Point(PointRef::Own(i)),
        };
        let at = match f {
            Callable::Lambda { code, .. } => self.w.lambda(*code).map(|e| e.span),
            _ => None,
        };
        let value = self.apply(f, &[element], at.unwrap_or(Span::DETACHED));
        let condition = self.cond(&value)?;
        let held = self.decide(&condition);
        if held.is_none() {
            self.body.late |= self.waits_for_fields(&condition);
        }
        held
    }

    /// Whether what leaves a condition open is more than a parameter without a value.
    fn waits_for_fields(&self, c: &Cond) -> bool {
        let mut late = c.later().is_some();
        c.queries(&mut |_| late = true);
        c.cells(&mut |cell, known, _| {
            late |= !known
                && match cell {
                    CellRef::Child(kid, i) => {
                        let sig = self.kid_def(kid as usize);
                        let sig = sig.and_then(|def| self.w.signatures.modules.get(&def));
                        sig.is_none_or(|s| {
                            s.params.iter().filter(|p| is_quantity(&p.ty)).count() <= i as usize
                        })
                    }
                    // An open parameter of a scope around.
                    CellRef::Own(_) => false,
                    CellRef::Net(..) => true,
                };
        });
        late
    }

    /// A condition as far as parameters and stated meanings decide it.
    pub(in super::super) fn decide(&self, c: &Cond) -> Option<bool> {
        match c {
            Cond::Is(subject, meanings) => {
                let mut out = Some(true);
                for m in meanings.iter() {
                    out = kleene_and(out, self.is_now(subject, m));
                }
                out
            }
            Cond::Not(c) => self.decide(c).map(|b| !b),
            Cond::And(a, b) => kleene_and(self.decide(a), self.decide(b)),
            Cond::Or(a, b) => kleene_or(self.decide(a), self.decide(b)),
            c => c.known(),
        }
    }

    fn is_now(&self, subject: &Value, wanted: &MeaningRef) -> Option<bool> {
        let is = |m: &MeaningRef| {
            m.def == wanted.def
                && m.members == wanted.members
                && (wanted.number.is_none() || m.number == wanted.number)
        };
        let implies = |m: &MeaningRef| self.w.implied(m).iter().any(is);
        match subject.plain() {
            Value::Instance(kid) => {
                let mut at = Some(self.kid_def(*kid as usize)?);
                while let Some(def) = at {
                    let module = self.w.module(def)?;
                    let file = self.w.program.def(def).file;
                    for written in &module.is {
                        let found =
                            self.w
                                .declared(file, super::super::super::super::Space::Meaning, &written.path);
                        let members = written.members.iter().map(|m| m.name.as_str().into()).collect();
                        if found.is_some_and(|def| {
                            implies(&MeaningRef {
                                def,
                                number: None,
                                members,
                            })
                        }) {
                            return Some(true);
                        }
                    }
                    at = derivation(self.w, def).map(|(base, _)| base);
                }
                Some(false)
            }
            Value::Point(point) => {
                let (meanings, own) = match point {
                    PointRef::Child(kid, i) => {
                        let body = self.body.kids.get(*kid as usize)?.body.as_ref()?;
                        (&body.meanings, *i)
                    }
                    PointRef::Own(i) => (&self.out.meanings, *i),
                };
                let on = Bearer::Point(PointRef::Own(own));
                let mut stated = meanings.iter().filter(|m| m.on == on && !m.offer);
                let found = stated.any(|m| implies(&m.meaning));
                // What else is on a net of this body, only the whole design knows.
                (found || matches!(point, PointRef::Child(..))).then_some(found)
            }
            _ => None,
        }
    }

    /// Whether a module has a port of a kind: `has_port(self, Net)`.
    pub(in super::super::super) fn has_port(&self, instance: &Value, of: &Value) -> Option<bool> {
        let (Value::Instance(kid), Value::Type(of)) = (instance.plain(), of.plain()) else {
            return None;
        };
        fn is(ty: &Ty, of: DefId) -> bool {
            match ty {
                Ty::Net(def) | Ty::Interface(def) => *def == of,
                Ty::List(t) | Ty::Map(_, t) | Ty::Option(t) => is(t, of),
                _ => false,
            }
        }
        let sig = self.w.signatures.modules.get(&self.kid_def(*kid as usize)?)?;
        (!sig.open).then(|| sig.ports.iter().any(|p| is(&p.ty, *of)))
    }

    /// The parameters of a child that is not built yet: arguments, presets, defaults of its header.
    fn known_values(&mut self, child: usize) -> Vec<(Arc<str>, Value)> {
        let Some(def) = self.kid_def(child) else {
            return Vec::new();
        };
        let Some(sig) = self.w.signatures.modules.get(&def).cloned() else {
            return Vec::new();
        };
        let mut presets: Vec<Preset> = Vec::new();
        let mut base = def;
        while let Some((of, _)) = derivation(self.w, base) {
            let more = derived_entries(self.w, base).unwrap_or_default();
            self.out.reads.extend(more.reads);
            let more = more
                .presets
                .into_iter()
                .filter(|(n, ..)| presets.iter().all(|(m, ..)| m != n));
            let more: Vec<Preset> = more.collect();
            presets.extend(more);
            base = of;
        }
        let file = self.w.program.def(base).file;
        let index = u32::try_from(child).unwrap_or(u32::MAX);
        let mut out = Vec::new();
        for param in &sig.params {
            let name: Arc<str> = param.name.as_deref().unwrap_or("").into();
            let given = self.body.kids[child].given.iter().find(|g| g.name == name);
            let given = given.map(|g| g.value.clone());
            let preset = || {
                presets
                    .iter()
                    .find(|(n, ..)| *n == name)
                    .map(|(_, v, _)| v.clone())
            };
            let value = match (given.or_else(preset), param.default) {
                (Some(value), _) => coerce(value, &param.ty),
                (None, Some(default)) => self.default_value(file, base, default, &param.ty),
                (None, None) => Value::Later(super::Phase::Fields),
            };
            let value = match World::fixed_cell(&sig, &name) {
                Some((cell, true)) => {
                    let known = self.sym(&value).and_then(|s| s.known());
                    Sym::Cell(CellRef::Child(index, cell), known.map(Arc::new)).into()
                }
                _ => value.plain().clone(),
            };
            self.locals.insert(param.span, value.clone());
            out.push((name, value));
        }
        out
    }

    // ---- what patches make of a child ----------------------------------------------------------------------------------------

    /// Puts the module and the arguments that patches give a child in the place of those of its `let`.
    pub(super) fn patch_child(&mut self, child: usize, all: &[Rc<Patch>]) {
        let who = Who::Kid(child);
        let mut chosen: Option<&Rc<Patch>> = None;
        for p in all {
            let What::Replace { target, .. } = &p.what else {
                continue;
            };
            if !self.hits(target, who, p) {
                continue;
            }
            if self.is_sealed(child, p, all) {
                let path = self.body.kids[child].path.clone();
                self.report_sealed(&path, p);
                continue;
            }
            match chosen {
                None => chosen = Some(p),
                Some(first) if first.scope() == p.scope() => self.report_twice(first, p, "module"),
                Some(_) => {}
            }
        }
        if let Some(p) = chosen
            && let What::Replace { by, entry, .. } = &p.what
            && self.has_ports_of(child, by.def, p)
        {
            self.exchange(child, by, p, *entry);
        }
        self.look_up(child, all);
        let mut matched: Vec<Option<bool>> = Vec::with_capacity(all.len());
        for p in all {
            matched.push(match &p.what {
                What::Set { target, .. } if !target.has_condition() => Some(self.hits(target, who, p)),
                What::Default {
                    module, filter: None, ..
                } => Some(self.selects(&Selector::Module(*module), who) == Some(true)),
                What::Set { .. } | What::Default { .. } => None,
                _ => Some(false),
            });
        }
        if matched.iter().any(Option::is_none) {
            // A condition reads what the patches without one give, whatever their order.
            let first: Vec<&Rc<Patch>> = all
                .iter()
                .zip(&matched)
                .filter(|(_, m)| **m == Some(true))
                .map(|(p, _)| p)
                .collect();
            let findings = self.out.findings.len();
            let Some(before) = self.outcome(child, &first, all) else {
                return;
            };
            self.out.findings.truncate(findings);
            let written = std::mem::replace(&mut self.body.kids[child].given, before.given);
            self.body.kids[child].known = None;
            for (p, m) in all.iter().zip(&mut matched).filter(|(_, m)| m.is_none()) {
                *m = Some(match &p.what {
                    What::Set { target, .. } => self.hits(target, who, p),
                    What::Default {
                        module,
                        filter: Some(f),
                        ..
                    } => {
                        let target = Selector::Where(Arc::new(Selector::Module(*module)), f.clone());
                        self.hits(&target, who, p)
                    }
                    _ => false,
                });
            }
            self.body.kids[child].given = written;
        }
        let matched: Vec<&Rc<Patch>> = all
            .iter()
            .zip(&matched)
            .filter(|(_, m)| **m == Some(true))
            .map(|(p, _)| p)
            .collect();
        if let Some(outcome) = self.outcome(child, &matched, all) {
            let kid = &mut self.body.kids[child];
            kid.given = outcome.given;
            kid.fitted = outcome.fitted;
            kid.style = outcome.style;
            kid.patched
                .retain(|q| outcome.patched.iter().all(|p| p.name != q.name));
            kid.patched.extend(outcome.patched);
        }
    }

    /// Puts the definition of an earlier library layer in the place of the one the child names, and the part that was
    /// chosen in the place of either. What the `let` says holds for whichever part it is.
    fn look_up(&mut self, child: usize, all: &[Rc<Patch>]) {
        let def = self.kid_def(child);
        let layered = all.iter().find_map(|p| match &p.what {
            What::Library { from, by } if Some(*from) == def => Some((p, *by)),
            _ => None,
        });
        if let Some((p, by)) = layered {
            self.define(child, p, by, all);
        }
        let path = self.body.kids[child].path.clone();
        let chosen = all.iter().find_map(|p| match &p.what {
            What::Chosen { at, by } if at.against(&path) == Hit::Here => Some((p, *by)),
            _ => None,
        });
        // A choice for a part the source no longer names has no say.
        if let Some((p, by)) = chosen
            && let Some(sig) = self.w.signatures.modules.get(&by)
            && sig.stands_for.is_some()
            && sig.stands_for == self.kid_def(child)
        {
            self.define(child, p, by, all);
        }
    }

    fn define(&mut self, child: usize, p: &Rc<Patch>, by: DefId, all: &[Rc<Patch>]) {
        if self.is_sealed(child, p, all) {
            return;
        }
        let Some(sig) = self.w.signatures.modules.get(&by) else {
            return;
        };
        let kid = &mut self.body.kids[child];
        kid.module = Some(Some((by, Vec::new())));
        kid.known = None;
        kid.given.retain(|g| sig.param(&g.name).is_some());
    }
    fn report_twice(&mut self, first: &Patch, second: &Patch, what: &str) {
        let message = format!("two overrides of one scope give this instance its {what}");
        let finding = Finding::error(codes::OVERRIDE_DUPLICATE, second.loc, message);
        self.out
            .findings
            .push(finding.with_label(first.loc, "the other one"));
    }

    fn has_ports_of(&mut self, child: usize, by: DefId, p: &Patch) -> bool {
        let of = self
            .kid_def(child)
            .and_then(|def| self.w.signatures.modules.get(&def));
        let (Some(old), Some(new)) = (of, self.w.signatures.modules.get(&by)) else {
            return false;
        };
        if old.open || new.open {
            return true;
        }
        let lacks = |port: &&super::super::super::super::sig::Member| {
            !new.ports.iter().any(|n| n.name == port.name && n.ty == port.ty)
        };
        let missing: Vec<&str> = old.ports.iter().filter(lacks).map(|p| p.name.as_str()).collect();
        if missing.is_empty() {
            return true;
        }
        let message = format!(
            "`{}` lacks {} of what it replaces",
            self.w.name(by),
            missing.join(", ")
        );
        let finding = Finding::error(codes::OVERRIDE_PORTS, p.loc.part(At::By), message);
        self.out.findings.push(finding);
        false
    }

    /// The arguments with patches: overrides, the outermost first; what the `let` or a preset says; defaults.
    fn outcome(&mut self, child: usize, matched: &[&Rc<Patch>], all: &[Rc<Patch>]) -> Option<Outcome> {
        let def = self.kid_def(child)?;
        let sig = self.w.signatures.modules.get(&def)?.clone();
        let path = self.body.kids[child].path.clone();
        let mut set: BTreeMap<Arc<str>, (Rc<Patch>, Setting)> = BTreeMap::new();
        for p in matched {
            let What::Set { settings, .. } = &p.what else {
                continue;
            };
            if self.is_sealed(child, p, all) {
                self.report_sealed(&path, p);
                continue;
            }
            for s in settings {
                if !self.may_set(def, &sig, s) {
                    continue;
                }
                match set.get(&s.name) {
                    None => {
                        set.insert(Arc::clone(&s.name), (Rc::clone(p), s.clone()));
                    }
                    Some((first, _)) if first.scope() == p.scope() => {
                        let first = Rc::clone(first);
                        self.report_twice(&first, p, &format!("`{}`", s.name));
                    }
                    Some(_) => {}
                }
            }
        }
        let mut defaults: BTreeMap<Arc<str>, (Rc<Patch>, Setting)> = BTreeMap::new();
        for p in matched {
            let What::Default { module, settings, .. } = &p.what else {
                continue;
            };
            let is_style = self.w.is_symbol_defaults(*module);
            // A certified block keeps what it states; it is no mistake of a board to have defaults.
            if self.is_sealed(child, p, all) {
                continue;
            }
            for s in settings {
                let has = set.contains_key(&s.name)
                    || self.body.kids[child].given.iter().any(|g| g.name == s.name)
                    || sig.presets.iter().any(|n| **n == *s.name);
                let is_param = !has && sig.param(&s.name).is_some();
                if !(is_style || is_param) || s.value.is_error() {
                    continue;
                }
                let name: Arc<str> = if is_style {
                    STYLE.into()
                } else {
                    Arc::clone(&s.name)
                };
                match defaults.get(&name) {
                    None => {
                        defaults.insert(name, (Rc::clone(p), s.clone()));
                    }
                    Some((first, _)) if first.scope() == p.scope() => {
                        let message = format!("two defaults of one scope give `{path}` its `{}`", s.name);
                        let finding = Finding::error(codes::DEFAULT_AMBIGUOUS, p.loc, message);
                        self.out
                            .findings
                            .push(finding.with_label(first.loc, "the other one"));
                    }
                    Some(_) => {}
                }
            }
        }
        let mut fitted = true;
        let mut style = None;
        let mut patched = Vec::new();
        let mut given = self.body.kids[child].given.clone();
        for (name, (p, s)) in set.into_iter().chain(defaults) {
            patched.push(p.sets(Arc::clone(&name), s.entry));
            if &*name == "fitted" && sig.param("fitted").is_none() {
                match self.cond(&s.value).and_then(|c| c.known()) {
                    Some(value) => fitted = value,
                    None => self.too_late_at(&s.value, s.entry),
                }
                continue;
            }
            if &*name == STYLE {
                style = Some(s.value);
                continue;
            }
            given.retain(|g| g.name != name);
            given.push(Given {
                name,
                value: s.value,
                loc: s.entry,
                up: p.up,
            });
        }
        Some(Outcome {
            given,
            patched,
            fitted,
            style,
        })
    }

    /// Whether a patch may set a parameter of this module, with a finding if not.
    pub(super) fn may_set(&mut self, def: DefId, sig: &ModuleSig, s: &Setting) -> bool {
        if s.value.is_error() {
            return false;
        }
        if &*s.name == "fitted" || sig.param(&s.name).is_some() {
            return true;
        }
        let module = self.w.name(def);
        let finding = if sig.out(&s.name).is_some() {
            let message = format!(
                "`{}` is a result of `{module}`; make it a parameter to set it",
                s.name
            );
            Finding::error(codes::OVERRIDE_OUT, s.entry, message)
        } else {
            let message = format!("`{module}` has no parameter `{}`", s.name);
            Finding::error(front::ELAB_UNKNOWN_ARG, s.entry, message)
        };
        self.out.findings.push(finding);
        false
    }

    /// `fitted: false` on something without a part marks nothing.
    pub(super) fn check_fitted(&mut self, child: usize) {
        fn has_part(w: &World<'_>, f: &Fragment) -> bool {
            w.is_component(f.module) || f.children.iter().any(|c| c.broken || has_part(w, &c.body))
        }
        let kid = &self.body.kids[child];
        let Some(body) = kid.body.as_ref().filter(|_| !kid.fitted) else {
            return;
        };
        if has_part(self.w, body) {
            return;
        }
        if let Some(by) = kid.patched.iter().find(|p| &*p.name == "fitted").map(|p| p.by) {
            let message = format!("`{}` has no component to leave out", kid.path);
            self.out
                .findings
                .push(Finding::error(codes::PATCH_NO_TARGET, by, message));
        }
    }

    // ---- connections and facts ----------------------------------------------------------------------------------------------------

    /// The patches from outside and from here that this instance itself answers to.
    fn patches_here(&mut self, wanted: fn(&StmtKind) -> bool) -> Vec<Rc<Patch>> {
        let mut out = self.body.outer.clone();
        for i in 0..self.body.own.len() {
            if wanted(&self.body.own[i].stmt.kind) {
                out.extend(self.own(i));
            }
        }
        out
    }

    /// Takes out the connections that `override disconnect(a, b)` names.
    pub(super) fn disconnect(&mut self) {
        for p in self.patches_here(|s| matches!(s, StmtKind::Disconnect(_))) {
            let What::Disconnect(a, b) = &p.what else { continue };
            let mut cut = Vec::new();
            let links = std::mem::take(&mut self.out.links);
            let (gone, kept): (Vec<_>, Vec<_>) = links.into_iter().partition(|link| {
                let (Some(x), Some(y)) = (self.point_path(link.a), self.point_path(link.b)) else {
                    return false;
                };
                a.covers(&x) && b.covers(&y) || a.covers(&y) && b.covers(&x)
            });
            if gone.is_empty() || p.sealed {
                self.out.links = [kept, gone.clone()].concat();
                if !gone.is_empty() {
                    self.answered(p.loc);
                    self.report_sealed(&Path::root(), &p);
                }
                continue;
            }
            self.out.links = kept;
            for link in gone {
                cut.extend([link.a, link.b]);
            }
            let cell = |s: &Self, c: CellRef| match c {
                CellRef::Own(i) => s.out.cells.get(i as usize).map(|c| c.path.clone()),
                CellRef::Child(kid, i) => {
                    let kid = s.body.kids.get(kid as usize)?;
                    Some(kid.path.join(&kid.body.as_ref()?.cells.get(i as usize)?.path))
                }
                CellRef::Net(..) => None,
            };
            let mut joins = std::mem::take(&mut self.out.joins);
            joins.retain(|(x, y, _)| {
                let (Some(x), Some(y)) = (cell(self, *x), cell(self, *y)) else {
                    return true;
                };
                !(a.covers(&x) && b.covers(&y) || a.covers(&y) && b.covers(&x))
            });
            self.out.joins = joins;
            self.out.matches.extend(cut.into_iter().map(Match::Broken));
            self.answered(p.loc);
            let message = format!("the connection between `{a}` and `{b}` is taken out here");
            let finding = Finding::error(codes::OVERRIDE_DISCONNECT, p.loc, message);
            self.out.findings.push(finding.with_severity(Severity::Warning));
        }
    }

    /// Changes the facts of this instance that patches name.
    pub(super) fn patch_facts(&mut self) {
        let all = self
            .patches_here(|s| matches!(s, StmtKind::Override { target, .. } if fact_ref(target).is_some()));
        type Name = (Arc<str>, Identity);
        let mut set: BTreeMap<Name, Vec<(Rc<Patch>, Setting)>> = BTreeMap::new();
        for p in all {
            let What::Fact { at, fact, settings } = &p.what else {
                continue;
            };
            if !at.0.is_empty() {
                continue;
            }
            let fact = self.moved_fact(fact);
            let named: Vec<Name> = self
                .out
                .facts
                .iter()
                .filter(|f| fact.matches(&f.facet, &f.identity))
                .map(|f| (Arc::clone(&f.facet), f.identity.clone()))
                .collect();
            let name = match <[Name; 1]>::try_from(named) {
                Ok([name]) => name,
                Err(none) if none.is_empty() => continue,
                Err(many) => {
                    self.answered(p.loc);
                    let names: Vec<String> = many
                        .iter()
                        .map(|(f, i)| format!("{f}::{i}").replace("::#", "::"))
                        .collect();
                    let message = format!("this names several facts: {}", names.join(", "));
                    let finding = Finding::error(codes::PATCH_NO_TARGET, p.loc.part(At::Target), message);
                    self.out
                        .findings
                        .push(finding.with_hint("name the facet or the key arguments"));
                    continue;
                }
            };
            self.answered(p.loc);
            if p.sealed {
                self.report_sealed(&Path::root(), &p);
                continue;
            }
            let have = set.entry(name).or_default();
            for s in settings.iter().filter(|s| !s.value.is_error()) {
                match have.iter().find(|(_, h)| h.name == s.name) {
                    None => have.push((Rc::clone(&p), s.clone())),
                    Some((first, _)) if first.scope() == p.scope() => {
                        let message = format!("two overrides of one scope give this fact its `{}`", s.name);
                        let finding = Finding::error(codes::OVERRIDE_DUPLICATE, p.loc, message);
                        self.out
                            .findings
                            .push(finding.with_label(first.loc, "the other one"));
                    }
                    Some(_) => {}
                }
            }
        }
        if set.is_empty() {
            return;
        }
        let mut changed: BTreeMap<Name, (Arc<Struct>, Vec<Patched>)> = BTreeMap::new();
        let facts: Vec<Fact> = self.out.facts.iter().cloned().collect();
        for fact in facts {
            let name = (Arc::clone(&fact.facet), fact.identity.clone());
            if let Some(settings) = set.remove(&name) {
                let patched = settings
                    .iter()
                    .map(|(p, s)| p.sets(Arc::clone(&s.name), s.entry))
                    .collect();
                let settings: Vec<Setting> = settings.into_iter().map(|(_, s)| s).collect();
                changed.insert(name, (Arc::new(self.amended(&fact.value, settings)), patched));
            }
        }
        self.out.facts.update(|fact| {
            if let Some((value, patched)) = changed.remove(&(Arc::clone(&fact.facet), fact.identity.clone()))
            {
                fact.value = value;
                fact.patched = patched;
            }
        });
    }

    /// A fact with other values: for a parameter of the function that made it the call is made again, a field is set.
    fn amended(&mut self, fact: &Struct, settings: Vec<Setting>) -> Struct {
        let mut out = fact.clone();
        let mut fields = Vec::new();
        let at = settings
            .first()
            .map_or(Span::DETACHED, |s| s.entry.span(self.w.program));
        if let Some(call) = &fact.call
            && let Some((decl, sig)) = self.function(call.def)
        {
            let mut args = call.args.clone();
            for s in settings {
                let param = sig.params.iter().find(|p| p.is(&s.name));
                match (param, args.iter_mut().find(|(n, _)| *n == s.name)) {
                    (Some(param), Some(arg)) => arg.1 = coerce(s.value, &param.ty),
                    _ => fields.push(s),
                }
            }
            if args != call.args {
                let values = args.iter().map(|(_, v)| Some(v.clone())).collect();
                // What the geometry kernel refuses, it refuses at the patch.
                let at = Places {
                    call: at,
                    arguments: Vec::new(),
                };
                if let Value::Struct(s) = self.run_fn(call.def, decl, &sig, values, &at).plain() {
                    out.fields.clone_from(&s.fields);
                }
                out.call = Some(Arc::new(FactCall { def: call.def, args }));
            }
        } else {
            fields = settings;
        }
        let sig = self.w.signatures.structs.get(&fact.def);
        for s in fields {
            let ty = sig
                .and_then(|sig| sig.fields.iter().find(|f| f.is(&s.name)))
                .map(|f| &f.ty);
            match (ty, out.fields.iter_mut().find(|(n, _)| *n == s.name)) {
                (Some(ty), Some(field)) => field.1 = coerce(s.value, ty),
                _ => {
                    let message = format!("the fact has no field `{}`", s.name);
                    self.out
                        .findings
                        .push(Finding::error(front::ELAB_UNKNOWN_ARG, s.entry, message));
                }
            }
        }
        out
    }

    // ---- moves ------------------------------------------------------------------------------------------------------------------------------

    /// A pattern read with the moves of this body: of several the longest old path wins.
    pub(super) fn moved(&mut self, pattern: Pattern) -> Pattern {
        let of = self
            .out
            .moves
            .iter()
            .filter_map(|m| Some((m, pattern.moved(&m.old, &m.new)?)));
        match of.max_by_key(|(m, _)| m.old.0.len()).map(|(m, new)| (m.loc, new)) {
            Some((loc, new)) => {
                self.answered(loc);
                new
            }
            None => pattern,
        }
    }

    /// The names in the site of a fact, with the moves of the instance that states it.
    fn moved_fact(&mut self, fact: &FactPattern) -> FactPattern {
        let mut out = fact.clone();
        let moves = self.out.moves.clone();
        for m in moves {
            let (old, new) = (m.old.to_string(), m.new.to_string());
            let mut swap = |text: &mut Arc<str>| {
                let rest = text.strip_prefix(old.as_str());
                if let Some(rest) = rest.filter(|r| r.is_empty() || r.starts_with(['.', '['])) {
                    *text = format!("{new}{rest}").into();
                    return true;
                }
                false
            };
            let mut used = out.subject.as_mut().is_some_and(&mut swap);
            for (_, text) in &mut out.keys {
                used |= swap(text);
            }
            if used {
                self.answered(m.loc);
            }
        }
        out
    }

    /// The path of something inside a child, read with the moves of the instances on the way.
    pub(in super::super) fn moved_path(&mut self, path: Path) -> Path {
        fn find(body: &Fragment, path: &Path, used: &mut Vec<Loc>) -> Option<Path> {
            let pattern = Pattern::exact(path);
            if let Some(m) = body.moves.iter().find(|m| m.old == pattern) {
                used.push(m.loc);
                return m.new.exact_path();
            }
            body.children.iter().find_map(|c| {
                let rest = path.below(&c.path).filter(|r| !r.is_root())?;
                Some(c.path.join(&find(&c.body, &rest, used)?))
            })
        }
        let mut used = Vec::new();
        let found = self.body.kids.iter().find_map(|kid| {
            let rest = path.below(&kid.path).filter(|r| !r.is_root())?;
            Some(kid.path.join(&find(kid.body.as_ref()?, &rest, &mut used)?))
        });
        let own = Pattern::exact(&path);
        let found = found.or_else(|| {
            let m = self.out.moves.iter().find(|m| m.old == own)?;
            used.push(m.loc);
            m.new.exact_path()
        });
        used.into_iter().for_each(|loc| self.answered(loc));
        found.unwrap_or(path)
    }

    /// Checks the moves against what there is, and notes those that a statement of the module still needs.
    pub(super) fn check_moves(&mut self, stmts: &[&'a [Stmt]]) {
        for m in self.out.moves.clone() {
            let exists = |s: &Self, p: &Pattern| s.object_exists(p);
            let finding = if exists(self, &m.old) {
                Some(format!("`{}` still exists", m.old))
            } else if !exists(self, &m.new) {
                Some(format!("there is no `{}`", m.new))
            } else {
                None
            };
            if let Some(message) = finding {
                self.answered(m.loc);
                self.out
                    .findings
                    .push(Finding::error(codes::MOVED_INVALID, m.loc, message));
                continue;
            }
            let old = m.old.to_string();
            let says = |e: &&Expr| written_path(e).is_some_and(|p| p.to_string() == old);
            let mut used = false;
            for stmt in stmts
                .iter()
                .flat_map(|s| s.iter())
                .filter(|s| !matches!(s.kind, StmtKind::Moved { .. }))
            {
                used |= super::super::super::walk::expressions(stmt).iter().any(says);
            }
            if used {
                self.answered(m.loc);
            }
        }
    }

    fn object_exists(&self, p: &Pattern) -> bool {
        fn inside(body: &Fragment, p: &Pattern) -> bool {
            body.points
                .iter()
                .any(|q| q.role != PointRole::Cut && p.against(&q.path) == Hit::Here)
                || body
                    .facts
                    .iter()
                    .any(|f| matches!(&f.identity, Identity::Named(n) if p.against(n) == Hit::Here))
                || body.children.iter().any(|c| match p.against(&c.path) {
                    Hit::Here => true,
                    Hit::Below(rest) => inside(&c.body, &rest),
                    Hit::No => false,
                })
        }
        let sig = self.w.signatures.modules.get(&self.out.module);
        if let ([Part::Name(name)], Some(sig)) = (p.0.as_slice(), sig)
            && sig
                .lets
                .iter()
                .any(|l| l.names.iter().any(|(n, _)| **n == **name))
        {
            return true;
        }
        inside(&self.out, p)
            || self.body.kids.iter().any(|kid| match p.against(&kid.path) {
                Hit::Here => true,
                Hit::Below(rest) => kid.body.as_ref().is_none_or(|b| inside(b, &rest)),
                Hit::No => false,
            })
    }
}

impl Own<'_> {
    fn patch(&self, what: What) -> Rc<Patch> {
        let kind = match &self.stmt.kind {
            StmtKind::Default { .. } => PatchKind::Default,
            StmtKind::Transform { .. } => PatchKind::Transform,
            _ => PatchKind::Override,
        };
        Rc::new(Patch {
            loc: self.loc,
            up: 0,
            sealed: false,
            kind,
            what,
        })
    }
}

fn entry(i: usize) -> At {
    At::Entry(u32::try_from(i).unwrap_or(0))
}

fn range(span: Span) -> std::ops::Range<usize> {
    span.start as usize..span.end as usize
}

fn is_all(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::All) || e.as_name().is_some_and(|n| n.name == "all")
}

fn is_call(e: &Expr, name: &str) -> bool {
    matches!(&e.kind, ExprKind::Call { callee, .. }
        if matches!(&callee.kind, ExprKind::Name(path) if path.last().is_some_and(|n| n.name == name)))
}

/// Whether a statement decides what other instances are made of.
pub(super) fn is_patch(stmt: &Stmt) -> bool {
    matches!(
        stmt.kind,
        StmtKind::Default { .. }
            | StmtKind::Override { .. }
            | StmtKind::Disconnect(_)
            | StmtKind::Transform { .. }
    )
}

/// The fact a target names. `u#decouple.c`, an object that a transform made, is none.
fn fact_ref(e: &Expr) -> Option<(&ast::FactRef, Option<&ast::Ident>)> {
    match &e.kind {
        ExprKind::Fact(fact) => Some((fact, None)),
        _ => None,
    }
}
