//! The compiler: from Zap source (`spec/spec.md`) to an elaborated design.
//!
//! - [`Program::load`] reads the root file, its imports, the facet files `x.pcb.zap`, .. next to each, and std.
//! - [`check()`] resolves every name and types every expression. Its result is the typed program: the syntax tree of
//!   [`zap_syntax::ast`], with a [`Ty`] and a [`Ref`] per [`ExprId`] in [`FileTypes`], and the signatures of all
//!   declarations in [`Signatures`]. Elaboration reads nothing else.
//! - [`query`]: the queries that build the design of a program; [`facts`]: what its facts say.
//! - [`lint`]: what is legal but suspicious.
//! - [`code`]: the port to WebAssembly modules.
//! - [`outcome`]: what compiling gives: the elaborated design and what is recorded beside it.
//! - [`project`]: a project directory as a world, its manifest, the std library and the analysis every front end runs.
//! - [`sdk`]: building designs from Rust; it writes Zap and compiles it.
//!
//! What depends on values is left to elaboration: lengths and keys, ranges, phases, what is connected. The codes
//! that [`check()`] reports are [`codes::ALL`]; each is reported completely, so no later phase repeats one.

pub mod chain;
mod changes;
mod check;
pub mod code;
pub mod codes;
pub mod facts;
mod graph;
pub mod ide;
#[cfg(feature = "comemo")]
pub mod incr;
#[cfg(feature = "comemo")]
mod keys;
mod kinds;
pub mod lint;
pub mod operating;
pub mod outcome;
pub mod packages;
mod program;
pub mod project;
pub mod query;
pub mod sdk;
mod sig;
pub mod symbols;
pub mod text;
pub mod tokens;
mod ty;
mod units;
pub mod unused;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::{Diagnostic, FileId, Span};
use zap_base::world::World;
use zap_syntax::ast::ExprId;

use crate::project::ProjectLinks;

pub use kinds::{KindBody, KindInfo};
pub use program::{Def, DefId, DefKind, Facet, FileIx, Found, Import, Program, SourceFile, Space};
pub use sig::{FnSig, InterfaceSig, LetSig, Member, ModuleSig, ParamSig, Signatures, StructSig, VariantSig};
pub use ty::{Dim, Key, Signature, Ty};
pub use units::{Suffix, UnitInfo, Units};

/// The module that is the root where no context names one.
pub const MAIN: &str = "Main";
/// What a name, a member or a suffix in an expression refers to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ref {
    /// A name of the module, block, function or element at hand, by its declaration.
    Local(Span),
    /// The element of a query (`self`), or one of its members by name.
    Element,
    Def(DefId),
    Variant(DefId, usize),
    /// A meaning and the member of it.
    Meaning(DefId, Vec<String>),
    /// A name of spec 4.7.
    Builtin(&'static str),
    Unit(Suffix),
    /// A pin of the component whose header this stands in.
    OwnPin(Span),
}

/// The typed expressions of one file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileTypes {
    /// By [`ExprId`]. An expression of a broken statement has none, and what is called has only its [`Ref`].
    pub types: Vec<Option<Ty>>,
    pub refs: BTreeMap<ExprId, Ref>,
    /// Arguments that are a collection where the parameter expects one element (spec 7.6).
    pub broadcasts: BTreeSet<ExprId>,
    /// The variants that patterns name, by the last name of the path. Every other single name in a pattern binds.
    pub variants: BTreeMap<Span, (DefId, usize)>,
    /// The texts for people that expressions state.
    pub texts: Vec<text::Written>,
    /// The `translations` modules.
    pub tables: Vec<text::Table>,
}

impl FileTypes {
    pub fn ty(&self, id: ExprId) -> Option<&Ty> {
        self.types.get(id.0 as usize)?.as_ref()
    }
}

/// A checked program.
#[derive(Clone, Debug)]
pub struct Checked {
    pub program: Program,
    pub units: Units,
    pub signatures: Signatures,
    /// By [`FileIx`].
    pub types: Vec<Arc<FileTypes>>,
    /// Sorted by file path and place.
    pub diagnostics: Vec<Diagnostic>,
}

/// Loads and checks the program of the file `root`. Std is read from `std/` of the project root, where the caller
/// mounts it ([`crate::project::stdlib::embedded`]); `links` are the projects around this one.
pub fn check(world: &dyn World, root: FileId, links: &ProjectLinks) -> Checked {
    let (mut program, mut diagnostics) = Program::load(world, root, links);
    let units = Units::new(&mut program, &mut diagnostics);
    let (signatures, types, found) = check::run(&program, &units);
    diagnostics.extend(found);
    finish(program, units, signatures, types, diagnostics)
}

fn finish(
    program: Program,
    units: Units,
    signatures: Signatures,
    types: Vec<Arc<FileTypes>>,
    mut diagnostics: Vec<Diagnostic>,
) -> Checked {
    diagnostics.extend(text::judge(&program, &types));
    let mut seen = BTreeSet::new();
    // One finding per code and span.
    diagnostics.retain(|d| seen.insert((d.code.as_str(), d.span)));
    let order: BTreeMap<FileId, usize> = {
        let mut files: Vec<&SourceFile> = program.files.iter().collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        files.iter().enumerate().map(|(i, f)| (f.id, i)).collect()
    };
    diagnostics.sort_by_key(|d| {
        (
            order.get(&d.span.file).copied(),
            d.span.start,
            d.span.end,
            d.code.as_str(),
        )
    });
    Checked {
        program,
        units,
        signatures,
        types,
        diagnostics,
    }
}

#[cfg(test)]
mod tests;
