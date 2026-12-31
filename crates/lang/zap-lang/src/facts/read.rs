//! What the values in facts refer to, seen from the instance that states them.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use zap_base::diag::Span;
use zap_model::Path as ModelPath;
use zap_model::fast::FastMap;

use super::super::packages::key_is;
use super::super::program::{DefId, Space};
use super::super::query::design::Design;
use super::super::query::facts::Fact;
use super::super::query::fragment::{Fragment, PointRole};
use super::super::query::path::Path;
use super::super::query::select::{Element, Selection};
use super::super::query::value::{PointRef, Query, Value};
use super::super::query::world::World;
use super::model::pad_names;
use super::track::{is_settled, track_path};
use super::{layers, model};

/// The data of a variant: its fields, with the names that have one.
pub(super) type Fields = [(Option<Arc<str>>, Value)];

/// The paths of a fragment as the design model says them, by position: shared by all instances of it.
pub(super) struct Locals {
    pub points: Vec<ModelPath>,
    pub cells: Vec<ModelPath>,
    children: Vec<ModelPath>,
}

/// A fact with the instance that states it.
type Stated<'r> = (usize, &'r Fact);
pub(super) struct Read<'r, 'a> {
    pub w: &'r World<'a>,
    pub design: &'r Design,
    /// The statement that makes each instance.
    spans: Vec<Span>,
    /// The instance around each instance.
    parents: Vec<Option<usize>>,
    pub selection: Selection<'r, 'a>,
    paths: OnceCell<Vec<ModelPath>>,
    /// By the address of the fragment, which `design` holds.
    locals: RefCell<FastMap<*const Fragment, Rc<Locals>>>,
    /// The facts in force by what they are of, in the order of the design.
    facts: OnceCell<FastMap<DefId, Rc<[Stated<'r>]>>>,
    /// The position of each fact in its fragment, by its address, which `design` holds.
    places: OnceCell<FastMap<*const Fact, u32>>,
    /// The tracks by their paths.
    tracks: OnceCell<FastMap<ModelPath, Stated<'r>>>,
}

impl<'r, 'a> Read<'r, 'a> {
    pub fn new(w: &'r World<'a>, design: &'r Design) -> Read<'r, 'a> {
        let mut spans = vec![Span::DETACHED; design.instances.len()];
        let mut parents = vec![None; design.instances.len()];
        if let (Some(first), Some(root)) = (spans.first_mut(), design.instances.first()) {
            *first = w.program.def(root.fragment.module).span;
        }
        for (around, instance) in design.instances.iter().enumerate() {
            for (child, at) in instance.fragment.children.iter().zip(&instance.children) {
                if let Some(span) = spans.get_mut(*at) {
                    *span = child.loc.span(w.program);
                }
                if let Some(parent) = parents.get_mut(*at) {
                    *parent = Some(around);
                }
            }
        }
        Read {
            w,
            design,
            spans,
            parents,
            selection: Selection::new(w, design),
            paths: OnceCell::new(),
            locals: RefCell::default(),
            facts: OnceCell::new(),
            places: OnceCell::new(),
            tracks: OnceCell::new(),
        }
    }

    /// The facts of the type `std::<module>::<name>` in force, each with the instance that states it.
    pub fn facts(&self, module: &str, name: &str) -> impl Iterator<Item = (usize, &'r Fact)> + use<'r> {
        let def = self.w.program.std_def(module, Space::Value, name);
        let facts = self.facts.get_or_init(|| {
            let mut of: FastMap<DefId, Vec<(usize, &'r Fact)>> = FastMap::default();
            // What the context states, it states about the root.
            let context = self.design.context.facts.iter().map(|fact| (0, fact));
            for (at, fact) in self.design.facts().chain(context) {
                of.entry(fact.value.def).or_default().push((at, fact));
            }
            of.into_iter().map(|(def, facts)| (def, facts.into())).collect()
        });
        let found = def.and_then(|def| facts.get(&def)).cloned();
        let found = found.unwrap_or_else(|| Rc::from([]));
        (0..found.len()).map(move |i| found[i])
    }

    /// The track at `path`; of several the first.
    pub fn track(&self, path: &ModelPath) -> Option<(usize, &'r Fact)> {
        let tracks = self.tracks.get_or_init(|| {
            let mut of = FastMap::default();
            for (at, fact) in self.facts("layout", "Track") {
                of.entry(track_path(self, at, fact)).or_insert((at, fact));
            }
            of
        });
        tracks.get(path).copied()
    }

    /// The facts in force that may be wrong in what they say of geometry and layers.
    pub fn doubtful_facts(&self) -> impl Iterator<Item = (usize, &'r Fact)> {
        let instances = self.design.instances.iter().enumerate();
        instances.flat_map(move |(at, instance)| {
            let of = &instance.fragment;
            let doubtful = of.doubtful.get_or_init(|| {
                let all = of.facts.iter().enumerate();
                let all = all.filter(|(_, fact)| self.may_be_wrong(at, fact));
                all.map(|(i, _)| i).collect()
            });
            let mut next = 0;
            let mut facts = of.facts.iter();
            let facts = doubtful.iter().filter_map(move |i| {
                let skipped = i - next;
                next = i + 1;
                facts.nth(skipped)
            });
            let in_force = facts.filter(move |f| self.design.settled.applies(at, f.guard));
            in_force.map(move |f| (at, f))
        })
    }

    /// `false` where neither the fields of a design nor the board in it can make what the fact says wrong: that holds for
    /// every instance of the fragment, in every design.
    fn may_be_wrong(&self, at: usize, fact: &Fact) -> bool {
        !fact.value.fields.iter().all(|(_, v)| is_settled(v))
            || !self.faults_of(at, fact).is_empty()
            || layers::has_doubtful_role(self.w, fact)
    }

    /// A fact of the design as one of its elements.
    pub fn element(&self, at: usize, fact: &Fact) -> Element {
        let places = self.places.get_or_init(|| {
            let fragments = self.design.instances.iter().map(|i| &i.fragment);
            fragments
                .flat_map(|f| f.facts.iter().map(std::ptr::from_ref).zip(0..))
                .collect()
        });
        Element::Fact(
            at,
            places.get(&std::ptr::from_ref(fact)).copied().unwrap_or(u32::MAX),
        )
    }
    pub fn parent(&self, instance: usize) -> Option<usize> {
        self.parents.get(instance).copied().flatten()
    }

    pub fn depth(&self, instance: usize) -> usize {
        self.design.instances.get(instance).map_or(0, |i| i.depth)
    }

    /// The instance and those around it, from the inside out.
    pub fn around(&self, instance: usize) -> impl Iterator<Item = usize> {
        std::iter::successors(Some(instance), |i| self.parent(*i))
    }

    pub fn path_of(&self, instance: usize) -> ModelPath {
        let paths = self.paths.get_or_init(|| self.all_paths());
        paths.get(instance).cloned().unwrap_or_default()
    }

    /// Each path from that of the instance around it, which comes first.
    fn all_paths(&self) -> Vec<ModelPath> {
        let instances = &self.design.instances;
        let mut paths = vec![ModelPath::root(); instances.len()];
        if let (Some(path), Some(root)) = (paths.first_mut(), instances.first()) {
            *path = model::path(&root.path);
        }
        for (at, instance) in instances.iter().enumerate() {
            let here = paths.get(at).cloned().unwrap_or_default();
            let locals = self.locals(&instance.fragment);
            for (child, below) in instance.children.iter().zip(&locals.children) {
                if let Some(path) = paths.get_mut(*child) {
                    *path = here.join(below);
                    debug_assert_eq!(
                        Some(&*path),
                        instances.get(*child).map(|i| model::path(&i.path)).as_ref()
                    );
                }
            }
        }
        paths
    }

    pub fn locals(&self, fragment: &Arc<Fragment>) -> Rc<Locals> {
        let key = Arc::as_ptr(fragment);
        if let Some(known) = self.locals.borrow().get(&key) {
            return Rc::clone(known);
        }
        let made = Rc::new(Locals {
            points: fragment.points.iter().map(|p| model::path(&p.path)).collect(),
            cells: fragment.cells.iter().map(|c| model::path(&c.path)).collect(),
            children: fragment.children.iter().map(|c| model::path(&c.path)).collect(),
        });
        self.locals.borrow_mut().insert(key, Rc::clone(&made));
        made
    }

    pub fn is_component(&self, instance: usize) -> bool {
        let of = self.design.instances.get(instance);
        of.is_some_and(|i| self.w.is_component(i.fragment.module))
    }

    /// The word of the header of the module an instance is of: `board`.
    pub fn kind(&self, instance: usize) -> &'a str {
        let of = self.design.instances.get(instance);
        of.and_then(|i| self.w.module(i.fragment.module))
            .map_or("", |m| m.kind.name.as_str())
    }

    /// The board in force for an instance (spec section 12.5).
    pub fn board(&self, instance: usize) -> usize {
        self.around(instance)
            .find(|i| self.kind(*i) == "board")
            .unwrap_or(0)
    }

    /// The board that the design model lays out: the root, or the one board in it.
    pub fn main_board(&self) -> usize {
        // A panel with an edge of its own is made as one piece, whatever is on it.
        let mut outlines = self.facts("layout", "BoardOutline");
        if self.kind(0) == "panel" && outlines.any(|(at, _)| at == 0) {
            return 0;
        }
        let mut boards = (0..self.design.instances.len()).filter(|i| self.kind(*i) == "board");
        match (self.kind(0), boards.next(), boards.next()) {
            ("board", ..) => 0,
            (_, Some(only), None) => only,
            _ => 0,
        }
    }
    /// The instance a value names.
    pub fn instance(&self, at: usize, value: &Value) -> Option<usize> {
        match value.plain() {
            Value::Instance(child) => self
                .design
                .instances
                .get(at)?
                .children
                .get(*child as usize)
                .copied(),
            Value::Object(path) => self
                .below(at, path)
                .filter(|(_, rest)| rest.is_root())
                .map(|(i, _)| i),
            Value::Some(of) => self.instance(at, of),
            _ => None,
        }
    }

    /// The instances of a set, a query included.
    pub fn instances(&self, at: usize, value: &Value) -> Vec<usize> {
        self.elements(at, value)
            .into_iter()
            .filter_map(|e| match e {
                Element::Instance(i) => Some(i),
                _ => None,
            })
            .collect()
    }

    /// The objects of a set, a query included; a point stands for its net, one of a part for the port.
    pub fn elements(&self, at: usize, value: &Value) -> Vec<Element> {
        match value.plain() {
            Value::Query(q) => self.selection.select(at, q).unwrap_or_default(),
            Value::List(items) => items.iter().flat_map(|v| self.elements(at, v)).collect(),
            Value::Map(entries) => entries.iter().flat_map(|(_, v)| self.elements(at, v)).collect(),
            Value::Some(of) => self.elements(at, of),
            Value::Module(m) => {
                let of = self.selection.select(at, &Query::Module(m.def));
                of.unwrap_or_default()
            }
            Value::Object(path) if self.collection(at, path).next().is_some() => {
                self.collection(at, path).map(Element::Instance).collect()
            }
            v => match self.instance(at, v) {
                Some(i) => vec![Element::Instance(i)],
                None => {
                    let points = self.points(at, v).into_iter();
                    points
                        .filter_map(|(i, p)| {
                            if self.is_component(i) {
                                return Some(Element::Port(i, p));
                            }
                            self.design.net(i, PointRef::Own(p)).map(Element::Net)
                        })
                        .collect()
                }
            },
        }
    }

    /// The instances of the collection at a path seen from `at`.
    fn collection(&self, at: usize, path: &Path) -> impl Iterator<Item = usize> {
        let from = self
            .design
            .instances
            .get(at)
            .map_or_else(Path::root, |i| i.path.clone());
        let path = from.join(path);
        let found: Vec<usize> = self.design.named(&path).collect();
        found
            .into_iter()
            .filter(move |i| self.design.instances.get(*i).is_some_and(|i| i.path != path))
    }

    pub fn point_path(&self, instance: usize, point: u32) -> ModelPath {
        let of = self.design.instances.get(instance);
        let locals = of.map(|i| self.locals(&i.fragment));
        let local = locals.as_ref().and_then(|l| l.points.get(point as usize));
        let here = self.path_of(instance);
        local.map_or_else(|| here.clone(), |local| here.join(local))
    }

    /// The pads that a part states for a pin of its own.
    pub fn pads_of(&self, instance: usize, point: u32) -> Vec<String> {
        let of = self.design.instances.get(instance).map(|i| &i.fragment);
        let pads = of.and_then(|of| {
            let pin = &of.points.get(point as usize)?.path;
            let map = of.member("pads")?.elements()?;
            let (_, pads) = map.into_iter().find(|(key, _)| key_is(key, pin))?;
            Some(pad_names(&pads))
        });
        pads.unwrap_or_default()
    }

    /// The pins of a net.
    pub fn pins(&self, net: Option<usize>) -> Vec<(usize, u32)> {
        let points = net
            .and_then(|n| self.design.nets.get(n))
            .map_or(&[][..], |n| &n.points);
        let is_pin = |(i, p): &(usize, u32)| {
            let of = self
                .design
                .instances
                .get(*i)
                .and_then(|i| i.fragment.points.get(*p as usize));
            self.is_component(*i) && of.is_some_and(|p| p.role == PointRole::Port)
        };
        points.iter().copied().filter(is_pin).collect()
    }
    /// The names of the nets a set of points and queries stands for.
    pub fn nets(&self, at: usize, value: &Value) -> Vec<ModelPath> {
        let mut out = Vec::new();
        for element in self.elements(at, value) {
            let net = match element {
                Element::Net(net) => Some(net),
                Element::Port(i, p) => self.design.net(i, PointRef::Own(p)),
                Element::Instance(_) | Element::Fact(..) => None,
            };
            let Some(net) = net.and_then(|n| self.design.nets.get(n)) else {
                continue;
            };
            let name = model::path(&net.name);
            if !out.contains(&name) {
                out.push(name);
            }
        }
        out
    }

    /// The name of a variant with its data.
    pub fn data<'v>(&self, value: &'v Value) -> Option<(&'a str, &'v Fields)> {
        match value.plain() {
            Value::Variant { def, index, data } => Some((self.w.variant(*def, *index)?, data)),
            Value::Some(of) => self.data(of),
            _ => None,
        }
    }
    pub fn span_of(&self, instance: usize) -> Span {
        self.spans.get(instance).copied().unwrap_or(Span::DETACHED)
    }

    /// The name of the variant of an enum value.
    pub fn variant(&self, value: &Value) -> Option<&'a str> {
        match value.plain() {
            Value::Variant { def, index, .. } => self.w.variant(*def, *index),
            Value::Some(of) => self.variant(of),
            _ => None,
        }
    }

    /// The instance that holds the object at a path below `at`, and what is left of the path inside it.
    pub fn below(&self, at: usize, path: &Path) -> Option<(usize, Path)> {
        let mut here = at;
        let mut rest = path.clone();
        'down: loop {
            let instance = self.design.instances.get(here)?;
            for (child, index) in instance.fragment.children.iter().zip(&instance.children) {
                if let Some(inside) = rest.below(&child.path) {
                    here = *index;
                    rest = inside;
                    continue 'down;
                }
            }
            return Some((here, rest));
        }
    }

    /// The connection points a value names, each as an instance and a position in its points.
    pub fn points(&self, at: usize, value: &Value) -> Vec<(usize, u32)> {
        let mut out = Vec::new();
        self.add_points(at, value, &mut out);
        out
    }

    fn add_points(&self, at: usize, value: &Value, out: &mut Vec<(usize, u32)>) {
        match value.plain() {
            Value::Point(point) => out.extend(self.design.point(at, *point)),
            Value::Some(of) => self.add_points(at, of, out),
            Value::Bundle(bundle) => bundle
                .members
                .iter()
                .for_each(|(_, v)| self.add_points(at, v, out)),
            Value::List(items) => items.iter().for_each(|v| self.add_points(at, v, out)),
            Value::Map(entries) => entries.iter().for_each(|(_, v)| self.add_points(at, v, out)),
            Value::Object(path) => {
                let Some((instance, rest)) = self.below(at, path) else {
                    return;
                };
                let Some(of) = self.design.instances.get(instance) else {
                    return;
                };
                for (i, point) in of.fragment.points.iter().enumerate() {
                    if !rest.is_root()
                        && point.path.below(&rest).is_some()
                        && let Some(found) = u32::try_from(i)
                            .ok()
                            .and_then(|i| self.design.point(instance, PointRef::Own(i)))
                    {
                        out.push(found);
                    }
                }
            }
            _ => {}
        }
    }
}
