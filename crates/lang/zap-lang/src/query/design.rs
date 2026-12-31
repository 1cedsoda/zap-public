//! The whole design: the tree of instances, the nets their points form, the fields and what they settle to.
//!
//! Nothing here knows a medium. A net carries the fields of its connection kind, whatever that is; `electrical` is a
//! word of std.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;

use zap_base::diag::{Diagnostic, Severity};
use zap_model::fast::FastMap;
use zap_syntax::ast::{MeaningMember, Stmt, StmtKind};

use super::super::Checked;
use super::super::program::{DefId, Space};
use super::codes;
use super::context::{self, Context};
use super::eval::{Args, later_message, sketch_finding};
use super::facts::Fact;
use super::fragment::{Assertion, Bearer, Derived, Finding, Fragment, Narrows, Point, PointRole};
use super::geometry;
use super::open::Open;
use super::outside::{Outside, Reads};
use super::path::Path;
use super::quantity::Quantity;
use super::select::Selection;
use super::settle::{self, Settled};
use super::sym::Cells;
use super::union::Classes;
use super::value::{CellRef, Loc, MeaningRef, ModuleValue, PointRef, Sym, Value};
use super::world::World;

/// How often `resolved` parameters are read again (spec 8.1).
const ROUNDS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    pub path: Path,
    pub fragment: Arc<Fragment>,
    pub depth: usize,
    /// The number of its first point and field in the design.
    pub first_point: usize,
    pub first_cell: usize,
    /// By position in [`Fragment::children`].
    pub children: Vec<usize>,
    /// `false` for a part that is not fitted, and for a module whose parts are not (spec 10.2). It stays in the design.
    pub fitted: bool,
    /// The `SymbolStyle` that a `default Symbol` gives it (spec 14.3).
    pub style: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Net {
    pub name: Path,
    /// The declaration of the name.
    pub loc: Loc,
    pub kind: DefId,
    /// Every point, as instance and position in [`Fragment::points`], in path order of the instances.
    pub points: Vec<(usize, u32)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Design {
    /// In path order of discovery: a parent before its children; the root first.
    pub instances: Vec<Instance>,
    /// In path order of the names.
    pub nets: Arc<Vec<Net>>,
    /// The net of each point of the design.
    net_of: Arc<Vec<usize>>,
    pub(super) vars: Arc<Vars>,
    pub settled: Settled,
    /// With the path of the instance.
    pub findings: Vec<(Path, Finding)>,
    /// The files it was made from, also those the arguments of the root read.
    pub reads: Reads,
    /// What it was built in.
    pub context: Context,
    /// The instances by their paths, and those of a collection by the path of that.
    by_path: Derived<FastMap<Path, Vec<usize>>>,

    /// `None` where chosen parts say what fields are.
    pub(super) settling: Derived<Option<settle::Kept>>,
}
/// The fields of a design, those that are one numbered once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Vars {
    /// By field of an instance.
    pub cells: Vec<usize>,
    /// The first field of each net.
    pub nets: Vec<usize>,
    pub len: usize,
}

/// Elaborates and settles a checked program in the context in force without a choice; `None` without a module that can be
/// the root.
pub fn build(w: &World<'_>) -> Option<Design> {
    build_in(w, context::default(w.program))
}

/// Elaborates and settles the root of a context, of the unnamed one for `None`.
pub fn build_in(w: &World<'_>, of: Option<DefId>) -> Option<Design> {
    build_given(w, of, &[])
}

/// As [`build_in`], with arguments for the root beside those of its call: what a solver found for it.
pub fn build_given(w: &World<'_>, of: Option<DefId>, given: &[(Arc<str>, Value)]) -> Option<Design> {
    let (context, root) = context::evaluate(w, of);
    let (def, mut args) = root?;
    // The answer to what a parameter asks takes the place of the question.
    args.values
        .retain(|(name, _)| given.iter().all(|(n, _)| n != name));
    args.values.extend(given.iter().cloned());
    build_with(w, def, args, context)
}

/// Elaborates and settles a module with its arguments as the root in the context `of`, without what that context says
/// about the inside of its own root: a board of a panel as it is alone.
pub fn build_part(w: &World<'_>, of: Option<DefId>, module: &ModuleValue) -> Option<Design> {
    let (context, _) = context::evaluate(w, of);
    let args = Args {
        values: module.args.clone(),
        ..Args::default()
    };
    build_with(w, module.def, args, context)
}

/// Elaborates and settles the module `def` as the root, in the unnamed context. [`Args::patches`] are applied from
/// outside, the outermost first and relative to the root: what a context says ([`stated_by`](super::eval::stated_by)),
/// or what a tool wants to try.
pub fn build_root(w: &World<'_>, def: DefId, args: Args) -> Option<Design> {
    let (context, _) = context::evaluate(w, None);
    build_with(w, def, args, context)
}

fn build_with(w: &World<'_>, def: DefId, args: Args, context: Context) -> Option<Design> {
    build_made(w, def, args, context, &|args| w.fragment(def, args))
}

/// As [`build_root`], in a context that has been evaluated and with `make` for the fragment of the root.
pub(super) fn build_made(
    w: &World<'_>,
    def: DefId,
    mut args: Args,
    context: Context,
    make: &dyn Fn(Args) -> Arc<Fragment>,
) -> Option<Design> {
    let of = w.program.def(def);
    args.root.get_or_insert_with(|| w.loc(of.file, of.span));
    let mut design = settled(w, make, &args);
    let found = context.findings.iter().map(|f| (Path::root(), f.clone()));
    design.findings.extend(found);
    design.context = context;
    design.fit(w);
    design.excuse(w);
    Some(design)
}

fn settled(w: &World<'_>, make: &dyn Fn(Args) -> Arc<Fragment>, args: &Args) -> Design {
    let mut resolved: BTreeMap<Path, Quantity> = BTreeMap::new();
    for _ in 0..ROUNDS {
        let design = Design::new(w, make, args, resolved.clone());
        let found = design.resolved();
        if found.iter().map(|(path, (q, _))| (path, q)).eq(resolved.iter()) {
            return design;
        }
        let last = resolved;
        resolved = found.into_iter().map(|(path, (q, _))| (path, q)).collect();
        if last == resolved {
            return design;
        }
    }
    // It never came to rest; every other finding would be about a structure that changes again.
    let mut design = Design::new(w, make, args, resolved.clone());
    design.findings.clear();
    let changed = design
        .resolved()
        .into_iter()
        .find(|(path, (q, _))| resolved.get(path) != Some(q));
    if let Some((path, (_, loc))) = changed {
        let message = format!("`{path}` decides structure that changes it again: no value lasts");
        design
            .findings
            .push((Path::root(), Finding::error(codes::PHASE_UNSETTLED, loc, message)));
    }
    design
}
/// The findings of the query core for a program, sorted by file path and place, each place once.
pub fn diagnostics(w: &World<'_>, design: Option<&Design>) -> Vec<Diagnostic> {
    reported(w, findings(w, design))
}

/// The findings of the query core with the paths of their instances.
pub(in super::super) fn findings(w: &World<'_>, design: Option<&Design>) -> Vec<(Path, Finding)> {
    let constants = w.constant_findings().into_iter().map(|f| (Path::root(), f));
    let of_design = design.into_iter().flat_map(|d| d.findings.iter().cloned());
    constants.chain(of_design).collect()
}

/// Findings with the paths of their instances as diagnostics, sorted by file path and place, each place once.
pub fn reported(w: &World<'_>, mut all: Vec<(Path, Finding)>) -> Vec<Diagnostic> {
    all.sort_by(|(p, a), (q, b)| (a.code, a.loc, p).cmp(&(b.code, b.loc, q)));
    let mut also: Vec<Path> = Vec::new();
    all.dedup_by(|(_, next), (_, kept)| {
        let same = next.code == kept.code && next.loc == kept.loc;
        if !same {
            also.clear();
        } else if let (Some(about), Some(first)) = (&next.about, &kept.about) {
            if about != first && !also.contains(about) {
                let text = kept.message.strip_suffix(')').filter(|_| !also.is_empty());
                let text = text.map_or_else(|| format!("{} (also", kept.message), |t| format!("{t},"));
                kept.message = format!("{text} `{about}`)");
                also.push(about.clone());
            }
            for label in std::mem::take(&mut next.labels) {
                if !kept.labels.contains(&label) {
                    kept.labels.push(label);
                }
            }
        }
        same
    });
    let mut out: Vec<(String, Diagnostic)> = all
        .iter()
        .map(|(path, finding)| {
            let mut d = finding.diagnostic(w.program);
            d.path = (!path.is_root()).then(|| path.to_string());
            (w.program.file(finding.loc.file).path.to_string(), d)
        })
        .collect();
    out.sort_by(|(f, a), (g, b)| {
        (f, a.span.start, a.span.end, a.code).cmp(&(g, b.span.start, b.span.end, b.code))
    });
    out.into_iter().map(|(_, d)| d).collect()
}

/// A checked program through the query core, without files: calls that read one stay unevaluated.
pub fn check(checked: &Checked) -> (Option<Design>, Vec<Diagnostic>) {
    check_with(checked, Outside::default())
}

/// A checked program through the query core.
pub fn check_with(checked: &Checked, outside: Outside<'_>) -> (Option<Design>, Vec<Diagnostic>) {
    let w = World::new(checked).with_outside(outside);
    let design = build(&w);
    let found = diagnostics(&w, design.as_ref());
    (design, found)
}

/// How many fields the connection kind of a net has.
fn fields_of(w: &World<'_>, net: &Net) -> usize {
    let kind = w.signatures.interfaces.get(&net.kind);
    kind.map_or(0, |k| k.fields.len())
}

/// Whether two fragments join the same points and fields, wherever the statements stand.
fn joins_alike(old: &Fragment, new: &Fragment) -> bool {
    let point = |(a, b): (&Point, &Point)| (&a.path, a.kind, a.role) == (&b.path, b.kind, b.role);
    let mut links = old.links.iter().zip(&new.links);
    let mut joins = old.joins.iter().zip(&new.joins);
    let mut children = old.children.iter().zip(&new.children);
    old.points.len() == new.points.len()
        && old.cells.len() == new.cells.len()
        && old.links.len() == new.links.len()
        && old.joins.len() == new.joins.len()
        && old.children.len() == new.children.len()
        && old.points.iter().zip(&new.points).all(point)
        && links.all(|(a, b)| (a.a, a.b) == (b.a, b.b))
        && joins.all(|(a, b)| (a.0, a.1) == (b.0, b.1))
        && children.all(|(a, b)| a.path == b.path)
}

impl Design {
    fn new(
        w: &World<'_>,
        make: &dyn Fn(Args) -> Arc<Fragment>,
        args: &Args,
        resolved: BTreeMap<Path, Quantity>,
    ) -> Design {
        let args_patches: Vec<Loc> = args
            .patches
            .iter()
            .filter(|p| p.needs_target())
            .map(|p| p.loc)
            .collect();
        let args = Args {
            resolved,
            ..args.clone()
        };
        let mut design = Design {
            instances: Vec::new(),
            nets: Arc::default(),
            net_of: Arc::default(),
            vars: Arc::default(),
            settled: Settled::default(),
            findings: Vec::new(),
            reads: Reads::new(),
            context: Context::default(),
            by_path: Derived::default(),
            settling: Derived::default(),
        };
        design.add(make(args), Path::root(), 0);
        design.join(w);
        settle::settle(w, &mut design);
        design.report(w);
        design.report_unanswered(&args_patches);
        design.reads = w.reads();
        design
    }

    fn add(&mut self, fragment: Arc<Fragment>, path: Path, depth: usize) -> usize {
        let index = self.instances.len();
        let (first_point, first_cell) = self.instances.last().map_or((0, 0), |i| {
            (
                i.first_point + i.fragment.points.len(),
                i.first_cell + i.fragment.cells.len(),
            )
        });
        self.by_path = Derived::default();
        self.instances.push(Instance {
            path: path.clone(),
            fragment: Arc::clone(&fragment),
            depth,
            first_point,
            first_cell,
            children: Vec::new(),
            fitted: true,
            style: None,
        });
        for child in &fragment.children {
            let at = self.add(Arc::clone(&child.body), path.join(&child.path), depth + 1);
            self.instances[at].style = child.style.clone();
            self.instances[index].children.push(at);
        }
        index
    }

    /// Decides which parts are fitted. `fitted` of an instance is said for all parts inside it; the outer scope wins, and
    /// within one scope the longer path.
    fn fit(&mut self, w: &World<'_>) {
        // The scope of the patch that decides, the outermost first: contexts from the one in force to its last parent,
        // then the instances by depth.
        let mut said: Vec<Option<((usize, usize), bool)>> = vec![None; self.instances.len()];
        for at in 0..self.instances.len() {
            let instance = &self.instances[at];
            for (child, index) in instance.fragment.children.iter().zip(&instance.children) {
                let own = child.patched.iter().find(|p| &*p.name == "fitted").map(|p| {
                    let scope = match (instance.depth + 1).checked_sub(p.up as usize) {
                        Some(0) | None => {
                            let of = |d: &DefId| {
                                d.file == p.patch.file && w.program.def(*d).stmt == p.patch.stmt as usize
                            };
                            (0, self.context.chain.iter().position(of).unwrap_or(0))
                        }
                        Some(depth) => (depth, 0),
                    };
                    (scope, child.fitted)
                });
                said[*index] = match (said[at], own) {
                    (Some(outer), Some(own)) if outer.0 < own.0 => Some(outer),
                    (outer, own) => own.or(outer),
                };
            }
        }
        for (instance, said) in self.instances.iter_mut().zip(said) {
            instance.fitted = said.is_none_or(|(_, fitted)| fitted);
        }
    }

    /// What is not fitted requires nothing: its asserts are not judged (spec 10.2). Nobody chooses the parts that would
    /// decide them.
    fn excuse(&mut self, w: &World<'_>) {
        let left_out = self.left_out(w);
        let left_out: BTreeSet<&Path> = left_out.into_iter().map(|at| &self.instances[at].path).collect();
        if !left_out.is_empty() {
            self.findings.retain(|(path, f)| {
                !([codes::ASSERT_FAILED, codes::ASSERT_UNDECIDED].contains(&f.code)
                    && left_out.contains(path))
            });
        }
    }

    /// The instances that no fitted component is or is in: parts that are not fitted, and modules of such parts only,
    /// whichever patches said so.
    pub(super) fn left_out(&self, w: &World<'_>) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        if self.instances.iter().all(|i| i.fitted) {
            return out;
        }
        // A child stands after its parent.
        let mut holds: Vec<bool> = vec![false; self.instances.len()];
        for (at, instance) in self.instances.iter().enumerate().rev() {
            let has = |of: &[bool]| instance.children.iter().any(|c| of[*c]);
            let is_part = w.is_component(instance.fragment.module);
            holds[at] = is_part || has(&holds);
            let is_out = if is_part || !holds[at] {
                !instance.fitted
            } else {
                instance.children.iter().all(|c| !holds[*c] || out.contains(c))
            };
            if is_out {
                out.insert(at);
            }
        }
        out
    }
    // ---- references ------------------------------------------------------------------------------------------------------

    /// A reference of an instance as an instance and a position in it.
    pub fn point(&self, instance: usize, point: PointRef) -> Option<(usize, u32)> {
        match point {
            PointRef::Own(i) => Some((instance, i)),
            PointRef::Child(c, i) => Some((*self.instances[instance].children.get(c as usize)?, i)),
        }
    }

    pub fn net(&self, instance: usize, point: PointRef) -> Option<usize> {
        let (instance, i) = self.point(instance, point)?;
        self.net_of
            .get(self.instances[instance].first_point + i as usize)
            .copied()
    }

    pub(in super::super) fn var(&self, instance: usize, cell: CellRef) -> Option<usize> {
        let of = |instance: usize, i: u32| {
            self.vars
                .cells
                .get(self.instances[instance].first_cell + i as usize)
                .copied()
        };
        match cell {
            CellRef::Own(i) => of(instance, i),
            CellRef::Child(c, i) => of(*self.instances[instance].children.get(c as usize)?, i),
            CellRef::Net(point, field) => self.net_var(self.net(instance, point)?, field),
        }
    }

    /// The number of a field of a net.
    pub(in super::super) fn net_var(&self, net: usize, field: u16) -> Option<usize> {
        Some(self.vars.nets.get(net)? + field as usize)
    }

    /// What a field settled to.
    pub(in super::super) fn value(&self, var: usize) -> Quantity {
        self.settled.values.get(var).cloned().unwrap_or(Quantity::ENTIRE)
    }

    /// The statements a field has its value from, as instance and position in [`Fragment::relations`]: those that say
    /// something about it or about a field that only equals it, as the `voltage` of a `Power` equals that of its `vcc`.
    pub(in super::super) fn statements_of(&self, var: usize) -> BTreeSet<(usize, usize)> {
        let (mut open, mut seen) = (vec![var], BTreeSet::from([var]));
        let mut out = BTreeSet::new();
        while let Some(var) = open.pop() {
            for (at, of) in self.instances.iter().enumerate() {
                let bare = |side: &Sym| match side {
                    Sym::Cell(cell, _) => self.var(at, *cell),
                    _ => None,
                };
                let relations = of.fragment.relations.iter().enumerate();
                for (i, r) in relations.filter(|(_, r)| self.settled.applies(at, r.guard)) {
                    let back = (r.narrows == Narrows::Both).then_some((&r.right, &r.left));
                    for (side, other) in [(&r.left, &r.right)].into_iter().chain(back) {
                        if bare(side) != Some(var) {
                            continue;
                        }
                        match bare(other) {
                            Some(next) if self.value(next).hull().is_bounded() => {
                                if seen.insert(next) {
                                    open.push(next);
                                }
                            }
                            Some(_) => {}
                            None => {
                                out.insert((at, i));
                            }
                        }
                    }
                }
            }
        }
        out
    }
    /// Whether the numbers of its fields and nets are those of `other`, taken over from it.
    pub(super) fn shares_numbers_of(&self, other: &Design) -> bool {
        Arc::ptr_eq(&self.vars, &other.vars) && Arc::ptr_eq(&self.net_of, &other.net_of)
    }

    /// Whether `other` numbers its fields and nets as this design does.
    pub(in super::super) fn has_numbers_of(&self, other: &Design) -> bool {
        self.shares_numbers_of(other) || (self.vars == other.vars && self.net_of == other.net_of)
    }
    /// The instances at and below `at`.
    pub(in super::super) fn subtree(&self, at: usize) -> std::ops::Range<usize> {
        let depth = self.instances.get(at).map_or(usize::MAX, |i| i.depth);
        let below = self.instances.iter().skip(at + 1).take_while(|i| i.depth > depth);
        at..(at + 1 + below.count()).min(self.instances.len())
    }

    /// The settled set of a field; every value where it is empty.
    pub fn field(&self, instance: usize, cell: CellRef) -> Quantity {
        self.var(instance, cell)
            .map_or(Quantity::ENTIRE, |var| self.value(var))
    }

    /// The instance at a path.
    pub fn instance(&self, path: &Path) -> Option<usize> {
        let here = |at: &usize| self.instances.get(*at).is_some_and(|i| i.path == *path);
        self.named(path).find(here)
    }

    /// The instances a path names ([`Path::names`]).
    pub(in super::super) fn named(&self, path: &Path) -> impl Iterator<Item = usize> {
        let by_path = self.by_path.get_or_init(|| {
            let mut out: FastMap<Path, Vec<usize>> = FastMap::default();
            for (at, instance) in self.instances.iter().enumerate() {
                out.entry(instance.path.clone()).or_default().push(at);
                let plain = instance.path.plain();
                if plain != instance.path {
                    out.entry(plain).or_default().push(at);
                }
            }
            out
        });
        let exact = by_path.get(path);
        let open = exact.is_none().then(|| by_path.get(&path.plain())).flatten();
        let open = open.into_iter().flatten().copied();
        let open = open.filter(|at| self.instances.get(*at).is_some_and(|i| path.names(&i.path)));
        exact.into_iter().flatten().copied().chain(open)
    }
    // ---- nets ---------------------------------------------------------------------------------------------------------------------

    fn join(&mut self, w: &World<'_>) {
        if w.earlier.is_some_and(|earlier| self.join_as(w, earlier)) {
            return;
        }
        let last = self.instances.last();
        let points = last.map_or(0, |i| i.first_point + i.fragment.points.len());
        let cells = last.map_or(0, |i| i.first_cell + i.fragment.cells.len());
        let nets = self.nets_in(0..self.instances.len());
        let mut fields = Classes::new(cells);
        for instance in &self.instances {
            let cell = |cell| match cell {
                CellRef::Own(i) => Some(instance.first_cell + i as usize),
                CellRef::Child(c, i) => {
                    Some(self.instances[*instance.children.get(c as usize)?].first_cell + i as usize)
                }
                CellRef::Net(..) => None,
            };
            for (a, b, _) in &instance.fragment.joins {
                if let (Some(a), Some(b)) = (cell(*a), cell(*b)) {
                    fields.join(a, b);
                }
            }
        }
        let mut net_of = vec![usize::MAX; points];
        let mut vars = Vars::default();
        // Fields of instances first, then those of each net.
        let mut numbers: BTreeMap<usize, usize> = BTreeMap::new();
        for i in 0..cells {
            let next = numbers.len();
            let var = *numbers.entry(fields.find(i)).or_insert(next);
            vars.cells.push(var);
        }
        let mut next = numbers.len();
        for (index, net) in nets.iter().enumerate() {
            for (instance, i) in &net.points {
                net_of[self.instances[*instance].first_point + *i as usize] = index;
            }
            vars.nets.push(next);
            next += fields_of(w, net);
        }
        vars.len = next;
        self.nets = Arc::new(nets);
        self.net_of = Arc::new(net_of);
        self.vars = Arc::new(vars);
    }

    /// Takes the nets of `earlier`, where every instance joins the same points and fields as there; `false` where one
    /// does not.
    fn join_as(&mut self, w: &World<'_>, earlier: &Design) -> bool {
        if self.instances.len() != earlier.instances.len() {
            return false;
        }
        let mut other = Vec::new();
        for (at, (old, new)) in earlier.instances.iter().zip(&self.instances).enumerate() {
            if Arc::ptr_eq(&old.fragment, &new.fragment) {
                continue;
            }
            if !joins_alike(&old.fragment, &new.fragment) {
                return false;
            }
            other.push(at);
        }
        // How many fields a net has is up to its connection kind.
        let starts = earlier.vars.nets.iter().copied();
        let ends = starts.clone().skip(1).chain([earlier.vars.len]);
        let mut counts = earlier.nets.iter().zip(starts.zip(ends));
        if !counts.all(|(net, (start, end))| end - start == fields_of(w, net)) {
            return false;
        }
        self.nets = Arc::clone(&earlier.nets);
        self.net_of = Arc::clone(&earlier.net_of);
        self.vars = Arc::clone(&earlier.vars);
        for at in other {
            self.name_places(at, &earlier.instances[at].fragment);
        }
        true
    }

    /// Moves the nets that the instance `at` names to where its points are declared now; `old` is its fragment before.
    fn name_places(&mut self, at: usize, old: &Fragment) {
        let instance = &self.instances[at];
        for (i, (was, is)) in old.points.iter().zip(&instance.fragment.points).enumerate() {
            let Some(index) = self.net_of.get(instance.first_point + i).copied() else {
                continue;
            };
            let Some(net) = self
                .nets
                .get(index)
                .filter(|_| was.loc != is.loc && is.role.is_named())
            else {
                continue;
            };
            let names = |instance: &Instance, i: usize| {
                let point = instance.fragment.points.get(i);
                point.is_some_and(|p| p.role.is_named() && instance.path.join(&p.path) == net.name)
            };
            // Of several points of one path the outermost names the net, of one instance the first.
            let before = |(other, j): &(usize, u32)| {
                let of = &self.instances[*other];
                let is_before = of.depth < instance.depth || (*other == at && (*j as usize) < i);
                is_before && names(of, *j as usize)
            };
            let is_name = names(instance, i) && !net.points.iter().any(before);
            if is_name {
                Arc::make_mut(&mut self.nets)[index].loc = is.loc;
            }
        }
    }
    /// The nets that the statements of these instances make, in path order of their names.
    fn nets_in(&self, range: std::ops::Range<usize>) -> Vec<Net> {
        /// A stub has no name, and is on a net that has one unless its caller is left out.
        struct Class {
            name: Option<(usize, Path, Loc)>,
            kind: DefId,
            points: Vec<(usize, u32)>,
        }
        let instances = self.instances.get(range.clone()).unwrap_or(&[]);
        let base = instances.first().map_or(0, |i| i.first_point);
        let end = instances
            .last()
            .map_or(base, |i| i.first_point + i.fragment.points.len());
        let mut nets = Classes::new(end - base);
        for (at, instance) in range.clone().zip(instances) {
            let number = |point| {
                let (instance, i) = self.point(at, point)?;
                Some(self.instances[instance].first_point + i as usize - base)
            };
            for link in &instance.fragment.links {
                if let (Some(a), Some(b)) = (number(link.a), number(link.b)) {
                    nets.join(a, b);
                }
            }
        }
        let mut found: BTreeMap<usize, Class> = BTreeMap::new();
        for (at, instance) in range.zip(instances) {
            for (i, point) in instance.fragment.points.iter().enumerate() {
                let net = found
                    .entry(nets.find(instance.first_point + i - base))
                    .or_insert_with(|| Class {
                        name: None,
                        kind: point.kind,
                        points: Vec::new(),
                    });
                net.points.push((at, u32::try_from(i).unwrap_or(u32::MAX)));
                if !point.role.is_named() {
                    continue;
                }
                let name = (instance.depth, instance.path.join(&point.path), point.loc);
                if net
                    .name
                    .as_ref()
                    .is_none_or(|(depth, path, _)| (name.0, &name.1) < (*depth, path))
                {
                    net.name = Some(name);
                }
            }
        }
        let mut out: Vec<Net> = found
            .into_values()
            .filter_map(|class| {
                let (_, name, loc) = class.name?;
                Some(Net {
                    name,
                    loc,
                    kind: class.kind,
                    points: class.points,
                })
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }
    /// The meanings stated on a net, with the statement and the depth of the instance that makes it.
    pub(in super::super) fn stated(&self) -> BTreeMap<usize, Vec<(usize, &MeaningRef, Loc)>> {
        let mut out: BTreeMap<usize, Vec<(usize, &MeaningRef, Loc)>> = BTreeMap::new();
        for (at, instance) in self.instances.iter().enumerate() {
            for m in instance.fragment.meanings.iter().filter(|m| !m.offer) {
                if let Bearer::Point(point) = m.on
                    && let Some(net) = self.net(at, point)
                {
                    out.entry(net)
                        .or_default()
                        .push((instance.depth, &m.meaning, m.loc));
                }
            }
        }
        out
    }

    /// The nets, of one medium or of all, in path order of their names.
    pub fn nets_of<'s>(&'s self, w: &'s World<'_>, medium: Option<&'s str>) -> impl Iterator<Item = &'s Net> {
        let of = move |net: &&Net| medium.is_none_or(|m| w.medium(net.kind) == Some(m));
        self.nets.iter().filter(of)
    }

    /// The facts in force, each with the position of the instance that states it.
    pub fn facts(&self) -> impl Iterator<Item = (usize, &Fact)> {
        self.instances.iter().enumerate().flat_map(move |(at, instance)| {
            let all = instance.fragment.facts.iter();
            all.filter(move |f| self.settled.applies(at, f.guard))
                .map(move |f| (at, f))
        })
    }

    /// One line per net with a pin (spec 16.2), of one medium or of all.
    /// One line per net with a pin (spec 16.2), of one medium or of all.
    pub fn netlist(&self, w: &World<'_>, medium: Option<&str>) -> String {
        self.pins_by_net(w, &self.nets, medium, &Path::root())
    }

    /// The netlist of the instance `at` as if it were the root: its own names, and nothing that is joined outside.
    pub fn netlist_of(&self, w: &World<'_>, at: usize, medium: Option<&str>) -> String {
        let Some(instance) = self.instances.get(at) else {
            return String::new();
        };
        self.pins_by_net(w, &self.nets_in(self.subtree(at)), medium, &instance.path)
    }

    /// `above`: the instance the names start from.
    fn pins_by_net(&self, w: &World<'_>, nets: &[Net], medium: Option<&str>, above: &Path) -> String {
        let mut out = String::new();
        let here = |path: Path| path.below(above).unwrap_or(path);
        for net in nets
            .iter()
            .filter(|n| medium.is_none_or(|m| w.medium(n.kind) == Some(m)))
        {
            let mut pins: Vec<Path> = net
                .points
                .iter()
                .filter_map(|(instance, i)| {
                    let of = &self.instances[*instance];
                    let point = of.fragment.points.get(*i as usize)?;
                    let pin = point.role == PointRole::Port && w.is_component(of.fragment.module);
                    pin.then(|| here(of.path.join(&point.path)))
                })
                .collect();
            if pins.is_empty() {
                continue;
            }
            pins.sort();
            let pins: Vec<String> = pins.iter().map(Path::to_string).collect();
            let _ = writeln!(out, "{}: {}", here(net.name.clone()), pins.join(", "));
        }
        out
    }
    // ---- resolved parameters ----------------------------------------------------------------------------------------------------------

    /// What the arguments of `resolved` parameters are now.
    fn resolved(&self) -> BTreeMap<Path, (Quantity, Loc)> {
        let mut out = BTreeMap::new();
        for (at, instance) in self.instances.iter().enumerate() {
            let view = View { design: self, at };
            for r in &instance.fragment.resolved {
                out.insert(instance.path.join(&r.path), (r.argument.eval(&view), r.loc));
            }
        }
        out
    }

    // ---- findings ------------------------------------------------------------------------------------------------------------------------

    /// The patches that met something, and the moves something was read with.
    pub fn used(&self) -> BTreeSet<Loc> {
        let used = self.instances.iter().flat_map(|i| &i.fragment.used);
        used.copied().collect()
    }
    /// Patches that name something that does not exist.
    fn report_unanswered(&mut self, outside: &[Loc]) {
        let used = self.used();
        let mut found = Vec::new();
        let mut seen = BTreeSet::new();
        let stated = self
            .instances
            .iter()
            .flat_map(|i| i.fragment.targets.iter().map(|loc| (i.path.clone(), *loc)));
        for (path, loc) in outside.iter().map(|loc| (Path::root(), *loc)).chain(stated) {
            if !used.contains(&loc) && seen.insert(loc) {
                let message =
                    "this patch names something that does not exist; a renamed object needs a `moved`";
                found.push((path, Finding::error(codes::PATCH_NO_TARGET, loc, message)));
            }
        }
        self.findings.extend(found);
    }

    fn report(&mut self, w: &World<'_>) {
        let mut found: Vec<(Path, Finding)> = Vec::new();
        let mut seen: BTreeSet<*const Fragment> = BTreeSet::new();
        // Equal fragments may come from different builds, so their address alone does not tell.
        let mut told: HashSet<&Finding> = HashSet::new();
        for instance in &self.instances {
            // An instance of a fragment already reported has the same findings at the same places.
            if seen.insert(Arc::as_ptr(&instance.fragment)) {
                let of = instance.fragment.findings.iter().filter(|f| told.insert(*f));
                found.extend(of.map(|f| (instance.path.clone(), f.clone())));
            }
        }
        // Nobody instantiates the root.
        let refused = self
            .instances
            .first()
            .and_then(|root| root.fragment.refused.as_deref());
        found.extend(refused.map(|f| (Path::root(), f.clone())));
        found.extend(self.settled.findings.iter().cloned());
        let selection = Selection::new(w, self);
        for (at, instance) in self.instances.iter().enumerate() {
            let view = View { design: self, at };
            let scope = selection.scope(at);
            let fragment = &instance.fragment;
            for (i, guard) in fragment.guards.iter().enumerate() {
                let outer = guard.outer.is_none_or(|g| self.settled.holds(at, g));
                let undecided = self.settled.guards.get(&(at, i)).copied().flatten().is_none();
                if outer && undecided {
                    let later = guard.condition.later();
                    let message = if let Some(phase) = later {
                        format!(
                            "{}; the block of this `when` does not apply",
                            later_message(phase)
                        )
                    } else if selection.scope(at).answer(&guard.condition).is_none() {
                        "this asks for something that only a later phase knows; the block of this `when` does not apply"
                            .to_owned()
                    } else {
                        "the settled fields neither meet nor break this condition; its block does not apply"
                            .to_owned()
                    };
                    let finding = Finding::error(codes::GUARD_UNDECIDED, guard.loc, message);
                    found.push((instance.path.clone(), finding.with_severity(Severity::Warning)));
                }
            }
            for a in fragment
                .assertions
                .iter()
                .filter(|a| self.settled.applies(at, a.guard))
            {
                let mut dead = false;
                a.condition.cells(&mut |cell, _, _| {
                    // An instance that does not exist has no fields; why, its `let` says.
                    let child = match cell {
                        CellRef::Child(child, _) => fragment.children.get(child as usize),
                        _ => None,
                    };
                    dead |= child.is_some_and(|c| c.broken)
                        || self.var(at, cell).is_some_and(|v| self.settled.dead.contains(&v));
                });
                if dead {
                    continue;
                }
                let (loc, note) = self.assert_place(w, at, a);
                let condition = match geometry::force_condition(w, &a.condition, &mut Fields(&scope)) {
                    Ok(condition) => condition,
                    Err(fault) => {
                        found.push((
                            instance.path.clone(),
                            Finding::error(fault.code, loc, fault.message),
                        ));
                        continue;
                    }
                };
                if condition.later().is_some() {
                    continue;
                }
                let asked = selection.scope(at);
                let Some(held) = asked.answer(&condition) else {
                    if asked.is_untyped() {
                        let message = "`all` stands for nothing where no type is expected";
                        let finding = Finding::error(codes::ASSERT_UNDECIDED, loc, message)
                            .with_severity(Severity::Warning)
                            .with_hint("name what is meant: `instances`, `nets`, `pins`, `tracks`");
                        found.push((instance.path.clone(), finding));
                    }
                    continue;
                };
                let finding = match held {
                    Some(true) => continue,
                    Some(false) => {
                        let message = match &a.because {
                            Some(why) => format!("this does not hold: {why}"),
                            None => "this does not hold".to_owned(),
                        };
                        Finding::error(codes::ASSERT_FAILED, loc, message)
                    }
                    None => {
                        let mut open = Vec::new();
                        condition.open(&scope, &mut open);
                        let Open { mut why, unbounded } = self.open_values(w, at, &open);
                        if why.is_empty() {
                            // It reads no field: its operands are ranges themselves.
                            let sides = open.iter().flat_map(|(_, x, y)| [x.eval(&scope), y.eval(&scope)]);
                            let ranges = sides.filter(|q| q.single().is_none());
                            why.extend(ranges.map(|q| format!("{q} is open")));
                        }
                        let message = format!("this holds for some values only: {}", why.join("; "));
                        let mut finding = Finding::error(codes::ASSERT_UNDECIDED, loc, message);
                        finding.open = unbounded;
                        finding.with_severity(Severity::Warning)
                    }
                };
                let finding = match note {
                    Some(inside) => finding.with_label(inside, "this rule of the part"),
                    None => finding,
                };
                found.push((instance.path.clone(), finding));
            }
            for s in &fragment.sketches {
                if self.settled.applies(at, s.guard) {
                    let faults = geometry::solve_waiting(w, &s.sketch, &mut Fields(&scope));
                    let findings = faults.iter().map(|f| sketch_finding(f, s.loc, &s.relations));
                    found.extend(findings.map(|f| (instance.path.clone(), f)));
                }
            }
            for p in &fragment.preferences {
                let must = p.must.eval(&view);
                let Some(best) = p
                    .wish
                    .args
                    .first()
                    .filter(|_| matches!(p.wish.kind, "toward" | "band"))
                else {
                    continue;
                };
                let best = match best.plain() {
                    Value::Int(i) => Quantity::point(*i),
                    Value::Quantity(q) => (**q).clone(),
                    Value::Sym(s) => s.eval(&view),
                    _ => continue,
                };
                if !must.contains(&best) {
                    let message =
                        format!("the wish {best} lies outside {must}, which the same statement demands");
                    let finding = Finding::error(codes::FIELD_PREFER_OUTSIDE, p.loc, message);
                    found.push((instance.path.clone(), finding.with_severity(Severity::Warning)));
                }
            }
        }
        self.exclusive(w, &mut found);
        self.unpaired(w, &mut found);
        self.findings = found;
    }

    /// Where a finding of an `assert` stands: at the statement, or for one of std at the `let` of the project, with the
    /// statement as a label.
    pub(super) fn assert_place(&self, w: &World<'_>, at: usize, a: &Assertion) -> (Loc, Option<Loc>) {
        let outside = w.program.is_std(a.loc.file).then(|| self.written_at(w, at));
        match outside.flatten() {
            Some(place) => (place, Some(a.loc)),
            None => (a.loc, None),
        }
    }

    /// Pins that `pairs` connects to a partner, two on one net and no partner there (spec 9.2). Across conductors, too: a
    /// cable that is not crossed is the usual way to this.
    fn unpaired(&self, w: &World<'_>, found: &mut Vec<(Path, Finding)>) {
        /// A pin, its instance, its net and what it means.
        type Pin = (Path, usize, usize, Vec<MeaningRef>);
        let pairs = w.pairs();
        if pairs.is_empty() {
            return;
        }
        let systems = self.systems(w);
        let mut pins: BTreeMap<usize, Vec<Pin>> = BTreeMap::new();
        for (at, of) in self.instances.iter().enumerate() {
            if !w.is_component(of.fragment.module) {
                continue;
            }
            for (i, point) in of.fragment.points.iter().enumerate() {
                let Ok(own) = u32::try_from(i).map(PointRef::Own) else {
                    continue;
                };
                let stated = of.fragment.meanings.iter();
                let stated = stated.filter(|m| m.on == Bearer::Point(own) && !m.offer);
                let meanings: Vec<MeaningRef> = stated.flat_map(|m| w.implied(&m.meaning)).collect();
                if point.role != PointRole::Port || meanings.is_empty() {
                    continue;
                }
                if let Some(net) = self.net(at, own)
                    && let Some(system) = systems.class(net)
                {
                    let pin = (of.path.join(&point.path), at, net, meanings);
                    pins.entry(system).or_default().push(pin);
                }
            }
        }
        for on in pins.values_mut() {
            on.sort_by(|a, b| a.0.cmp(&b.0));
            for (this, other) in pairs.iter().flat_map(|(a, b)| [(a, b), (b, a)]) {
                let is = |all: &[MeaningRef], m: &MeaningRef| {
                    all.iter().any(|x| x.def == m.def && x.members == m.members)
                };
                let mut same = on.iter().filter(|(.., m)| is(m, this));
                let (Some((first, first_at, ..)), Some((second, at, net, _))) = (same.next(), same.next())
                else {
                    continue;
                };
                if on.iter().any(|(.., m)| is(m, other)) {
                    continue;
                }
                let Some(loc) = self.written_at(w, *at) else {
                    continue;
                };
                let name = |m: &MeaningRef| format!("{}.{}", w.name(m.def), m.members.join("."));
                let (this, other) = (name(this), name(other));
                let message = format!(
                    "`{first}` and `{second}` are both `{this}` on the net `{}`; `pairs` connects `{this}` to `{other}`",
                    self.nets[*net].name
                );
                let mut finding = Finding::error(codes::MEANING_PAIRING, loc, message);
                finding.severity = Severity::Warning;
                if let Some(place) = self.written_at(w, *first_at) {
                    finding = finding.with_label(place, format!("`{first}` is `{this}` here"));
                }
                finding.hint = Some(format!(
                    "cross the connection: `{this}` of one side goes to `{other}` of the other side"
                ));
                found.push((self.instances[*at].path.clone(), finding));
            }
        }
    }
    /// Two meanings of one `exclusive` family on one net (spec 9.2).
    fn exclusive(&self, w: &World<'_>, found: &mut Vec<(Path, Finding)>) {
        let families = w.families();
        self.crossed(w, &families, found);
        for (net, stated) in self.stated() {
            for family in &families {
                let mut first: Option<(usize, usize, Loc)> = None;
                let mut members: Vec<(usize, usize, Loc)> = Vec::new();
                for (depth, meaning, loc) in &stated {
                    let implied = w.implied(meaning);
                    for (i, _) in family.iter().enumerate().filter(|(_, m)| implied.contains(m)) {
                        members.push((*depth, i, *loc));
                    }
                }
                // From the root inwards, in source order: the later one is at fault.
                members.sort_by_key(|(depth, i, loc)| (std::cmp::Reverse(*depth), *loc, *i));
                for (depth, member, loc) in members {
                    let Some((_, other, other_loc)) = first else {
                        first = Some((depth, member, loc));
                        continue;
                    };
                    if other != member {
                        let name = |i: usize| family.get(i).map_or("", |m| w.name(m.def));
                        let message = format!(
                            "the net `{}` is {} and {}, which exclude each other",
                            self.nets[net].name,
                            name(other),
                            name(member)
                        );
                        let finding = Finding::error(codes::MEANING_EXCLUSIVE, loc, message);
                        found.push((Path::root(), finding.with_label(other_loc, "the other meaning")));
                        break;
                    }
                }
            }
        }
    }
}

/// What geometry reads once the fields have settled. Where the parts stand is not known here.
struct Fields<'r>(&'r dyn Cells);

impl geometry::Leaves for Fields<'_> {
    fn quantity(&mut self, sym: &Sym) -> Option<Quantity> {
        (sym.later().is_none() && !sym.has_query()).then(|| sym.eval(self.0))
    }
}
/// The settled fields as one instance reads them. Queries have no answer here; see [`Selection`].
#[derive(Clone, Copy, Debug)]
pub struct View<'d> {
    pub design: &'d Design,
    pub at: usize,
}

impl Cells for View<'_> {
    fn get(&self, cell: CellRef) -> Quantity {
        self.design.field(self.at, cell)
    }
    fn frozen(&self, cell: CellRef) -> Option<Quantity> {
        Some(self.get(cell))
    }
}

/// Two meanings each, of which one net has both or neither.
type Pairs = Vec<(MeaningRef, MeaningRef)>;
impl World<'_> {
    /// The word after the colon of a connection kind.
    pub fn medium(&self, kind: DefId) -> Option<&str> {
        match &self.program.stmt(kind).kind {
            StmtKind::Connection(c) => c.medium.as_ref().map(|m| m.name.as_str()),
            _ => None,
        }
    }

    /// The modules of a kind that the project declares and that need no arguments.
    pub fn modules_of(&self, kind: &str) -> impl Iterator<Item = DefId> {
        self.program.def_ids().filter(move |def| {
            let sig = self.signatures.modules.get(def);
            let own = !self.program.is_std(self.program.def(*def).file);
            own && sig.is_some_and(|s| {
                s.kind.as_ref().is_some_and(|k| k.name == kind)
                    && s.params.iter().all(|p| p.default.is_some())
            })
        })
    }

    pub fn is_component(&self, def: DefId) -> bool {
        let sig = self.signatures.modules.get(&def);
        sig.and_then(|s| s.kind.as_ref())
            .is_some_and(|k| k.name == "component")
    }

    /// The members that `pairs` connects, over every meaning of the program.
    fn pairs(&self) -> Vec<(MeaningRef, MeaningRef)> {
        fn of(def: DefId, path: &[Arc<str>], body: &[Stmt], members: &[MeaningMember], out: &mut Pairs) {
            let named = |name: &str| MeaningRef {
                def,
                number: None,
                members: path.iter().cloned().chain([name.into()]).collect(),
            };
            for stmt in body {
                if let StmtKind::Pairs(pairs) = &stmt.kind {
                    out.extend(pairs.iter().map(|(a, b)| (named(&a.name), named(&b.name))));
                }
            }
            for member in members {
                let path: Vec<Arc<str>> = path
                    .iter()
                    .cloned()
                    .chain([member.name.name.as_str().into()])
                    .collect();
                of(def, &path, &member.body, &member.members, out);
            }
        }
        let mut out = Pairs::new();
        for def in self.program.def_ids() {
            if let StmtKind::Meaning(m) = &self.program.stmt(def).kind {
                of(def, &[], &m.body, &m.members, &mut out);
            }
        }
        out
    }
    /// The `exclusive` families of the program.
    fn families(&self) -> Vec<Vec<MeaningRef>> {
        let mut out = Vec::new();
        for file in self.program.file_ixs() {
            for stmt in &self.program.file(file).ast.stmts {
                let StmtKind::Exclusive(members) = &stmt.kind else {
                    continue;
                };
                let members = members.iter().filter_map(|m| {
                    Some(MeaningRef {
                        def: self.declared(file, Space::Meaning, &m.path)?,
                        number: None,
                        members: m.members.iter().map(|n| n.name.as_str().into()).collect(),
                    })
                });
                out.push(members.collect());
            }
        }
        out
    }
}
