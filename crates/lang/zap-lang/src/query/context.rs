//! Contexts as values (spec section 10.1): the root with its arguments, the fields of `std::build::Context` and the
//! patches on the root. Which one is in force is the caller's choice; [`default`] is the choice without one.

use std::sync::Arc;

use super::super::program::{DefId, DefKind, FileIx, Program, Space};
use super::super::{MAIN, ParamSig, Ty};
use super::eval::{Args, Eval, Stated};
use super::facts::Fact;
use super::fragment::Finding;
use super::value::{Loc, Struct, Value};
use super::world::World;

/// The context that is in force without another choice.
pub const DEFAULT: &str = "Default";

/// A context as one value. What `extends` brings along is in it already.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    /// The context itself, then what it extends, nearest first; empty for the unnamed one with `root: Main`.
    pub chain: Vec<DefId>,
    /// Every field of `Context` except `root`, in the order of the struct, with the defaults of std.
    pub fields: Vec<Field>,
    pub findings: Vec<Finding>,
    /// Every `designate` of the chain, nearest first: what it names is seen from the root.
    pub designations: Vec<(Arc<Struct>, Loc)>,
    /// The other facts of the chain, nearest first, as if the root stated them.
    pub facts: Vec<Fact>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: Arc<str>,
    pub value: Value,
    /// The value as written; `None` for a default of std.
    pub loc: Option<Loc>,
}

impl Context {
    pub fn def(&self) -> Option<DefId> {
        self.chain.first().copied()
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| &*f.name == name)
    }

    pub fn value(&self, name: &str) -> Option<&Value> {
        self.field(name).map(|f| &f.value)
    }
}

/// The contexts of the project: those of the root file first, then the other files in the order they were found.
pub fn all(p: &Program) -> Vec<DefId> {
    let own = own_modules(p).into_iter();
    own.filter(|d| p.is_context(*d)).collect()
}

/// The modules of the project that are no contexts, in the same order.
pub fn modules(p: &Program) -> Vec<DefId> {
    let own = own_modules(p).into_iter();
    own.filter(|d| !p.is_context(*d)).collect()
}

fn own_modules(p: &Program) -> Vec<DefId> {
    let Some(first) = p.files.first() else {
        return Vec::new();
    };
    p.def_ids()
        .filter(|d| {
            let of = p.def(*d);
            of.kind == DefKind::Module && !p.is_std(of.file) && p.file(of.file).path.root == first.path.root
        })
        .collect()
}

/// The first context called `name`, in the order of [`all`].
pub fn named(p: &Program, name: &str) -> Option<DefId> {
    all(p).into_iter().find(|d| p.def(*d).name == name)
}

/// The context in force when nobody chooses one: `Default`, or the unnamed one.
pub fn default(p: &Program) -> Option<DefId> {
    named(p, DEFAULT)
}

/// The context and what it extends, nearest first. The front end reports a circle.
pub fn chain(w: &World<'_>, def: DefId) -> Vec<DefId> {
    let mut out = Vec::new();
    let mut at = Some(def);
    while let Some(def) = at.filter(|d| !out.contains(d)) {
        out.push(def);
        at = w.module(def).and_then(|m| {
            let of = m.extends.as_ref()?.as_name()?;
            w.declared(w.program.def(def).file, Space::Value, std::slice::from_ref(of))
        });
    }
    out
}

/// Evaluates a context and its root, `None` for the unnamed one. There is no root where nothing can be built.
pub fn evaluate(w: &World<'_>, def: Option<DefId>) -> (Context, Option<(DefId, Args)>) {
    let mut out = Context {
        chain: def.map_or_else(Vec::new, |d| chain(w, d)),
        ..Context::default()
    };
    // The other fields are read with them.
    let rates = out.chain.iter().find_map(|d| Stated::new(w, *d).entry("rates"));
    w.set_rates(rates.as_ref().map(|f| &f.value));

    let mut root = None;
    let mut patches = Vec::new();
    for def in &out.chain {
        let mut stated = Stated::new(w, *def);
        if root.is_none() {
            root = stated.root();
        }
        for name in stated.names() {
            if name != "root"
                && out.fields.iter().all(|f| *f.name != *name)
                && let Some(field) = stated.entry(name)
            {
                out.fields.push(field);
            }
        }
        out.designations.extend(stated.designations());
        out.facts.extend(stated.facts());
        let (own, found) = stated.finish();
        patches.extend(own);
        for finding in found {
            if !out.findings.contains(&finding) {
                out.findings.push(finding);
            }
        }
    }
    defaults(w, &mut out);
    let (library, found) = super::library::replacements(w, out.value("libraries"));
    out.findings.extend(found);
    patches.extend(library);
    out.findings.extend(super::substitute::faults(w));
    // Last, so that they take the place of what the layers have found.
    patches.extend(super::settle::chosen_parts(w));
    if out.chain.is_empty() {
        let root = main(w).map(|(def, args)| (def, Args { patches, ..args }));
        return (out, root);
    }
    let root = root.map(|(def, args)| (def, Args { patches, ..args }));
    (out, root)
}

/// The fields nobody states, from the declaration of the struct.
fn defaults(w: &World<'_>, out: &mut Context) {
    let Some(def) = w.program.std_def("build", Space::Value, "Context") else {
        return;
    };
    let Some(sig) = w.signatures.structs.get(&def) else {
        return;
    };
    let mut eval = Eval::new(w, w.program.def(def).file, None);
    for field in &sig.fields {
        let Some(name) = field.name.as_deref().filter(|n| *n != "root") else {
            continue;
        };
        if out.field(name).is_none()
            && let Some(value) = eval.default_of(def, field)
        {
            out.fields.push(Field {
                name: name.into(),
                value,
                loc: None,
            });
        }
    }
    out.fields
        .sort_by_key(|f| sig.fields.iter().position(|s| s.is(&f.name)));
}

/// `Main` of the root file, if every parameter has a value or may stay open.
fn main(w: &World<'_>) -> Option<(DefId, Args)> {
    let def = *w
        .program
        .file(FileIx(0))
        .declared(Space::Value, MAIN)
        .first()
        .filter(|d| w.program.def(**d).kind == DefKind::Module)?;
    let sig = w.signatures.modules.get(&def)?;
    let open = |p: &ParamSig| p.default.is_some() || matches!(p.ty, Ty::Quantity(_));
    sig.params.iter().all(open).then(|| (def, Args::default()))
}
