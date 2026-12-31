//! Why nobody can say whether an `assert` holds (spec 8.5): the values it reads that are open, by name.

use std::collections::BTreeSet;

use zap_model::field::ValueSet;

use super::super::facts::dim_of_type;
use super::super::program::Space;
use super::super::ty::Ty;
use super::design::Design;
use super::fragment::CellRole;
use super::path::{Key, Path, Seg};
use super::quantity::Quantity;
use super::value::{CellRef, PointRef, Sym, Test, Value};
use super::world::World;

/// What keeps a condition open.
pub(super) struct Open {
    /// A phrase for each value: its name, its part, and what is missing.
    pub why: Vec<String>,
    /// The fields without any bound, by path.
    pub unbounded: Vec<Path>,
}

impl Design {
    /// Of the operands of tests that the instance `at` leaves open. A value without any bound is the reason where there
    /// is one, else the ranges are.
    pub(super) fn open_values(&self, w: &World<'_>, at: usize, tests: &[(Test, &Sym, &Sym)]) -> Open {
        let mut seen = BTreeSet::new();
        let mut cells = Vec::new();
        for side in tests.iter().flat_map(|(_, a, b)| [a, b]) {
            side.cells(&mut |cell, _, _| {
                if let Some(var) = self.var(at, cell).filter(|v| seen.insert(*v)) {
                    cells.push((cell, self.value(var)));
                }
            });
        }
        let (mut without, mut ranges) = (Vec::new(), Vec::new());
        let mut unbounded = Vec::new();
        for (cell, set) in cells.iter().filter(|(_, set)| set.single().is_none()) {
            let Some(field) = self.named_field(w, at, *cell) else {
                continue;
            };
            let Field { path, said, ty } = field;
            let written = |q: &Quantity| in_units(w, ty.as_ref(), q);
            if !set.is_entire() {
                ranges.push(format!("{said} is {}", written(set)));
                continue;
            }
            without.push(match set.nominal {
                Some(typical) => format!(
                    "{said} is only typical ({}), no limit is stated",
                    written(&Quantity::point(typical))
                ),
                None => match self.provider(w, at, *cell) {
                    Some(by) => format!("nothing states {said}: {by} provides it, which sets no field"),
                    None => format!("nothing states {said}"),
                },
            });
            unbounded.push(path);
        }
        Open {
            why: if without.is_empty() { ranges } else { without },
            unbounded,
        }
    }

    fn named_field(&self, w: &World<'_>, at: usize, cell: CellRef) -> Option<Field> {
        let (at, i) = match cell {
            CellRef::Own(i) => (at, i),
            CellRef::Child(child, i) => (*self.instances.get(at)?.children.get(child as usize)?, i),
            CellRef::Net(point, field) => {
                let net = self.nets.get(self.net(at, point)?)?;
                let field = w
                    .signatures
                    .interfaces
                    .get(&net.kind)?
                    .fields
                    .get(field as usize)?;
                let path = net.name.child(field.name.as_str());
                return Some(Field {
                    said: format!("`{path}`"),
                    path,
                    ty: Some(field.ty.clone()),
                });
            }
        };
        let instance = self.instances.get(at)?;
        let fragment = &instance.fragment;
        let cell = fragment.cells.get(i as usize)?;
        let ty = match cell.path.segs().split_last() {
            Some((Seg::Name(name), above)) => {
                let sig = w.signatures.modules.get(&fragment.module);
                match cell.role {
                    CellRole::Parameter => sig.and_then(|s| s.param(name)).map(|p| p.ty.clone()),
                    CellRole::Out => sig.and_then(|s| s.out(name)).map(|m| m.ty.clone()),
                    CellRole::Field => {
                        let of = fragment.interfaces.iter().find(|(path, _)| path.segs() == above);
                        let of = of.and_then(|(_, def)| w.signatures.interfaces.get(def));
                        of.and_then(|i| i.fields.iter().find(|f| f.name == **name))
                            .map(|f| f.ty.clone())
                    }
                    CellRole::Stub | CellRole::Cut => None,
                }
            }
            _ => None,
        };
        let path = instance.path.join(&cell.path);
        let said = match instance.path.is_root() {
            true => format!("`{path}`"),
            false => format!("`{path}` of `{}`", w.name(fragment.module)),
        };
        Some(Field { path, said, ty })
    }

    /// The first part that provides the field of a net (spec 9.3).
    fn provider(&self, w: &World<'_>, at: usize, cell: CellRef) -> Option<String> {
        let CellRef::Net(point, field) = cell else {
            return None;
        };
        let net = self.net(at, point)?;
        let kind = self.nets.get(net)?.kind;
        let field = &w
            .signatures
            .interfaces
            .get(&kind)?
            .fields
            .get(field as usize)?
            .name;
        let provision = w.program.std_def("electrical", Space::Value, "Provision");
        let mut facts = self.facts().filter(|(_, f)| Some(f.value.def) == provision);
        facts.find_map(|(by, fact)| {
            let Some(Value::Point(at)) = fact.value.field("at").map(Value::plain) else {
                return None;
            };
            let bounds = fact.value.field("bounds")?.elements()?;
            let gives = bounds
                .iter()
                .any(|(key, _)| *key == Key::Name(field.as_str().into()));
            let of = self.point_of(by, *at)?;
            (gives && self.net(by, *at) == Some(net)).then_some(of)
        })
    }

    fn point_of(&self, at: usize, point: PointRef) -> Option<String> {
        let (at, i) = self.point(at, point)?;
        let instance = self.instances.get(at)?;
        let point = instance.fragment.points.get(i as usize)?;
        Some(format!("`{}`", instance.path.join(&point.path)))
    }
}

struct Field {
    path: Path,
    /// With its part, for a sentence.
    said: String,
    ty: Option<Ty>,
}

/// With the unit of its type, where it has one: `320mV`.
fn in_units(w: &World<'_>, ty: Option<&Ty>, q: &Quantity) -> String {
    match ty.and_then(|ty| dim_of_type(w, ty)) {
        Some(dim) => ValueSet::quantity_parts(dim, q.parts().iter().copied()).to_string(),
        None => q.to_string(),
    }
}
