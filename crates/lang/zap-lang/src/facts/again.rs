//! Lowering a design again after an edit that left its structure as it was: another value, reason, pose or wish.
//!
//! Such an edit changes a few fields of the design model and nothing about its instances, objects and links, nor about the
//! land patterns and drawings of its parts. [`Earlier::same`] decides whether an edit is one, from the two designs and not
//! from what was typed; every other edit lowers the whole design. What the facts state is read again each time: it is
//! linear in the facts and little work.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_geom::board::PartFootprint;
use zap_geom::footprint::Options;
use zap_model::fast::{FastMap, FastSet};
use zap_model::{Design as Model, Path};

use super::super::changes::Places;
use super::super::program::Program;
use super::super::query::design::{Design, Net};
use super::super::query::fragment::{Fragment, Match, Preference, Relation};
use super::super::query::outside::Reads;
use super::super::query::value::{CellRef, Loc, Sym};
use super::super::query::world::World;
use super::super::symbols::PartSymbol;
use super::layout::Poses;
use super::track::Tracks;
use crate::outcome::DerivedNet;

/// What `std::package::pattern` and the pads of a part are made from, and what `std::symbol::drawing` is.
const PACKAGE: [&str; 5] = ["package", "density", "land", "height", "pads"];
const SYMBOL: [&str; 1] = ["symbol"];

/// What lowering a design leaves for lowering it after the next edit.
#[derive(Clone, Debug)]
pub struct Kept {
    /// Before the facts say what stands beside the board.
    pub(super) model: Model,
    pub(super) nets: Arc<Vec<DerivedNet>>,
    pub(super) netlist_text: Arc<String>,
    pub(super) meanings: Arc<BTreeMap<Path, Vec<String>>>,
    pub(super) pin_meanings: Arc<BTreeMap<Path, Vec<String>>>,
    pub(super) declared_in: BTreeMap<String, String>,
    pub(super) tracks: Arc<Tracks>,
    /// `None` where one has to be made anew.
    pub(super) poses: Option<Poses>,
    pub(super) options: Options,
    /// The files that the land patterns and the drawings are made from.
    pub(super) reads: Reads,
    /// `None` where something is wrong with one: the findings hold places.
    pub(super) parts: Option<Arc<BTreeMap<Path, PartFootprint>>>,
    pub(super) symbols: Option<Arc<BTreeMap<Path, PartSymbol>>>,
}

/// A design that was lowered before an edit.
#[derive(Debug)]
pub struct Earlier<'e> {
    pub(in super::super) places: Places,
    pub(in super::super) program: &'e Program,
    pub(in super::super) design: &'e Design,
    pub(in super::super) kept: &'e Kept,
}

/// How a design with the structure of an earlier one differs from it.
#[derive(Debug, Default)]
pub(super) struct Same {
    /// The instances whose fragment is another one.
    pub touched: Vec<usize>,
    /// Those of them with another parameter, port or `out`.
    pub members: Vec<usize>,
    /// The fields of the design with another value, statement or wish.
    pub vars: FastSet<usize>,
}

impl Earlier<'_> {
    /// `None` where the structure is another one.
    pub(super) fn same(&self, w: &World<'_>, design: &Design) -> Option<Same> {
        let before = self.design;
        if before.instances.len() != design.instances.len()
            || before.nets.len() != design.nets.len()
            || before.context != design.context
            || before.settled.guards != design.settled.guards
            || !before.has_numbers_of(design)
        {
            return None;
        }
        let stays = |old: Loc, new: Loc| self.places.is_same((self.program, old), (w.program, new));
        let mut out = Same::default();
        // Many instances share a few fragments.
        let mut shapes: FastMap<(*const Fragment, *const Fragment), (bool, bool)> = FastMap::default();
        for (at, (old, new)) in before.instances.iter().zip(&design.instances).enumerate() {
            let is_other = old.path != new.path || old.fitted != new.fitted || old.depth != new.depth;
            if is_other || old.style != new.style {
                return None;
            }
            if Arc::ptr_eq(&old.fragment, &new.fragment) {
                continue;
            }
            let pair = (Arc::as_ptr(&old.fragment), Arc::as_ptr(&new.fragment));
            let (has_shape, has_members) = *shapes.entry(pair).or_insert_with(|| {
                let has_shape = has_shape_of(&old.fragment, &new.fragment, &stays);
                (has_shape, old.fragment.members == new.fragment.members)
            });
            if !has_shape {
                return None;
            }
            out.touched.push(at);
            if !has_members {
                out.members.push(at);
            }
            let cells = stated_anew(&old.fragment, &new.fragment, &stays);
            out.vars.extend(cells.filter_map(|cell| design.var(at, cell)));
        }
        let named = |(old, new): (&Net, &Net)| {
            old.name == new.name && old.kind == new.kind && stays(old.loc, new.loc)
        };
        let mut nets = before.nets.iter().zip(design.nets.iter());
        if !Arc::ptr_eq(&before.nets, &design.nets) && !nets.all(named) {
            return None;
        }
        let values = before.settled.values.iter().zip(&design.settled.values);
        let other = values.enumerate().filter(|(_, (old, new))| old != new);
        let changed: Vec<usize> = other.map(|(var, _)| var).collect();
        if !changed.is_empty() {
            out.vars.extend(wishes_that_read(design));
        }
        out.vars.extend(changed);
        Some(out)
    }

    /// The land patterns, if they are the same again.
    pub(super) fn parts(
        &self,
        w: &World<'_>,
        design: &Design,
        same: &Same,
        options: &Options,
    ) -> Option<Arc<BTreeMap<Path, PartFootprint>>> {
        let made = self
            .kept
            .parts
            .as_ref()
            .filter(|_| self.kept.options == *options)?;
        self.keeps(w, design, same, &PACKAGE).then(|| Arc::clone(made))
    }

    /// The drawings, if they are the same again.
    pub(super) fn symbols(
        &self,
        w: &World<'_>,
        design: &Design,
        same: &Same,
    ) -> Option<Arc<BTreeMap<Path, PartSymbol>>> {
        let made = self.kept.symbols.as_ref()?;
        self.keeps(w, design, same, &SYMBOL).then(|| Arc::clone(made))
    }

    fn keeps(&self, w: &World<'_>, design: &Design, same: &Same, members: &[&str]) -> bool {
        let unread = |(path, hash): (&_, &Option<_>)| w.content(path).map(|bytes| bytes.hash()) == *hash;
        let alike = |at: &usize| {
            let (old, new) = (&self.design.instances[*at], &design.instances[*at]);
            let member = |name: &&str| old.fragment.member(name) == new.fragment.member(name);
            members.iter().all(member)
        };
        self.kept.reads.iter().all(unread) && same.touched.iter().all(alike)
    }
}

/// The fields that one of two fragments of one shape says something about and the other does not say so. What `stays` holds
/// equal the model has moved already: places count from the top-level statement around them, so a longer value in a module
/// gives the patches below it others, and with them every instance that they reach.
fn stated_anew(
    old: &Fragment,
    new: &Fragment,
    stays: &dyn Fn(Loc, Loc) -> bool,
) -> impl Iterator<Item = CellRef> {
    /// What stands in both at the same position is the same.
    fn other<'f, T>(old: &'f [T], new: &'f [T], same: impl Fn(&T, &T) -> bool) -> Vec<&'f T> {
        let shared = old.len().min(new.len());
        let pairs = old.iter().zip(new).filter(|(a, b)| !same(a, b));
        let mut out: Vec<&'f T> = pairs.flat_map(|(a, b)| [a, b]).collect();
        out.extend(old.iter().skip(shared).chain(new.iter().skip(shared)));
        out
    }
    // Presets say which statements are defaults.
    let all = old.presets != new.presets;
    let same = |a: &Relation, b: &Relation| {
        !all && (&a.left, &a.right, a.narrows, a.guard) == (&b.left, &b.right, b.narrows, b.guard)
            && (&a.because, a.up) == (&b.because, b.up)
            && stays(a.loc, b.loc)
    };
    let relations = other(&old.relations, &new.relations, same).into_iter();
    let relations = relations.filter_map(|r| match r.left {
        Sym::Cell(cell, _) => Some(cell),
        _ => None,
    });
    let same = |a: &Preference, b: &Preference| {
        !all && (a.cell, &a.wish, &a.must, a.guard) == (b.cell, &b.wish, &b.must, b.guard)
            && stays(a.loc, b.loc)
    };
    let wishes = other(&old.preferences, &new.preferences, same)
        .into_iter()
        .map(|p| p.cell);
    relations.chain(wishes).collect::<Vec<_>>().into_iter()
}
/// The fields with a wish whose terms read other fields.
fn wishes_that_read(design: &Design) -> impl Iterator<Item = usize> {
    let all = design.instances.iter().enumerate();
    let all = all.flat_map(|(at, i)| i.fragment.preferences.iter().map(move |p| (at, p)));
    let reads = all.filter(|(_, p)| {
        let mut reads = false;
        let shape = p.wish.shape.iter().flat_map(|(_, args)| args);
        for value in p.wish.args.iter().chain(shape) {
            value.cells(&mut |_: CellRef, _, _| reads = true);
        }
        reads
    });
    reads.filter_map(|(at, p)| design.var(at, p.cell))
}

/// Whether two fragments give the design model the same instances, objects and links at places that `stays` holds equal.
fn has_shape_of(old: &Fragment, new: &Fragment, stays: &dyn Fn(Loc, Loc) -> bool) -> bool {
    fn all<T>(old: &[T], new: &[T], same: impl Fn(&T, &T) -> bool) -> bool {
        old.len() == new.len() && old.iter().zip(new).all(|(a, b)| same(a, b))
    }
    old.module == new.module
        && old.interfaces == new.interfaces
        && all(&old.points, &new.points, |a, b| {
            (&a.path, a.kind, a.role) == (&b.path, b.kind, b.role) && stays(a.loc, b.loc)
        })
        && all(&old.cells, &new.cells, |a, b| {
            (&a.path, a.role) == (&b.path, b.role) && stays(a.loc, b.loc)
        })
        && all(&old.children, &new.children, |a, b| {
            (&a.path, a.module, a.broken) == (&b.path, b.module, b.broken) && stays(a.loc, b.loc)
        })
        && all(&old.links, &new.links, |a, b| {
            (a.a, a.b) == (b.a, b.b) && stays(a.loc, b.loc)
        })
        && all(&old.meanings, &new.meanings, |a, b| {
            (&a.meaning, a.on, a.offer) == (&b.meaning, b.on, b.offer)
        })
        && all(&old.matches, &new.matches, |a, b| match (a, b) {
            (Match::Nc(p, a), Match::Nc(q, b)) | (Match::Rest(p, a), Match::Rest(q, b)) => {
                p == q && stays(*a, *b)
            }
            (Match::Broken(p), Match::Broken(q)) => p == q,
            _ => false,
        })
}
