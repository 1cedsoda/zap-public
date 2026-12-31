//! What the statements of a design say about its fields, beside the values they settled to: the sets as written with
//! their reasons, and the wishes. Tools show the first, the choice of parts goes by the second.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::units;
use zap_model::Path;
use zap_model::field::{Origin, ValueSet};

use super::super::query::design::{Design, View};
use super::super::query::fragment::Relation;
use super::super::query::value::{CellRef, Loc, Sym};
use super::Lowered;
use super::read::Read;
use super::relation;

/// The fields of the model by the field of the design: connecting two interfaces makes one field with several names.
pub(super) type Names = BTreeMap<usize, Vec<(Path, units::Dim)>>;

/// The design has settled before; the model refuses no set that contains what a field settled to.
pub(super) fn state(read: &Read<'_, '_>, out: &mut Lowered, names: &Names) {
    let design = read.design;
    let program = read.w.program;
    let mut refused = None;
    for (at, instance) in design.instances.iter().enumerate() {
        let depth = u32::try_from(instance.depth).unwrap_or(u32::MAX);
        let view = View { design, at };
        let fields = |cell: CellRef| {
            let var = design.var(at, cell);
            var.and_then(|v| Some((v, names.get(&v)?)))
        };
        for relation in &instance.fragment.relations {
            let Sym::Cell(cell, _) = relation.left else {
                continue;
            };
            // Most of a design carried over an edit is without names here, so this comes first.
            let Some((var, fields)) = fields(cell) else {
                continue;
            };
            if !design.settled.applies(at, relation.guard) || !is_constant(&relation.right) {
                continue;
            }
            let set = relation.right.eval(&view);
            if set.is_entire() || !set.contains(&design.value(var)) {
                continue;
            }
            let origin = origin(relation, default_at(read, at, cell), relation.loc.span(program));
            for (name, dim) in fields {
                let parts = ValueSet::quantity_parts(*dim, set.parts().iter().copied());
                let made = out.design.must(name, parts, origin.clone());
                refused = refused.or(made.err());
            }
        }
        for preference in &instance.fragment.preferences {
            let Some((_, fields)) = fields(preference.cell) else {
                continue;
            };
            if !design.settled.applies(at, preference.guard) {
                continue;
            }
            let Some(wish) = relation::prefer(read, at, &preference.wish) else {
                continue;
            };
            let origin = Origin::stated(preference.loc.span(program));
            for (name, _) in fields {
                let made = out.design.prefer(name, wish.clone(), origin.clone(), depth);
                refused = refused.or(made.err());
            }
        }
    }
    if let Some(error) = refused {
        out.refused.get_or_insert_with(|| super::said(&error));
    }
}

/// The fields that a wish is about: the model has them even where nothing narrows them.
pub(super) fn wished(design: &Design) -> BTreeSet<usize> {
    let instances = design.instances.iter().enumerate();
    instances
        .flat_map(|(at, i)| i.fragment.preferences.iter().map(move |p| (at, p)))
        .filter(|(at, p)| design.settled.applies(*at, p.guard))
        .filter_map(|(at, p)| design.var(at, p.cell))
        .collect()
}

/// Whether a set stands there as written; what is computed from other fields is a derived one.
fn is_constant(value: &Sym) -> bool {
    let mut reads = value.later().is_some() || value.has_query();
    value.cells(&mut |_, _, _| reads = true);
    !reads
}

/// Where the default of a parameter stands: the header of its module, or the `set` that replaces it.
fn default_at(read: &Read<'_, '_>, at: usize, cell: CellRef) -> Vec<Loc> {
    let CellRef::Own(i) = cell else { return Vec::new() };
    let fragment = &read.design.instances[at].fragment;
    let own = fragment.cells.get(i as usize).map(|c| c.loc);
    own.into_iter()
        .chain(fragment.presets.iter().map(|p| p.by))
        .collect()
}

fn origin(relation: &Relation, defaults: Vec<Loc>, span: zap_base::diag::Span) -> Origin {
    let origin = if defaults.contains(&relation.loc) {
        Origin::default_at(span)
    } else {
        Origin::stated(span)
    };
    match &relation.because {
        Some(reason) => origin.because(&**reason),
        None => origin,
    }
}
