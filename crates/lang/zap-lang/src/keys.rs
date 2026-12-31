//! What the results of a program depend on, as fingerprints of its text.
//!
//! A declaration depends on its own text and place, on what its file imports, on everything the names in it may mean, and
//! on the *base*: std, and the few statements that act without being named (units, kinds, enums, connection kinds,
//! `exclusive`, the names of ambient parameters). A result may hold numbers of files and declarations; whatever it can
//! reach is in its fingerprint with its number, so a new file or declaration costs only what refers to something whose
//! number moved. A name counts for every declaration of the program that has it, in whichever file: too many
//! dependencies cost a little work, a missing one would give a wrong result.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use zap_base::diag::Diagnostic;
use zap_syntax::ast::{self, StmtKind};

use super::Ref;
use super::graph;
use super::program::{DefId, DefKind, FileIx, Import, Program};
use super::query::patch::Patch;
use super::query::value::{Callable, Code, Domain, Query, Value};
use super::query::walk::within;
use super::query::world::World;

/// A parsed file with the names each top-level statement uses.
#[derive(Debug)]
pub(super) struct Parsed {
    pub ast: Arc<ast::File>,
    pub diagnostics: Vec<Diagnostic>,
    text: u128,
    stmts: Vec<Words>,
}

#[derive(Debug)]
struct Words {
    hash: u128,
    names: Vec<Box<str>>,
}

impl Parsed {
    pub fn new(ast: ast::File, diagnostics: Vec<Diagnostic>, text: &str) -> Parsed {
        let stmts = ast.stmts.iter().map(|stmt| {
            let text = text
                .get(stmt.span.start as usize..stmt.span.end as usize)
                .unwrap_or("");
            let names: BTreeSet<&str> = words(text).collect();
            Words {
                hash: fingerprint(|h| (text, stmt.broken).hash(h)),
                names: names.into_iter().map(Box::from).collect(),
            }
        });
        Parsed {
            stmts: stmts.collect(),
            text: fingerprint(|h| text.hash(h)),
            ast: Arc::new(ast),
            diagnostics,
        }
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
}
/// 128 bits of what `write` feeds.
pub(super) fn fingerprint(write: impl Fn(&mut DefaultHasher)) -> u128 {
    let half = |seed: u8| {
        let mut hasher = DefaultHasher::new();
        seed.hash(&mut hasher);
        write(&mut hasher);
        u128::from(hasher.finish())
    };
    half(0) << 64 | half(1)
}

/// The fingerprints of one program.
#[derive(Clone, Debug)]
pub(super) struct Keys {
    base: u128,
    /// By declaration, with everything it depends on.
    defs: BTreeMap<DefId, u128>,
    /// By [`FileIx`]: the file, its facet files, and the files of everything they depend on, whole, since findings and
    /// references hold places in the file.
    files: Vec<u128>,
    /// The declarations of the project by name.
    by_name: BTreeMap<Box<str>, Vec<DefId>>,
}

impl Keys {
    /// `parsed` by [`FileIx`].
    pub fn new(program: &Program, parsed: &[Arc<Parsed>]) -> Keys {
        let base = base(program, parsed);
        // Std is part of the base as a whole.
        let own: Vec<bool> = program.file_ixs().map(|ix| !program.is_std(ix)).collect();
        let is_own = |ix: FileIx| own[ix.0 as usize];
        let ids: Vec<DefId> = program.def_ids().collect();
        let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (i, def) in ids.iter().enumerate().filter(|(_, d)| is_own(d.file)) {
            by_name.entry(&program.def(*def).name).or_default().push(i);
        }
        let mut facets: BTreeMap<FileIx, Vec<FileIx>> = BTreeMap::new();
        for ix in program.file_ixs() {
            if let Some((_, owner)) = program.file(ix).facet {
                facets.entry(owner).or_default().push(ix);
            }
        }
        let facets_of = |file: FileIx| facets.get(&file).into_iter().flatten().copied();
        let names = |words: &Words, out: &mut BTreeSet<usize>| {
            let found = words.names.iter().filter_map(|n| by_name.get(&**n));
            out.extend(found.flatten().copied());
        };
        let places: Vec<u128> = program
            .file_ixs()
            .map(|ix| if is_own(ix) { place(program, ix) } else { base })
            .collect();

        let mut texts = Vec::with_capacity(ids.len());
        let mut edges = Vec::with_capacity(ids.len());
        for id in &ids {
            let of = program.def(*id);

            let mut uses = BTreeSet::new();
            let mut hashes = Vec::new();
            if is_own(of.file) {
                let words = &parsed[of.file.0 as usize].stmts[of.stmt];
                names(words, &mut uses);
                let at = fingerprint(|h| (id, of.stmt).hash(h));
                hashes.extend([places[of.file.0 as usize], at, words.hash]);
                let mut with_facets = false;
                for ix in facets_of(of.file).filter(|_| of.kind == DefKind::Module) {
                    with_facets = true;
                    hashes.push(places[ix.0 as usize]);
                    for words in &parsed[ix.0 as usize].stmts {
                        names(words, &mut uses);
                        hashes.push(words.hash);
                    }
                }
                if with_facets {
                    let owner = program.facet_module(of.file);
                    hashes.push(fingerprint(|h| owner.hash(h)));
                }
            }

            texts.push(hashes);
            edges.push(uses.into_iter().collect::<Vec<_>>());
        }
        let defs = ids.iter().copied().zip(close(base, &texts, &edges)).collect();

        let whole = places.iter().zip(parsed).map(|(place, p)| vec![*place, p.text]);
        let whole: Vec<Vec<u128>> = whole.collect();
        let mut uses: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); parsed.len()];
        for ix in program.file_ixs().filter(|ix| is_own(*ix)) {
            let mut found = BTreeSet::new();
            parsed[ix.0 as usize]
                .stmts
                .iter()
                .for_each(|w| names(w, &mut found));
            let of = &mut uses[ix.0 as usize];
            of.extend(found.into_iter().map(|d| ids[d].file.0 as usize));
            of.extend(facets_of(ix).map(|f| f.0 as usize));
            of.extend(program.file(ix).facet.map(|(_, owner)| owner.0 as usize));
        }
        let uses: Vec<Vec<usize>> = uses.into_iter().map(|u| u.into_iter().collect()).collect();
        let files = close(base, &whole, &uses);
        let by_name = by_name
            .into_iter()
            .map(|(name, defs)| (name.into(), defs.into_iter().map(|d| ids[d]).collect()))
            .collect();
        Keys {
            base,
            defs,
            files,
            by_name,
        }
    }

    /// The declarations that say something else than in the program `before`; `None` where std, a kind or a unit does, or
    /// where there are others.
    pub fn changed(&self, before: &Keys) -> Option<Vec<DefId>> {
        if self.base != before.base || self.defs.len() != before.defs.len() {
            return None;
        }
        let mut out = Vec::new();
        for ((def, now), (old, was)) in self.defs.iter().zip(&before.defs) {
            if def != old {
                return None;
            }
            if now != was {
                out.push(*def);
            }
        }
        Some(out)
    }
    pub fn def(&self, def: DefId) -> u128 {
        self.defs.get(&def).copied().unwrap_or(self.base)
    }

    pub fn file(&self, ix: FileIx) -> u128 {
        self.files.get(ix.0 as usize).copied().unwrap_or(self.base)
    }

    /// What a value refers to in the program, beside what it says itself.
    pub fn value(&self, w: &World<'_>, value: &Value, out: &mut Vec<u128>) {
        let mut one = |v: &Value| self.value(w, v, out);
        match value {
            Value::Error
            | Value::Later(_)
            | Value::None
            | Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Date(_)
            | Value::Quantity(_)
            // Elaboration keeps these as they are; the meanings and queries in them are read from the finished design.
            | Value::Sym(_)
            | Value::Cond(_)
            | Value::Instance(_)
            | Value::Point(_)
            | Value::Object(_)
            | Value::Geometry(_)
            // Neither leaves the transform that made it.
            | Value::Copy(_)
            | Value::Content(_)
            | Value::Nc => {}
            Value::Some(v) => one(v),
            Value::Noted(n) => {
                one(&n.value);
                n.prefer.iter().flat_map(|w| &w.args).for_each(one);
            }
            Value::Wish(w) => w.args.iter().for_each(one),
            Value::Choice(items) | Value::List(items) | Value::Tuple(items) => items.iter().for_each(one),
            Value::Map(entries) => entries.iter().for_each(|(_, v)| one(v)),
            Value::Variant { data, .. } => data.iter().for_each(|(_, v)| one(v)),
            Value::Struct(s) | Value::Fact(_, s) => {
                s.fields.iter().for_each(|(_, v)| one(v));
                s.call.iter().flat_map(|c| &c.args).for_each(|(_, v)| one(v));
                out.push(self.def(s.def));
                out.extend(s.call.as_ref().map(|c| self.def(c.def)));
            }
            Value::Function(f) => self.callable(w, f, out),
            Value::Module(m) => {
                m.args.iter().for_each(|(_, v)| one(v));
                out.push(self.def(m.def));
            }
            Value::Type(def) => out.push(self.def(*def)),
            Value::Meaning(m, args) => {
                args.iter().for_each(|(_, v)| one(v));
                out.push(self.def(m.def));
            }
            Value::Bundle(b) => {
                let parts = b.params.iter().chain(&b.members).chain(&b.fields);
                parts.for_each(|(_, v)| one(v));
                out.push(self.def(b.def));
            }
            Value::Query(q) => self.query(w, q, out),
            Value::Kernel(k) => {
                k.args.iter().for_each(|(_, v)| one(v));
                out.extend(k.def.map(|d| self.def(d)));
            }
        }
    }

    /// What a patch from outside refers to.
    pub fn patch(&self, w: &World<'_>, patch: &Patch, out: &mut Vec<u128>) {
        let (mut values, mut functions) = (Vec::new(), Vec::new());
        patch.values(&mut |v| values.push(v.clone()), &mut |f| {
            functions.push(f.clone())
        });
        values.iter().for_each(|v| self.value(w, v, out));
        functions.iter().for_each(|f| self.callable(w, f, out));
    }
    fn callable(&self, w: &World<'_>, f: &Callable, out: &mut Vec<u128>) {
        match f {
            Callable::Fn(def) => out.push(self.def(*def)),
            Callable::Builtin(_) => {}
            Callable::Lambda { code, env } => {
                env.iter().for_each(|(_, v)| self.value(w, v, out));
                out.push(w.lambda_key(*code, || self.lambda(w, *code)));
            }
        }
    }

    /// A lambda by its own text and what that means, not by the declaration around it: the transforms of `Main` go
    /// into every instance, and `Main` depends on every module.
    fn lambda(&self, w: &World<'_>, code: Code) -> u128 {
        let Some(e) = w.lambda(code) else {
            return self.file(code.file);
        };
        let place = w.loc(code.file, e.span);
        let text = &*w.program.file(code.file).text;
        let text = text.get(e.span.start as usize..e.span.end as usize).unwrap_or("");
        let names: BTreeSet<&str> = words(text).collect();
        let defs: BTreeSet<DefId> = names
            .iter()
            .filter_map(|n| self.by_name.get(*n))
            .flatten()
            .copied()
            .collect();
        fingerprint(|h| {
            // Findings and facts hold places.
            (self.base, place, text, w.is_wrong(e.span)).hash(h);
            defs.iter().for_each(|d| self.def(*d).hash(h));
            for e in within(e) {
                w.ty(code.file, e.id).hash(h);
                match w.reference(code.file, e.id) {
                    Some(Ref::Local(span)) => w.loc(code.file, *span).hash(h),
                    of => of.hash(h),
                }
            }
        })
    }
    fn query(&self, w: &World<'_>, q: &Query, out: &mut Vec<u128>) {
        match q {
            Query::Domain(Domain::Of(def) | Domain::Facts(def)) | Query::Module(def) => {
                out.push(self.def(*def))
            }
            Query::Domain(_) => {}

            Query::Of(_, v) | Query::System(v) => self.value(w, v, out),
            Query::Items(items) => items.iter().for_each(|v| self.value(w, v, out)),
            Query::Where(q, f) => {
                self.query(w, q, out);
                self.callable(w, f, out);
            }
            Query::Union(a, b) | Query::Minus(a, b) | Query::Common(a, b) => {
                self.query(w, a, out);
                self.query(w, b, out);
            }
        }
    }
}

/// Every node with all it leads to. Nodes of a circle share one fingerprint. The position of a node is no part of it: what
/// `own` says of a node tells it from the others.
fn close(base: u128, own: &[Vec<u128>], edges: &[Vec<usize>]) -> Vec<u128> {
    let mut out = vec![0; own.len()];
    for group in graph::components(edges) {
        let mut below = BTreeSet::new();
        for node in &group {
            below.extend(
                edges[*node]
                    .iter()
                    .filter(|to| group.binary_search(to).is_err())
                    .map(|to| out[*to]),
            );
        }
        let key = fingerprint(|h| {
            base.hash(h);
            below.hash(h);
            group.iter().for_each(|node| own[*node].hash(h));
        });
        group.iter().for_each(|node| out[*node] = key);
    }
    out
}

/// A file as those that refer to it know it, and what its names may come from.
fn place(program: &Program, ix: FileIx) -> u128 {
    let file = program.file(ix);
    fingerprint(|h| {
        (ix, file.id, file.path.to_string(), file.facet).hash(h);
        for import in &file.imports {
            match import {
                Import::All(ix) => (0, ix).hash(h),
                Import::Space { name, file } => (1, &name.name, file).hash(h),
                Import::Name { name, defs } => (2, &name.name, defs).hash(h),
            }
        }
    })
}

fn base(program: &Program, parsed: &[Arc<Parsed>]) -> u128 {
    fingerprint(|h| {
        for (ix, parsed) in program.file_ixs().zip(parsed) {
            let file = program.file(ix);
            if program.is_std(ix) {
                (place(program, ix), parsed.text).hash(h);
                continue;
            }
            for (at, (stmt, words)) in file.ast.stmts.iter().zip(&parsed.stmts).enumerate() {
                match &stmt.kind {
                    StmtKind::Kind(_)
                    | StmtKind::Enum(_)
                    | StmtKind::Connection(_)
                    | StmtKind::Unit(_)
                    | StmtKind::Dim { .. }
                    | StmtKind::Prefixes { .. }
                    | StmtKind::Exclusive(_) => (ix, at, words.hash).hash(h),
                    StmtKind::Module(m) => {
                        let params = m.params.iter().flatten().filter(|p| p.ambient);
                        params.for_each(|p| p.name.as_ref().map(|n| &n.name).hash(h));
                    }
                    _ => {}
                }
            }
        }
        // Those above are found without a name, so their numbers count too.
        for id in program.def_ids() {
            let of = program.def(id);
            let unnamed = matches!(
                of.kind,
                DefKind::Kind
                    | DefKind::Enum
                    | DefKind::Connection
                    | DefKind::Unit
                    | DefKind::Dim
                    | DefKind::Prefixes
            );
            if unnamed {
                (id, of.stmt).hash(h);
            }
        }
    })
}
