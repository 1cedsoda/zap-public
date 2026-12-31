//! A program built again after an edit: the queries on comemo.
//!
//! - `parsed`: a file, by its id and text.
//! - `unit`: names and types of a file with its facet files, by the texts of everything it depends on.
//! - `fragment`: a module elaborated with its arguments, by the text of the module and of everything it depends on
//!   ([`super::keys`]), and by its arguments.
//!
//! Every key is content, so there is no session to keep: whoever builds a program that shares parts with an earlier one,
//! in this or another front end, gets those parts. What joins the parts starts from the design before the edit, if [`build`]
//! is given one: it shares the nets where the same points join, and settles only the groups of relations that differ.
//! Loading, and laying the instances side by side, runs each time and is linear in the design. The caller ages the caches
//! with [`evict`] at each edit.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use zap_base::diag::{Diagnostic, FileId};
use zap_base::world::World;
use zap_geom::footprint::Options;
use zap_syntax::ast::StmtKind;

use super::changes::Places;
use super::check::{Checker, UnitTypes};
use super::facts;
use super::keys::{Keys, Parsed};
use super::packages::{self, Packages};
use super::program::{DefId, FileIx, Program};
use super::query::design::{self, Design};
use super::query::eval::{Args, elaborate};
use super::query::fragment::Fragment;
use super::query::outside::{Outside, Reads};
use super::query::settle::Chosen;
use super::query::value::{ModuleValue, Value};
use super::query::world::{Rates, World as Values};
use super::symbols::{self, Symbols};
use super::units::Units;
use super::unused::{self, Names};
use super::{Checked, finish};
use crate::project::ProjectLinks;

/// How often each query ran, on this thread, since it began.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub parsed: u64,
    pub units: u64,
    pub fragments: u64,
    /// Groups of relations that settled.
    pub settled: u64,
    /// Instances whose pose was made from the facts about it.
    pub poses: u64,
}

thread_local! {
    static RUNS: Cell<Counts> = const {
        Cell::new(Counts { parsed: 0, units: 0, fragments: 0, settled: 0, poses: 0 })
    };
}

pub(super) fn ran(what: fn(&mut Counts) -> &mut u64) {
    RUNS.with(|runs| {
        let mut counts = runs.get();
        *what(&mut counts) += 1;
        runs.set(counts);
    });
}

pub fn counts() -> Counts {
    RUNS.with(Cell::get)
}

/// Drops results that no build used during the last `max_age` calls, of every comemo user in the process.
pub fn evict(max_age: usize) {
    comemo::evict(max_age);
}

/// A checked program that can say what its parts depend on.
#[derive(Clone, Debug)]
pub struct KeyedProgram {
    pub checked: Checked,
    keys: Arc<Keys>,
}

impl KeyedProgram {
    /// The program as elaboration and what reads its result see it.
    pub fn values<'a>(&'a self, outside: Outside<'a>) -> Values<'a> {
        Values::with_keys(&self.checked, &self.keys).with_outside(outside)
    }
}

impl KeyedProgram {
    /// `None` unless every difference between `before` and this program is in the bodies of modules that instances are of:
    /// the same files, declarations and signatures, and no other drawing or land pattern.
    fn places_since(&self, before: &KeyedProgram) -> Option<Places> {
        let (old, new) = (&before.checked, &self.checked);
        let places = Places::between(&old.program, &new.program)?;
        for def in self.keys.changed(&before.keys)? {
            let (was, is) = (old.program.def(def), new.program.def(def));
            let (was_sig, is_sig) = (
                old.signatures.modules.get(&def)?,
                new.signatures.modules.get(&def)?,
            );
            let StmtKind::Module(module) = &new.program.stmt(def).kind else {
                return None;
            };
            if matches!(module.kind.name.as_str(), "package" | "symbol")
                || was.name != is.name
                || !places.is_same_module(was_sig, is_sig)
            {
                return None;
            }
        }
        Some(places)
    }

    /// The design `design` of the program `before`, for lowering that of this one with [`facts::lower_design`].
    pub fn earlier<'e>(
        &self,
        before: &'e KeyedProgram,
        design: &'e Design,
        kept: &'e facts::Kept,
    ) -> Option<facts::Earlier<'e>> {
        Some(facts::Earlier {
            places: self.places_since(before)?,
            program: &before.checked.program,
            design,
            kept,
        })
    }
}
impl KeyedProgram {
    /// What the names of `file` are there for, from the last program in which nothing it depends on was different.
    pub fn names(&self, file: FileIx) -> Arc<Names> {
        // A facet file has the key of the file it belongs to.
        let owner = self
            .checked
            .program
            .file(file)
            .facet
            .map_or(file, |(_, owner)| owner);
        names_of(&NamesOf {
            key: self.keys.file(owner),
            file,
            checked: &self.checked,
        })
    }
}

struct NamesOf<'c> {
    key: u128,
    file: FileIx,
    checked: &'c Checked,
}

impl Hash for NamesOf<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.key, self.file).hash(state);
    }
}

#[comemo::memoize]
fn names_of(of: &NamesOf<'_>) -> Arc<Names> {
    Arc::new(unused::names(of.checked, of.file))
}
/// As [`super::check`], from the parts that did not change.
pub fn check(world: &dyn World, root: FileId, links: &ProjectLinks) -> KeyedProgram {
    let mut files: BTreeMap<FileId, Arc<Parsed>> = BTreeMap::new();
    let (mut program, mut diagnostics) = Program::load_with(world, root, links, &mut |id, text| {
        let file = parsed(id, text);
        files.insert(id, Arc::clone(&file));
        (Arc::clone(&file.ast), file.diagnostics.clone())
    });
    let files = program.files.iter().filter_map(|f| files.remove(&f.id));
    let files: Vec<Arc<Parsed>> = files.collect();
    let units = Units::new(&mut program, &mut diagnostics);
    let keys = Arc::new(Keys::new(&program, &files));
    let checker = RefCell::new(Checker::new(&program, &units));
    for ix in program.file_ixs().filter(|ix| program.file(*ix).facet.is_none()) {
        let found = unit(&Unit {
            key: keys.file(ix),
            ix,
            checker: &checker,
        });
        checker.borrow_mut().take(&found);
    }
    let (signatures, types, found) = checker.into_inner().finish();
    diagnostics.extend(found);
    KeyedProgram {
        checked: finish(program, units, signatures, types, diagnostics),
        keys,
    }
}

/// As [`design::build_in`] with the findings of the query core, from the parts that did not change. `earlier` is the design
/// before the last edit, if there is one; `chosen` are the parts it is built with instead of those the source names, `given` arguments of
/// the root that its call does not state.
pub fn build(
    program: &KeyedProgram,
    context: Option<DefId>,
    outside: Outside<'_>,
    chosen: &[Chosen],
    given: &[(Arc<str>, Value)],
    earlier: Option<&Design>,
) -> (Option<Design>, Vec<Diagnostic>) {
    let w = program.values(outside).with_chosen(chosen).after(earlier);
    let design = design::build_given(&w, context, given);
    let found = design::diagnostics(&w, design.as_ref());
    (design, found)
}

/// The module `of` with its arguments as its own root in `context`, as [`build`].
pub fn build_part(
    program: &KeyedProgram,
    context: Option<DefId>,
    of: &ModuleValue,
    chosen: &[Chosen],
    outside: Outside<'_>,
) -> (Option<Design>, Vec<Diagnostic>) {
    let w = program.values(outside).with_chosen(chosen);
    let design = design::build_part(&w, context, of);
    let found = design::diagnostics(&w, design.as_ref());
    (design, found)
}
/// The module `def` as its own root in the unnamed context, as [`build`].
pub fn build_module(
    program: &KeyedProgram,
    def: DefId,
    outside: Outside<'_>,
) -> (Option<Design>, Vec<Diagnostic>) {
    let w = program.values(outside);
    let design = design::build_root(&w, def, Args::default());
    let found = design::diagnostics(&w, design.as_ref());
    (design, found)
}
/// The land patterns and the drawings of the parts of a design that [`build`] made, from the parts that did not change.
pub fn parts(program: &KeyedProgram, design: &Design, options: &Options) -> (Packages, Symbols) {
    let w = Values::with_keys(&program.checked, &program.keys);
    (packages::build(&w, design, options), symbols::build(&w, design))
}

#[comemo::memoize]
fn parsed(id: FileId, text: &str) -> Arc<Parsed> {
    ran(|c| &mut c.parsed);
    let tree = zap_syntax::parse(id, text);
    Arc::new(Parsed::new(tree.ast(), tree.diagnostics().to_vec(), text))
}

struct Unit<'c, 'p> {
    key: u128,
    ix: FileIx,
    checker: &'c RefCell<Checker<'p>>,
}

impl Hash for Unit<'_, '_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.key, self.ix).hash(state);
    }
}

#[comemo::memoize]
fn unit(unit: &Unit<'_, '_>) -> Arc<UnitTypes> {
    ran(|c| &mut c.units);
    Arc::new(unit.checker.borrow_mut().file_unit(unit.ix))
}

struct Call<'w, 'a> {
    /// The module and what its arguments refer to.
    keys: Vec<u128>,
    world: &'w Values<'a>,
    def: DefId,
    args: &'w Args,
    rates: Rates,
    /// Files with a content other than an earlier result was made from.
    changed: &'w Reads,
}

impl Hash for Call<'_, '_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let world = self.world.ports();
        (&self.keys, self.changed, world, self.def, self.args, &self.rates).hash(state);
    }
}

#[comemo::memoize]
fn fragment_of(call: &Call<'_, '_>) -> Arc<Fragment> {
    ran(|c| &mut c.fragments);
    Arc::new(elaborate(call.world, call.def, call.args.clone()))
}

pub(super) fn fragment(world: &Values<'_>, keys: &Keys, def: DefId, args: &Args) -> Arc<Fragment> {
    let mut refers = vec![keys.def(def)];
    refers.extend(args.stubs.iter().map(|kind| keys.def(*kind)));
    refers.extend(world.external_facts(def).into_iter().map(|fact| keys.def(fact)));
    for (_, value) in args.values.iter().chain(&args.ambient) {
        keys.value(world, value, &mut refers);
    }
    for patch in &args.patches {
        keys.patch(world, patch, &mut refers);
    }

    // Which files a call reads is known once it ran. A result that was made from other contents than the files have now
    // is asked for again with those contents in the key; each round knows more files, so there is an end.
    let mut changed = Reads::new();
    loop {
        let found = fragment_of(&Call {
            keys: refers.clone(),
            rates: world.rates(),
            world,
            def,
            args,
            changed: &changed,
        });
        let known = changed.len();
        for (path, hash) in &found.reads {
            let now = world.content(path).map(|bytes| bytes.hash());
            if now != *hash {
                changed.insert(path.clone(), now);
            }
        }
        if changed.len() == known {
            return found;
        }
    }
}
