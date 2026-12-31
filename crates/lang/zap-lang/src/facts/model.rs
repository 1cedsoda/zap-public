//! The circuit of a design as the design model: instances with their ports and parameters, nets, fields, meanings.
//!
//! An object of the model has a type by name, one per shape. A shape depends on the arguments, so a module or an
//! interface that occurs in several shapes gets one definition for each: `LedBar`, `LedBar#2`.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use zap_base::diag::Span;
use zap_base::num::{Bound, Limits};
use zap_base::units::{self, Base};
use zap_base::world::Root;
use zap_model::fast::{FastMap, FastSet};
use zap_model::field::{Atom, Origin, ValueSet};
use zap_model::{
    Collection, ComponentDef, FieldDecl, InterfaceDef, ModelError, Move, Moves, Path, PortType, Range,
    Segment, Value,
};

use super::super::program::{DefId, Space};
use super::super::query::design::{Instance, Net, View};
use super::super::query::fragment::{Bearer, CellRole, Child, Fragment, Match, PointRole};
use super::super::query::path::{Key, Path as LocalPath, Seg};
use super::super::query::quantity::Quantity;
use super::super::query::union::Classes;
use super::super::query::value::{self, CellRef, MeaningRef, PointRef};
use super::super::query::world::World;
use super::super::sig::Member;
use super::super::ty::{Dim, Ty};
use super::Lowered;
use super::again::{Earlier, Same};
use super::read::Read;
use super::statement;
use crate::outcome::{DerivedNet, Obligation, PinSpec, SpecKind};

/// A key as a segment of the model: `0`, `"in"`, `Vbus`, `(0, 1)`.
pub(super) fn segment(key: &Key) -> Segment {
    match key {
        Key::Int(i) => match u32::try_from(*i) {
            Ok(i) => Segment::Index(i),
            Err(_) => Segment::Key(zap_model::Key::Atom(i.to_string().as_str().into())),
        },
        Key::Name(name) => Segment::Key(zap_model::Key::Name((&**name).into())),
        Key::Variant(_, name) => Segment::Key(zap_model::Key::Atom((&**name).into())),
        Key::Tuple(_) => Segment::Key(zap_model::Key::Atom(key.to_string().as_str().into())),
    }
}

/// A segment of a path as one of the model.
pub(super) fn seg(of: &Seg) -> Segment {
    match of {
        Seg::Name(name) => Segment::Name((&**name).into()),
        Seg::Key(key) => segment(key),
        Seg::Made(function) => Segment::Made((&**function).into()),
    }
}

pub(in super::super) fn path(of: &LocalPath) -> Path {
    Path::from_segments(of.segs().iter().map(seg).collect())
}

/// The lines `span` stands on if nothing else is there, else `span`.
fn whole_lines(text: &str, span: Span) -> Span {
    let (start, end) = (span.start as usize, span.end as usize);
    let (Some(before), Some(after)) = (text.get(..start), text.get(end..)) else {
        return span;
    };
    let from = before.rfind('\n').map_or(0, |at| at + 1);
    let to = after.find('\n').map_or(text.len(), |at| end + at + 1);
    let alone = [text.get(from..start), text.get(end..to)]
        .iter()
        .all(|around| around.is_some_and(|t| t.trim().is_empty()));
    match (u32::try_from(from), u32::try_from(to)) {
        (Ok(from), Ok(to)) if alone => Span::new(span.file, from, to),
        _ => span,
    }
}
/// What stands at a path of an instance: a net, an interface, a collection.
#[derive(Default)]
struct Shape {
    net: bool,
    interface: Option<DefId>,
    fields: BTreeMap<String, units::Dim>,
    below: BTreeMap<Seg, Shape>,
}

impl Shape {
    fn at(&mut self, path: &[Seg]) -> &mut Shape {
        let mut here = self;
        for seg in path {
            here = here.below.entry(seg.clone()).or_default();
        }
        here
    }
}

/// The definitions of one name, one per shape. The key of a shape is its debug text: it has no order of its own.
#[derive(Default)]
struct Definitions {
    known: BTreeMap<(DefId, String), String>,
    names: BTreeMap<String, u32>,
}

impl Definitions {
    /// The name for a shape, and whether it is new.
    fn name(&mut self, def: DefId, name: &str, shape: String) -> (String, bool) {
        let key = (def, shape);
        if let Some(known) = self.known.get(&key) {
            return (known.clone(), false);
        }
        let count = self.names.entry(name.to_owned()).or_default();
        *count += 1;
        let made = match *count {
            1 => name.to_owned(),
            n => format!("{name}#{n}"),
        };
        self.known.insert(key, made.clone());
        (made, true)
    }
}

/// The names of the instances in a fragment.
fn child_names(fragment: &Fragment) -> BTreeSet<Arc<str>> {
    let first = |child: &Child| match child.path.segs().first() {
        Some(Seg::Name(name)) => Some(Arc::clone(name)),
        _ => None,
    };
    fragment.children.iter().filter_map(first).collect()
}
/// What all instances of one fragment have in common.
struct Prepared {
    component: String,
    nets: Vec<(String, PortType, Span)>,
    params: Vec<(String, Value)>,
}

/// What the points and fields of a fragment declare.
struct Declared {
    root: Shape,
    params: BTreeMap<String, FieldDecl>,
    fields: BTreeMap<String, FieldDecl>,
    /// The dimension of each field, `None` for one the model has no dimension for.
    cells: Rc<[Option<units::Dim>]>,
}

struct Builder<'b, 'r, 'a> {
    read: &'b Read<'r, 'a>,
    out: &'b mut Lowered,
    components: Definitions,
    interfaces: Definitions,
    prepared: BTreeMap<*const Fragment, Prepared>,
    dims: FastMap<*const Fragment, Rc<[Option<units::Dim>]>>,
}

pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    let mut builder = Builder::new(read, out);
    builder.instances();
    builder.out.anew = builder.fields(None).len();
    builder.connect();
    builder.meanings();
    builder.specs();
    builder.obligations();
    builder.moves();
}

/// The model of a design with the structure of an earlier one, from the model of that. `None` where a place of the earlier
/// one is gone.
pub(super) fn again(read: &Read<'_, '_>, earlier: &Earlier<'_>, same: &Same) -> Option<Lowered> {
    let kept = earlier.kept;
    let mut out = Lowered {
        design: kept.model.clone(),
        nets: Arc::clone(&kept.nets),
        netlist_text: Arc::clone(&kept.netlist_text),
        meanings: Arc::clone(&kept.meanings),
        pin_meanings: Arc::clone(&kept.pin_meanings),
        declared_in: kept.declared_in.clone(),
        ..Lowered::default()
    };
    let mut builder = Builder::new(read, &mut out);
    builder.retract(same);
    if !earlier.places.are_still() {
        builder.out.design = builder.out.design.at_places(&|span| earlier.places.now(span))?;
    }
    builder.params(same);
    let mut anew = builder.fields(Some(&same.vars));
    anew.extend(&same.members);
    builder.out.anew = anew.len();
    builder.specs();
    builder.obligations();
    builder.moves();
    Some(out)
}
impl<'b, 'r, 'a> Builder<'b, 'r, 'a> {
    fn new(read: &'b Read<'r, 'a>, out: &'b mut Lowered) -> Builder<'b, 'r, 'a> {
        Builder {
            read,
            out,
            components: Definitions::default(),
            interfaces: Definitions::default(),
            prepared: BTreeMap::new(),
            dims: FastMap::default(),
        }
    }

    // ---- over an edit ---------------------------------------------------------------------------------------------------------

    /// Takes back what an earlier design said about the fields of `same`.
    fn retract(&mut self, same: &Same) {
        if same.vars.is_empty() {
            return;
        }
        let design = self.read.design;
        for (at, instance) in design.instances.iter().enumerate() {
            let own = |i: usize| design.var(at, CellRef::Own(u32::try_from(i).unwrap_or(u32::MAX)));
            let cells = instance.fragment.cells.iter().enumerate();
            for (i, cell) in cells.filter(|(i, _)| own(*i).is_some_and(|v| same.vars.contains(&v))) {
                let here = self.read.path_of(at);
                let locals = self.read.locals(&instance.fragment);
                self.out.design.reopen_field(&here.join(&locals.cells[i]));
                if let (CellRole::Parameter, Some(Seg::Name(param))) = (cell.role, cell.path.segs().first()) {
                    self.out.design.forget_param(&here, param);
                }
            }
        }
        for (_, field, net) in self.net_fields(Some(&same.vars)) {
            let name = path(&net.name).child(field.name.as_str());
            self.out.design.remove_field(&name);
        }
    }

    /// The parameters that are no fields, of the instances `same` names.
    fn params(&mut self, same: &Same) {
        for at in &same.members {
            let fragment = &self.read.design.instances[*at].fragment;
            let here = self.read.path_of(*at);
            for param in self
                .read
                .w
                .signatures
                .modules
                .get(&fragment.module)
                .iter()
                .flat_map(|s| &s.params)
            {
                if let Some(name) = param.name.as_ref().filter(|_| dim_of(&param.ty).is_none()) {
                    self.out.design.forget_param(&here, name);
                }
            }
            for (name, value) in self.plain_params(fragment) {
                let made = self.out.design.record_param(&here, &name, value);
                self.check(made);
            }
        }
    }

    /// The fields of the nets, or of these those in `only`: the number, the declaration and the net.
    fn net_fields(&self, only: Option<&FastSet<usize>>) -> Vec<(usize, &'a Member, &'r Net)> {
        let design = self.read.design;
        let mut out = Vec::new();
        for (at, net) in design.nets.iter().enumerate() {
            let Some(sig) = self.read.w.signatures.interfaces.get(&net.kind) else {
                continue;
            };
            for (i, field) in sig.fields.iter().enumerate() {
                let var = u16::try_from(i).ok().and_then(|i| design.net_var(at, i));
                if let Some(var) = var.filter(|v| only.is_none_or(|only| only.contains(v))) {
                    out.push((var, field, net));
                }
            }
        }
        out
    }
    /// Keeps the first thing the model refuses. The query core has checked the design, so it is a defect of ours, and
    /// what the model did take is still worth showing.
    fn check(&mut self, result: Result<(), ModelError>) {
        if let Err(error) = result {
            self.out.refused.get_or_insert_with(|| super::said(&error));
        }
    }

    // ---- instances ------------------------------------------------------------------------------------------------------

    fn instances(&mut self) {
        let design = self.read.design;
        for (at, instance) in design.instances.iter().enumerate() {
            // Of a module that is not found there is nothing to say; the name has its finding.
            if instance.fragment.module == DefId::NONE {
                continue;
            }
            self.prepare(&instance.fragment);
            let Some(prepared) = self.prepared.get(&Arc::as_ptr(&instance.fragment)) else {
                continue;
            };
            let here = self.read.path_of(at);
            let span = self.read.span_of(at);
            let made = self
                .out
                .design
                .instantiate(here.clone(), &prepared.component, span);
            let nets = prepared.nets.clone();
            let params = prepared.params.clone();
            self.check(made);
            for (name, ty, span) in nets {
                let made = self.out.design.declare_net(here.child(name.as_str()), ty, span);
                self.check(made);
            }
            for (name, value) in params {
                let made = self.out.design.record_param(&here, &name, value);
                self.check(made);
            }
            if !instance.fitted {
                self.out.design.leave_out(here.clone());
            }
            self.collections(instance, &here);
        }
    }

    /// The moves for whoever keeps something by path outside of the sources; those the query core refused are left out.
    fn moves(&mut self) {
        let program = self.read.w.program;
        let used = self.read.design.used();
        let mut moves = Vec::new();
        for (at, instance) in self.read.design.instances.iter().enumerate() {
            if instance.fragment.moves.is_empty() {
                continue;
            }
            let here = self.read.path_of(at);
            for m in &instance.fragment.moves {
                let (Some(old), Some(new)) = (m.old.exact_path(), m.new.exact_path()) else {
                    continue;
                };
                let (old, new) = (here.join(&path(&old)), here.join(&path(&new)));
                if self.out.design.names(&old) || !self.out.design.names(&new) {
                    continue;
                }
                let span = m.loc.span(program);
                moves.push(Move {
                    old,
                    new,
                    span,
                    lines: whole_lines(&program.file(m.loc.file).text, span),
                    used: used.contains(&m.loc),
                });
            }
        }
        self.out.design.set_moves(Moves::new(moves));
    }
    /// The collections of the children, before the children themselves.
    fn collections(&mut self, instance: &Instance, here: &Path) {
        let mut found: BTreeMap<LocalPath, (Vec<Key>, DefId, Span)> = BTreeMap::new();
        let known = instance
            .fragment
            .children
            .iter()
            .filter(|c| c.module != DefId::NONE);
        for child in known {
            let (Some(of), Some(Seg::Key(key))) = (child.path.collection(), child.path.segs().last()) else {
                continue;
            };
            let span = child.loc.span(self.read.w.program);
            let entry = found
                .entry(of)
                .or_insert_with(|| (Vec::new(), child.module, span));
            entry.0.push(key.clone());
        }
        for (of, (keys, module, span)) in found {
            let child = instance
                .fragment
                .children
                .iter()
                .find(|c| c.path.collection().as_ref() == Some(&of));
            let Some(child) = child else { continue };
            self.prepare(&child.body);
            let Some(prepared) = self.prepared.get(&Arc::as_ptr(&child.body)) else {
                continue;
            };
            debug_assert_eq!(module, child.module);
            let component = prepared.component.clone();
            let collection = match keys_of(&keys) {
                Keys::Array(len) => Collection::Array(len),
                Keys::Keyed(keys) => Collection::Keyed(keys),
            };
            let at = here.join(&path(&of));
            let made = self
                .out
                .design
                .declare_collection(at, &component, collection, span);
            self.check(made);
        }
    }

    fn prepare(&mut self, fragment: &Arc<Fragment>) {
        let key = Arc::as_ptr(fragment);
        if self.prepared.contains_key(&key) {
            return;
        }
        let w = self.read.w;
        let Declared {
            root, params, fields, ..
        } = self.declared(fragment);
        let mut roles: BTreeMap<Arc<str>, (PointRole, Span)> = BTreeMap::new();
        for point in fragment.points.iter().filter(|p| p.role.is_named()) {
            if let Some(Seg::Name(name)) = point.path.segs().first() {
                roles
                    .entry(Arc::clone(name))
                    .or_insert_with(|| (point.role, point.loc.span(w.program)));
            }
        }
        let mut ports = BTreeMap::new();
        let mut nets = Vec::new();
        let children = child_names(fragment);
        for (seg, shape) in &root.below {
            let Seg::Name(name) = seg else { continue };
            // What a port of a child was given in place is there with the child.
            if children.contains(name) {
                continue;
            }
            // An interface value whose nets are all nets of others has fields only.
            let (role, span) = roles
                .get(name)
                .copied()
                .unwrap_or((PointRole::Member, Span::DETACHED));
            let ty = self.port_type(shape);
            if role == PointRole::Port {
                ports.insert(name.to_string(), ty);
            } else {
                nets.push((name.to_string(), ty, span));
            }
        }
        let part = w.is_component(fragment.module);
        let name = w.name(fragment.module);
        let shape = format!("{ports:?} {:?} {:?}", params.keys(), fields.keys());
        let (component, new) = self.components.name(fragment.module, name, shape);
        if new {
            let made = self.out.design.define_component(ComponentDef {
                name: component.clone(),
                part,
                params,
                ports,
                fields,
            });
            self.check(made);
            let file = w.program.file(w.program.def(fragment.module).file);
            if file.path.root == Root::Project {
                self.out
                    .declared_in
                    .insert(component.clone(), file.path.path.to_string());
            }
        }
        let params = self.plain_params(fragment);
        self.prepared.insert(
            key,
            Prepared {
                component,
                nets,
                params,
            },
        );
    }

    /// The values of the parameters that are no fields.
    fn plain_params(&self, fragment: &Fragment) -> Vec<(String, Value)> {
        let sig = self.read.w.signatures.modules.get(&fragment.module);
        let plain = fragment.members.iter().filter_map(|(name, value)| {
            let ty = &sig?.param(name)?.ty;
            // A quantity is a field; what it settled to is recorded with the fields.
            let value = if dim_of(ty).is_some() {
                None
            } else {
                self.read.plain(value, Some(ty), fragment)
            };
            Some((name.to_string(), value?))
        });
        plain.collect()
    }

    /// The dimension of each field of a fragment.
    fn dims(&mut self, fragment: &Arc<Fragment>) -> Rc<[Option<units::Dim>]> {
        match self.dims.get(&Arc::as_ptr(fragment)) {
            Some(known) => Rc::clone(known),
            None => self.declared(fragment).cells,
        }
    }

    fn declared(&mut self, fragment: &Arc<Fragment>) -> Declared {
        let w = self.read.w;
        let mut root = Shape::default();
        for point in fragment.points.iter().filter(|p| p.role.is_named()) {
            root.at(point.path.segs()).net = true;
        }
        for (at, def) in &fragment.interfaces {
            root.at(at.segs()).interface = Some(*def);
        }
        let sig = w.signatures.modules.get(&fragment.module);
        let mut cells = Vec::with_capacity(fragment.cells.len());
        let children = child_names(fragment);
        let mut params = BTreeMap::new();
        let mut fields = BTreeMap::new();
        for cell in &fragment.cells {
            let Some((Seg::Name(name), above)) = cell.path.segs().split_last() else {
                cells.push(None);
                continue;
            };
            if matches!(above.first(), Some(Seg::Name(first)) if children.contains(first)) {
                cells.push(None);
                continue;
            }
            let ty = match cell.role {
                CellRole::Stub | CellRole::Cut => None,
                CellRole::Parameter => sig.and_then(|s| s.param(name)).map(|p| &p.ty),
                CellRole::Out => sig.and_then(|s| s.out(name)).map(|m| &m.ty),
                CellRole::Field => {
                    let of = root
                        .at(above)
                        .interface
                        .and_then(|def| w.signatures.interfaces.get(&def));
                    of.and_then(|i| i.fields.iter().find(|f| f.name == **name))
                        .map(|f| &f.ty)
                }
            };
            let dim = ty.and_then(dim_of).and_then(|d| self.read.dim(d));
            cells.push(dim);
            let Some(dim) = dim else { continue };
            let decl = || FieldDecl::new(ValueSet::quantity_any(dim));
            match cell.role {
                CellRole::Stub | CellRole::Cut => {}
                CellRole::Parameter => drop(params.insert(name.to_string(), decl())),
                CellRole::Out => drop(fields.insert(name.to_string(), decl())),
                CellRole::Field => drop(root.at(above).fields.insert(name.to_string(), dim)),
            }
        }
        let cells: Rc<[_]> = cells.into();
        self.dims.insert(Arc::as_ptr(fragment), Rc::clone(&cells));
        Declared {
            root,
            params,
            fields,
            cells,
        }
    }
    fn port_type(&mut self, shape: &Shape) -> PortType {
        if shape.net {
            return PortType::Net;
        }
        let keys: Vec<Key> = shape
            .below
            .keys()
            .filter_map(|seg| match seg {
                Seg::Key(key) => Some(key.clone()),
                Seg::Name(_) | Seg::Made(_) => None,
            })
            .collect();
        if let (None, Some(first)) = (shape.interface, shape.below.values().next())
            && keys.len() == shape.below.len()
        {
            let elem = self.port_type(first);
            // The other shapes are named, too, so that a collection of mixed ones keeps the first one's type.
            return match keys_of(&keys) {
                Keys::Array(len) => PortType::array(elem, len),
                Keys::Keyed(keys) => PortType::keyed(elem, keys),
            };
        }
        let mut members = BTreeMap::new();
        for (seg, below) in &shape.below {
            if let Seg::Name(name) = seg {
                members.insert(name.to_string(), self.port_type(below));
            }
        }
        let Some(def) = shape.interface else {
            // Only nets, interfaces and collections of them have paths.
            return PortType::Net;
        };
        let text = format!("{members:?} {:?}", shape.fields);
        let (name, new) = self.interfaces.name(def, self.read.w.name(def), text);
        if new {
            let fields = shape.fields.iter();
            let made = self.out.design.define_interface(InterfaceDef {
                name: name.clone(),
                members,
                fields: fields
                    .map(|(n, dim)| (n.clone(), FieldDecl::new(ValueSet::quantity_any(*dim))))
                    .collect(),
            });
            self.check(made);
        }
        PortType::Interface(name)
    }

    // ---- fields ------------------------------------------------------------------------------------------------------------

    /// What the fields settled to and what is stated about them, of all or of those in `only`, and the instances they are
    /// of.
    fn fields(&mut self, only: Option<&FastSet<usize>>) -> FastSet<usize> {
        let mut anew = FastSet::default();
        if only.is_some_and(FastSet::is_empty) {
            return anew;
        }
        let design = self.read.design;
        let mut names = statement::Names::new();
        let wished = statement::wished(design);
        for (at, instance) in design.instances.iter().enumerate() {
            let var = |i: usize| design.var(at, CellRef::Own(u32::try_from(i).unwrap_or(u32::MAX)));
            let is_in = |i: usize| only.is_none_or(|only| var(i).is_some_and(|v| only.contains(&v)));
            if only.is_some() && !(0..instance.fragment.cells.len()).any(is_in) {
                continue;
            }
            anew.insert(at);
            let here = self.read.path_of(at);
            let locals = self.read.locals(&instance.fragment);
            let dims = self.dims(&instance.fragment);
            for (i, cell) in instance.fragment.cells.iter().enumerate() {
                let Some(dim) = dims.get(i).copied().flatten().filter(|_| is_in(i)) else {
                    continue;
                };
                let set = design.field(at, CellRef::Own(u32::try_from(i).unwrap_or(u32::MAX)));
                let var = var(i);
                let is_wished = var.is_some_and(|v| wished.contains(&v));

                if set.is_unstated() && !is_wished {
                    continue;
                }
                let name = here.join(&locals.cells[i]);
                self.settle(&name, dim, &set, cell.loc.span(self.read.w.program));
                if let Some(var) = var {
                    names.entry(var).or_default().push((name.clone(), dim));
                }
                if set.is_entire() {
                    continue;
                }
                if let (CellRole::Parameter, Some(Seg::Name(param))) = (cell.role, cell.path.segs().first()) {
                    let made = self
                        .out
                        .design
                        .record_param(&here, param, quantity_value(&set, dim));
                    self.check(made);
                }
            }
        }
        for (var, field, net) in self.net_fields(only) {
            let set = design.value(var);
            let Some(dim) = dim_of(&field.ty).and_then(|d| self.read.dim(d)) else {
                continue;
            };
            if set.is_unstated() {
                continue;
            }
            let name = path(&net.name).child(field.name.as_str());
            let decl = FieldDecl::new(ValueSet::quantity_any(dim));
            let made = self.out.design.declare_field(name.clone(), &decl);
            self.check(made);
            self.settle(&name, dim, &set, net.loc.span(self.read.w.program));
            names.entry(var).or_default().push((name, dim));
        }
        statement::state(self.read, self.out, &names);
        anew
    }

    fn settle(&mut self, field: &Path, dim: units::Dim, set: &Quantity, span: Span) {
        if !set.is_entire() {
            let parts = ValueSet::quantity_parts(dim, set.parts().iter().copied());
            let made = self.out.design.must(field, parts, Origin::derived(span));
            self.check(made.map(drop));
        }
        if let Some(nominal) = set.nominal {
            self.out.design.set_nominal(field, nominal);
        }
    }

    // ---- nets ----------------------------------------------------------------------------------------------------------------

    fn connect(&mut self) {
        let design = self.read.design;
        let read = self.read;
        let program = read.w.program;
        let named = |instance: usize, i: u32| -> Option<Path> {
            let of = &design.instances[instance];
            let point = of.fragment.points.get(i as usize)?;
            (point.role.is_named()).then(|| read.point_path(instance, i))
        };
        let last = design.instances.last();
        let mut joined = Classes::new(last.map_or(0, |i| i.first_point + i.fragment.points.len()));
        let number = |(instance, i): (usize, u32)| design.instances[instance].first_point + i as usize;
        // As written, where both sides have a name; a stub stands for a point of the caller and has none.
        for (at, instance) in design.instances.iter().enumerate() {
            for link in &instance.fragment.links {
                let (Some(a), Some(b)) = (design.point(at, link.a), design.point(at, link.b)) else {
                    continue;
                };
                if let (Some(x), Some(y)) = (named(a.0, a.1), named(b.0, b.1))
                    && a != b
                {
                    let made = self.out.design.connect(x, y, link.loc.span(program));
                    self.check(made);
                    joined.join(number(a), number(b));
                }
            }
            // `_: nc` covers the ports that no statement of this module connects.
            let linked: BTreeSet<PointRef> =
                instance.fragment.links.iter().flat_map(|l| [l.a, l.b]).collect();
            for m in &instance.fragment.matches {
                let (point, loc) = match m {
                    Match::Nc(point, loc) => (point, loc),
                    Match::Rest(point, loc) if !linked.contains(point) => (point, loc),
                    Match::Rest(..) | Match::Broken(_) => continue,
                };
                if let Some((i, p)) = design.point(at, *point)
                    && let Some(path) = named(i, p)
                {
                    let made = self.out.design.nc(&path, loc.span(program));
                    self.check(made);
                }
            }
        }
        let mut nets = Vec::new();
        for net in design.nets.iter() {
            let points = || {
                net.points
                    .iter()
                    .filter_map(|(i, p)| Some((*i, *p, named(*i, *p)?)))
            };
            let name = path(&net.name);
            let Some((i, p, _)) = points().find(|(.., path)| *path == name) else {
                continue;
            };
            let first = number((i, p));
            for (i, p, path) in points() {
                let point = number((i, p));
                if joined.find(point) != joined.find(first) {
                    let span = design.instances[i].fragment.points[p as usize].loc.span(program);
                    let made = self.out.design.connect(name.clone(), path, span);
                    self.check(made);
                    joined.join(point, first);
                }
            }
            if let Some(net) = self.derived(net, &name) {
                nets.push(net);
            }
        }
        nets.sort_by(|a, b| a.name.cmp(&b.name));
        self.out.nets = Arc::new(nets);
        self.out.netlist_text = Arc::new(design.netlist(self.read.w, None));
    }

    fn derived(&self, net: &Net, name: &Path) -> Option<DerivedNet> {
        let mut pins = Vec::new();
        let mut members = Vec::new();
        for (i, p) in &net.points {
            let of = &self.read.design.instances[*i];
            let Some(point) = of.fragment.points.get(*p as usize) else {
                continue;
            };
            if !point.role.is_named() {
                continue;
            }
            let at = self.read.point_path(*i, *p);
            if point.role == PointRole::Port && self.read.w.is_component(of.fragment.module) {
                pins.push(at.clone());
            }
            members.push(at);
        }
        pins.sort();
        members.sort();
        (!pins.is_empty()).then(|| DerivedNet {
            name: name.clone(),
            pins,
            members,
        })
    }

    // ---- meanings and requirements ---------------------------------------------------------------------------------------------

    fn names_of(&self, meanings: &[&MeaningRef]) -> Vec<String> {
        let all = meanings.iter().flat_map(|m| self.read.w.implied(m));
        let names: BTreeSet<String> = all.map(|m| self.name_of(&m)).collect();
        names.into_iter().collect()
    }

    fn name_of(&self, meaning: &MeaningRef) -> String {
        let mut name = self.read.w.name(meaning.def).to_owned();
        for member in &meaning.members {
            name.push('.');
            name.push_str(member);
        }
        name
    }

    fn meanings(&mut self) {
        let design = self.read.design;
        let (mut meanings, mut pin_meanings) = (BTreeMap::new(), BTreeMap::new());
        for (net, stated) in design.stated() {
            let of: Vec<&MeaningRef> = stated.iter().map(|(_, m, _)| *m).collect();
            let names = self.names_of(&of);
            meanings.insert(path(&design.nets[net].name), names);
        }
        for (at, instance) in design.instances.iter().enumerate() {
            if !self.read.w.is_component(instance.fragment.module) {
                continue;
            }
            let mut own: BTreeMap<u32, Vec<&MeaningRef>> = BTreeMap::new();
            for m in instance.fragment.meanings.iter().filter(|m| !m.offer) {
                if let Bearer::Point(PointRef::Own(i)) = m.on {
                    own.entry(i).or_default().push(&m.meaning);
                }
            }
            for (i, of) in own {
                let names = self.names_of(&of);
                pin_meanings.insert(self.read.point_path(at, i), names);
            }
        }
        self.out.meanings = Arc::new(meanings);
        self.out.pin_meanings = Arc::new(pin_meanings);
    }

    fn obligations(&mut self) {
        let w = self.read.w;
        let mut out = BTreeSet::new();
        for (at, fact) in self.read.facts("design", "Obligation") {
            let (Some(subject), Some(value::Value::Meaning(asked, _))) = (
                fact.value.field("subject"),
                fact.value.field("by").map(value::Value::plain),
            ) else {
                continue;
            };
            // Nobody asks when a module states the obligation itself.
            let meaning = fact.meaning.as_ref().map(|m| self.name_of(m)).unwrap_or_default();
            for net in self.read.nets(at, subject) {
                if self.out.nets.binary_search_by(|n| n.name.cmp(&net)).is_ok() {
                    out.insert(Obligation {
                        net,
                        meaning: meaning.clone(),
                        requirement: self.name_of(asked),
                        span: fact.loc.span(w.program),
                    });
                }
            }
        }
        self.out.obligations = out.into_iter().collect();
    }

    fn specs(&mut self) {
        let w = self.read.w;
        let std = |name: &str| w.program.std_def("electrical", Space::Value, name);
        let (require, provide, closed) = (std("Requirement"), std("Provision"), std("Unavailable"));
        for (at, fact) in self.read.design.facts() {
            let def = Some(fact.value.def);
            if def != require && def != provide && def != closed {
                continue;
            }
            let Some(subject) = fact.value.field("at") else {
                continue;
            };
            for (instance, i) in self.read.points(at, subject) {
                // A part that is not fitted requires and provides nothing.
                let Some(of) = self.read.design.instances.get(instance).filter(|i| i.fitted) else {
                    continue;
                };
                let Some(point) = of.fragment.points.get(i as usize) else {
                    continue;
                };
                let mut push = |kind| {
                    self.out.specs.push(PinSpec {
                        point: self.read.point_path(instance, i),
                        scope: self.read.path_of(at),
                        span: fact.loc.span(w.program),
                        guard: None,
                        kind,
                    });
                };
                if def == closed {
                    let reason = fact.value.field("because").and_then(text).unwrap_or_default();
                    push(SpecKind::Unavailable { reason });
                    continue;
                }
                let fields = w.signatures.interfaces.get(&point.kind);
                let level = fact.value.field("level").and_then(|v| self.read.variant(v));
                let bounds = fact.value.field("bounds").and_then(value::Value::elements);
                for (key, bound) in bounds.unwrap_or_default() {
                    let Key::Name(name) = key else { continue };
                    let ty = fields
                        .and_then(|f| f.fields.iter().find(|f| f.name == *name))
                        .map(|f| &f.ty);
                    let dim = ty.and_then(dim_of).and_then(|d| self.read.dim(d));
                    let (Some(dim), Some(set)) = (dim, self.read.quantity(at, &bound)) else {
                        continue;
                    };
                    let set = ValueSet::quantity_parts(dim, set.parts().iter().copied());
                    let field = name.to_string();
                    push(if def == provide {
                        SpecKind::Provide { field, set }
                    } else {
                        let abs_max = level == Some("abs_max");
                        SpecKind::Require { field, set, abs_max }
                    });
                }
            }
        }
    }
}

enum Keys {
    Array(u32),
    Keyed(Vec<zap_model::Key>),
}

/// `0..n` in any order is an array; everything else goes by key.
fn keys_of(keys: &[Key]) -> Keys {
    let mut sorted: Vec<&Key> = keys.iter().collect();
    sorted.sort();
    if sorted.iter().enumerate().all(|(i, k)| **k == Key::index(i)) {
        return Keys::Array(u32::try_from(keys.len()).unwrap_or(u32::MAX));
    }
    Keys::Keyed(
        keys.iter()
            .map(|key| match segment(key) {
                Segment::Key(key) => key,
                other => zap_model::Key::Atom(format!("{other:?}").as_str().into()),
            })
            .collect(),
    )
}

/// The dimension of a type in the model.
pub(in super::super) fn dim_of_type(w: &World<'_>, ty: &Ty) -> Option<units::Dim> {
    model_dim(w, dim_of(ty)?)
}

fn model_dim(w: &World<'_>, dim: &Dim) -> Option<units::Dim> {
    let mut out = units::Dim::NONE;
    for (def, exponent) in dim.exponents() {
        let base = match w.name(*def) {
            "Length" => Base::Length,
            "Mass" => Base::Mass,
            "Time" => Base::Time,
            "Current" => Base::Current,
            "Temperature" => Base::Temperature,
            "Amount" => Base::Amount,
            "Luminosity" => Base::Luminosity,
            "Angle" => Base::Angle,
            _ => return None,
        };
        out.exponents[base as usize] = i8::try_from(*exponent).ok()?;
    }
    Some(out)
}
fn dim_of(ty: &Ty) -> Option<&Dim> {
    match ty {
        Ty::Quantity(dim) => Some(dim),
        Ty::Option(of) | Ty::Choice(of) => dim_of(of),
        _ => None,
    }
}

pub(super) fn text(value: &value::Value) -> Option<String> {
    match value.plain() {
        value::Value::Str(text) | value::Value::Date(text) => Some(text.to_string()),
        value::Value::Some(of) => text(of),
        // `Text` (spec 15): the source text; a key stands for itself.
        value::Value::Struct(s) => {
            let part = |name| s.field(name).and_then(text);
            part("source").or_else(|| part("key"))
        }
        _ => None,
    }
}

fn quantity_value(set: &Quantity, dim: units::Dim) -> Value {
    let point = |b: Bound| Value::quantity(dim, Limits::point(b));
    let span = |limits: &Limits, nominal: Option<Bound>| {
        if let Some(one) = limits.point_value() {
            return point(one);
        }
        Value::range(Range::Span {
            min: limits.lower().map(point),
            max: limits.upper().map(point),
            nominal: nominal.map(point),
        })
    };
    match set.parts() {
        [one] => span(one, set.nominal),
        parts => Value::range(Range::Union(parts.iter().map(|p| span(p, None)).collect())),
    }
}

impl Read<'_, '_> {
    /// A dimension of the program as one of the model; `None` for one over a base of a project or money.
    fn dim(&self, dim: &Dim) -> Option<units::Dim> {
        model_dim(self.w, dim)
    }

    /// A value in the plain form of the model; `None` for what has none there (functions, modules, facts).
    fn plain(&self, value: &value::Value, ty: Option<&Ty>, within: &Fragment) -> Option<Value> {
        use value::Value as V;
        let ty = match ty {
            Some(Ty::Option(of) | Ty::Choice(of)) => Some(&**of),
            ty => ty,
        };
        Some(match value.plain() {
            V::Some(of) => self.plain(of, ty, within)?,
            V::Bool(b) => Value::Bool(*b),
            V::Int(i) => Value::Int(*i),
            V::Str(text) | V::Date(text) => Value::Str(text.to_string()),
            V::Quantity(q) => quantity_value(q, self.dim(dim_of(ty?)?)?),
            V::Choice(items) => {
                let items = items.iter().map(|v| self.plain(v, ty, within));
                Value::range(Range::Union(items.collect::<Option<_>>()?))
            }
            V::Variant { def, index, data } => {
                let (_, variants) = self.w.signatures.enums.get(def)?;
                let variant = variants.get(*index as usize)?;
                let mut fields = BTreeMap::new();
                for (i, (name, value)) in data.iter().enumerate() {
                    let name = name.as_ref().map_or_else(|| i.to_string(), ToString::to_string);
                    let ty = variant.data.get(i).map(|p| &p.ty);
                    if let Some(value) = self.plain(value, ty, within) {
                        fields.insert(name, value);
                    }
                }
                Value::Variant {
                    ty: self.w.name(*def).to_owned(),
                    variant: Atom::new(variant.name.as_str()),
                    fields,
                }
            }
            V::Struct(s) => {
                let sig = self.w.signatures.structs.get(&s.def)?;
                let fields = s.fields.iter().filter_map(|(name, value)| {
                    let ty = sig.fields.iter().find(|f| f.is(name)).map(|f| &f.ty);
                    Some((name.to_string(), self.plain(value, ty, within)?))
                });
                Value::Struct {
                    ty: self.w.name(s.def).to_owned(),
                    fields: fields.collect(),
                }
            }
            // The pins of a box symbol by group (`zap_model::schematic::BoxLayout::side`).
            V::List(groups) if is_pin_groups(ty) => {
                let group = |of: &V| -> Vec<String> {
                    let pins = of.elements().unwrap_or_default();
                    pins.iter().filter_map(|(_, pin)| pin_text(pin, within)).collect()
                };
                let groups: Vec<String> = groups.iter().map(|g| group(g).join(" ")).collect();
                Value::Str(groups.join(" | "))
            }
            V::List(items) => {
                let of = match ty {
                    Some(Ty::List(of)) => Some(&**of),
                    _ => None,
                };
                Value::List(items.iter().filter_map(|v| self.plain(v, of, within)).collect())
            }
            // The pads of each pin (`zap_geom::footprint::PinMap`).
            V::Map(entries) if matches!(ty, Some(Ty::Map(super::super::ty::Key::Of(k), _)) if **k == Ty::Pin) =>
            {
                let entry = |(key, pads): &(Key, V)| {
                    let pin = match key {
                        Key::Name(name) => name.to_string(),
                        key => key.to_string(),
                    };
                    format!("{pin}={}", pad_names(pads).join(","))
                };
                let entries: Vec<String> = entries.iter().map(entry).collect();
                Value::Str(entries.join(" "))
            }
            V::Point(_) => Value::Str(pin_text(value, within)?),
            _ => return None,
        })
    }

    pub(super) fn quantity(&self, at: usize, value: &value::Value) -> Option<Quantity> {
        Some(match value.plain() {
            value::Value::Int(i) => Quantity::point(*i),
            value::Value::Quantity(q) => (**q).clone(),
            value::Value::Sym(sym) => sym.eval(&View {
                design: self.design,
                at,
            }),
            value::Value::Some(of) => return self.quantity(at, of),
            _ => return None,
        })
    }
}

fn is_pin_groups(ty: Option<&Ty>) -> bool {
    matches!(ty, Some(Ty::List(group)) if matches!(&**group, Ty::List(pin) if **pin == Ty::Pin))
}

fn pin_text(pin: &value::Value, within: &Fragment) -> Option<String> {
    match pin.plain() {
        value::Value::Point(point) => within.point(*point).map(|(path, _)| path.to_string()),
        value::Value::Object(path) => Some(path.to_string()),
        _ => None,
    }
}

/// `1`, `"A4"`, `[1, 10]` or a `PadId`.
pub(super) fn pad_names(value: &value::Value) -> Vec<String> {
    match value.plain() {
        value::Value::Int(i) => vec![i.to_string()],
        value::Value::Str(name) => vec![name.to_string()],
        value::Value::List(items) => items.iter().flat_map(pad_names).collect(),
        value::Value::Struct(s) => s.field("names").map(pad_names).unwrap_or_default(),
        _ => Vec::new(),
    }
}
