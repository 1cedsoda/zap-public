//! Settling (spec sections 8.2 to 8.4): fields narrow through relations until nothing changes.
//!
//! Relations that share a field form a group. In a group without a circle every narrowing ends by itself; in one with a
//! circle the passes are counted. A group whose bounds (`x.max`) another one reads as constants is settled before it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::Severity;

use super::super::graph;
use super::super::incr::ran;
use super::super::program::DefId;
use super::codes;
use super::cycle::{Answer, Circle, Sight};
use super::design::Design;
use super::fragment::{Finding, Narrows, Relation};
use super::patch::{Patch, PatchKind, Pattern, What};
use super::path::Path;
use super::quantity::Quantity;
use super::select::Selection;
use super::sym::Cells;
use super::union::Classes;
use super::value::{CellRef, Loc, Sym};
use super::world::World;

/// Passes over a circle of relations before its bounds are kept as they are. A constant of the language version.
const PASSES: usize = 64;
/// Passes over a circle between two calls of the cycle solver.
const STRIDE: usize = 8;
/// How often the bounds read as constants are read again.
const FROZEN: usize = 16;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settled {
    /// By field of the design; every value for a field without any.
    pub values: Vec<Quantity>,
    /// Fields that became empty and take no further part.
    pub dead: BTreeSet<usize>,
    /// The phase-2 guards by instance and position.
    pub guards: BTreeMap<(usize, usize), Option<bool>>,
    pub findings: Vec<(Path, Finding)>,
}

impl Settled {
    pub fn holds(&self, instance: usize, guard: u32) -> bool {
        self.guards.get(&(instance, guard as usize)).copied().flatten() == Some(true)
    }

    pub fn applies(&self, instance: usize, guard: Option<u32>) -> bool {
        guard.is_none_or(|g| self.holds(instance, g))
    }
}

/// What a chosen part says about its instance (spec 8.1, phase 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen {
    /// The instance, as text.
    pub instance: String,
    /// The part, for the message of a field it leaves empty.
    pub part: String,
    pub says: Says,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Says {
    /// The own value of a part of a family in a field of the instance. A field the design does not have is skipped.
    Field { name: String, set: Quantity },
    /// The instance is built with this component, which stands for the one it names ([`super::substitute`]).
    Component { at: Path, by: DefId },
}
impl Chosen {
    /// `None` for a set that is no quantity.
    pub fn new(
        instance: impl Into<String>,
        field: impl Into<String>,
        set: &zap_model::field::ValueSet,
        part: impl Into<String>,
    ) -> Option<Chosen> {
        Some(Chosen {
            instance: instance.into(),
            part: part.into(),
            says: Says::Field {
                name: field.into(),
                set: Quantity::of(set.parts()?),
            },
        })
    }

    pub fn component(at: &Path, by: DefId, part: impl Into<String>) -> Chosen {
        Chosen {
            instance: at.to_string(),
            part: part.into(),
            says: Says::Component { at: at.clone(), by },
        }
    }
}

/// The components that were chosen, as patches on the root.
pub(super) fn chosen_parts(w: &World<'_>) -> Vec<Patch> {
    let of = w.chosen.iter().filter_map(|c| match &c.says {
        Says::Component { at, by } => Some(Patch {
            loc: super::library::name_of(w, *by),
            up: 1,
            sealed: false,
            kind: PatchKind::Override,
            what: What::Chosen {
                at: Pattern::exact(at),
                by: *by,
            },
        }),
        Says::Field { .. } => None,
    });
    of.collect()
}
/// What the chosen parts say, by field of the design.
type Start<'w> = BTreeMap<usize, (Quantity, &'w str)>;

fn start<'w>(w: &World<'w>, design: &Design) -> Start<'w> {
    let mut by_instance: BTreeMap<&str, Vec<(&'w str, &'w Quantity, &'w str)>> = BTreeMap::new();
    for chosen in w.chosen {
        if let Says::Field { name, set } = &chosen.says {
            let of = by_instance.entry(&chosen.instance).or_default();
            of.push((name, set, &chosen.part));
        }
    }
    let mut out = Start::new();
    if by_instance.is_empty() {
        return out;
    }
    for (at, instance) in design.instances.iter().enumerate() {
        let Some(chosen) = by_instance.get(instance.path.to_string().as_str()) else {
            continue;
        };
        for (i, cell) in (0u32..).zip(&instance.fragment.cells) {
            let name = cell.path.to_string();
            let Some((_, set, part)) = chosen.iter().find(|(field, ..)| *field == name) else {
                continue;
            };
            if let Some(var) = design.var(at, CellRef::Own(i)) {
                out.entry(var)
                    .and_modify(|(all, _)| *all = all.intersect(set))
                    .or_insert_with(|| ((*set).clone(), *part));
            }
        }
    }
    out
}

/// A relation of an instance with the fields it touches.
struct Node<'d> {
    at: usize,
    relation: &'d Relation,
    /// Fields narrowed or read as sets.
    live: Vec<usize>,
    /// Fields read as constants.
    constants: Vec<usize>,
}

/// Settles the design: first without the statements in phase-2 guards, then, once their conditions are read, with those
/// that hold (spec 8.6).
pub(super) fn settle(w: &World<'_>, design: &mut Design) {
    let relations = design.instances.iter().flat_map(|i| &i.fragment.relations);
    let guarded = relations.filter(|r| r.guard.is_some()).count() > 0;
    let start = start(w, design);
    // The fields have to have the same numbers, and what the chosen parts say belongs to no relation.
    let before = w
        .earlier
        .filter(|e| start.is_empty() && design.shares_numbers_of(e));
    let before = before.and_then(|e| Some((e, e.settling.get()?.as_ref()?)));
    let earlier = before.map(|(design, kept)| Earlier {
        design,
        pass: &kept.first,
        settled: kept.first_settled.as_ref().unwrap_or(&design.settled),
    });
    let (first, pass) = settled(design, &start, |_, guard| guard.is_none(), earlier);
    design.settled = first;
    let guards = conditions(w, design);
    let again = guarded && guards.values().any(|g| *g == Some(true));
    design.settled.guards = guards;
    let mut kept = Kept {
        first: pass,
        first_settled: None,
        second: None,
    };
    if again {
        let earlier = before.and_then(|(before, kept)| {
            let pass = kept.second.as_ref()?;
            (before.settled.guards == design.settled.guards).then_some(Earlier {
                design: before,
                pass,
                settled: &before.settled,
            })
        });
        let applies = |at, guard| design.settled.applies(at, guard);
        let (all, pass) = settled(design, &start, applies, earlier);
        let guards = design.settled.guards.clone();
        kept.first_settled = Some(std::mem::replace(&mut design.settled, Settled { guards, ..all }));
        kept.second = Some(pass);
    }
    let kept = start.is_empty().then_some(kept);
    design.settling.get_or_init(|| kept);
}

/// What settling a design leaves for the design after the next edit.
#[derive(Clone)]
pub(super) struct Kept {
    /// Without the statements in guards.
    first: Pass,
    /// What that settled to, where the design has what the second pass did.
    first_settled: Option<Settled>,
    /// With those that hold.
    second: Option<Pass>,
}

/// One pass over the relations of a design.
#[derive(Clone)]
struct Pass {
    plan: Arc<Plan>,
    /// For each component of the plan, where its findings end among those of the pass.
    ends: Vec<usize>,
}

/// The order in which relations settle. It follows from which fields they touch, not from what they say about them.
struct Plan {
    /// The relations in force as instance and position, in the order of the design.
    nodes: Vec<(usize, usize)>,
    /// The number of the first of each instance.
    first: Vec<usize>,
    groups: Vec<Group>,
    /// The group of each relation; one that touches no field has none.
    group_of: Vec<Option<usize>>,
    /// The groups whose fields each group reads as constants.
    reads: Vec<Vec<usize>>,
    /// Groups that read each other settle together; the flag says that they do.
    components: Vec<(Vec<usize>, bool)>,
}

/// A pass over a design with the same numbers of fields.
#[derive(Clone, Copy)]
struct Earlier<'e> {
    design: &'e Design,
    pass: &'e Pass,
    settled: &'e Settled,
}

/// Settles the relations that `applies` says are in force, by instance and guard. After `earlier`, which has the same ones
/// in force but for those of other instances than before, only what the difference reaches.
fn settled(
    design: &Design,
    start: &Start<'_>,
    applies: impl Fn(usize, Option<u32>) -> bool,
    earlier: Option<Earlier<'_>>,
) -> (Settled, Pass) {
    if let Some(found) = earlier.and_then(|e| settled_after(design, start, &applies, e)) {
        return found;
    }
    let mut numbers = Vec::new();
    let mut nodes = Vec::new();
    let mut first = Vec::with_capacity(design.instances.len());
    for (at, instance) in design.instances.iter().enumerate() {
        first.push(nodes.len());
        let relations = instance.fragment.relations.iter().enumerate();
        for (i, r) in relations.filter(|(_, r)| applies(at, r.guard)) {
            numbers.push((at, i));
            nodes.push(node(design, at, r));
        }
    }
    let plan = plan(design, &nodes, numbers, first);
    let mut run = Run::new(design, start);
    run.nodes = nodes;
    let mut ends = Vec::with_capacity(plan.components.len());
    for (component, again) in &plan.components {
        let members: Vec<&Group> = component.iter().map(|g| &plan.groups[*g]).collect();
        run.component(&members, *again);
        ends.push(run.findings.len());
    }
    let plan = Arc::new(plan);
    (run.done(), Pass { plan, ends })
}

/// `None` where a relation touches other fields than before, or others are in force.
fn settled_after(
    design: &Design,
    start: &Start<'_>,
    applies: &impl Fn(usize, Option<u32>) -> bool,
    earlier: Earlier<'_>,
) -> Option<(Settled, Pass)> {
    let plan = &earlier.pass.plan;
    // The groups with a relation that says something else, and those with one that only stands elsewhere.
    let mut other = vec![false; plan.groups.len()];
    let mut moved = vec![false; plan.groups.len()];
    let instances = earlier.design.instances.iter().zip(&design.instances);
    for (at, (old, new)) in instances.enumerate() {
        if Arc::ptr_eq(&old.fragment, &new.fragment) {
            continue;
        }
        let from = *plan.first.get(at)?;
        let to = plan.first.get(at + 1).copied().unwrap_or(plan.nodes.len());
        let relations = new.fragment.relations.iter().enumerate();
        let now = relations.filter(|(_, r)| applies(at, r.guard));
        if old.fragment.relations.len() != new.fragment.relations.len()
            || !plan
                .nodes
                .get(from..to)?
                .iter()
                .map(|(_, i)| *i)
                .eq(now.map(|(i, _)| i))
        {
            return None;
        }
        for n in from..to {
            let (_, i) = plan.nodes[n];
            let (was, is) = (&old.fragment.relations[i], &new.fragment.relations[i]);
            let same =
                (&was.left, &was.right, was.narrows, was.up) == (&is.left, &is.right, is.narrows, is.up);
            if !same {
                let (was, is) = (node(earlier.design, at, was), node(design, at, is));
                if was.live != is.live || was.constants != is.constants {
                    return None;
                }
            }
            if let Some(group) = plan.group_of[n] {
                other[group] |= !same;
                moved[group] |= was.loc != is.loc;
            }
        }
    }
    let mut run = Run::new(design, start);
    run.values.clone_from(&earlier.settled.values);
    run.dead.clone_from(&earlier.settled.dead);
    let mut ends = Vec::with_capacity(plan.components.len());
    let mut told = 0;
    for ((component, again), end) in plan.components.iter().zip(&earlier.pass.ends) {
        let findings = earlier.settled.findings.get(told..*end)?;
        told = *end;
        let is_other = |g: &usize| {
            // A finding holds the places of its statements.
            other[*g] || (moved[*g] && !findings.is_empty()) || plan.reads[*g].iter().any(|read| other[*read])
        };
        if component.iter().any(is_other) {
            component.iter().for_each(|g| other[*g] = true);
            run.of_plan(plan, component, *again);
        } else {
            run.findings.extend_from_slice(findings);
        }
        ends.push(run.findings.len());
    }
    let plan = Arc::clone(plan);
    Some((run.done(), Pass { plan, ends }))
}
/// The phase-2 guards, read on what settled without them. Queries see the same design: without the statements in guards.
fn conditions(w: &World<'_>, design: &Design) -> BTreeMap<(usize, usize), Option<bool>> {
    let mut out: BTreeMap<(usize, usize), Option<bool>> = BTreeMap::new();
    let selection = Selection::new(w, design);
    for (at, instance) in design.instances.iter().enumerate() {
        for (i, guard) in instance.fragment.guards.iter().enumerate() {
            let outer = guard
                .outer
                .is_none_or(|g| out.get(&(at, g as usize)).copied().flatten() == Some(true));
            let holds = if outer {
                selection.scope(at).answer(&guard.condition).flatten()
            } else {
                Some(false)
            };
            out.insert((at, i), holds);
        }
    }
    out
}

fn node<'d>(design: &'d Design, at: usize, relation: &'d Relation) -> Node<'d> {
    let mut live = Vec::new();
    let mut constants = Vec::new();
    for side in [&relation.left, &relation.right] {
        side.cells(&mut |cell, _, frozen| {
            if let Some(var) = design.var(at, cell) {
                if frozen {
                    constants.push(var)
                } else {
                    live.push(var)
                }
            }
        });
    }
    Node {
        at,
        relation,
        live,
        constants,
    }
}

/// What a bound (`x.max`) reads: the settled value, or that of the round before for a field that settles now.
#[derive(Clone, Copy)]
struct Constants<'d> {
    /// The fields that settle now, and what they were; nothing in the first round.
    open: Option<(&'d BTreeSet<usize>, &'d BTreeMap<usize, Quantity>)>,
}

struct Reading<'d> {
    design: &'d Design,
    at: usize,
    values: &'d [Quantity],
    constants: Constants<'d>,
}

impl Cells for Reading<'_> {
    fn get(&self, cell: CellRef) -> Quantity {
        let var = self.design.var(self.at, cell);
        var.and_then(|v| self.values.get(v).cloned())
            .unwrap_or(Quantity::ENTIRE)
    }
    fn frozen(&self, cell: CellRef) -> Option<Quantity> {
        let var = self.design.var(self.at, cell)?;
        match self.constants.open {
            Some((open, before)) if open.contains(&var) => {
                Some(before.get(&var).cloned().unwrap_or(Quantity::ENTIRE))
            }
            _ => self.values.get(var).cloned(),
        }
    }
}

/// Relations that share fields.
struct Group {
    nodes: Vec<usize>,
    /// Some field reaches itself through them.
    circle: bool,
}

fn groups(design: &Design, nodes: &[Node<'_>]) -> (Vec<Group>, Vec<Option<usize>>) {
    let mut classes = Classes::new(design.vars.len);
    let mut circles = BTreeSet::new();
    for n in nodes {
        for pair in n.live.windows(2) {
            if classes.find(pair[0]) == classes.find(pair[1]) {
                circles.insert(pair[0]);
            }
            classes.join(pair[0], pair[1]);
        }
    }
    let mut by_class: BTreeMap<usize, usize> = BTreeMap::new();
    let mut out: Vec<Group> = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        let Some(first) = n.live.first() else { continue };
        let index = *by_class.entry(classes.find(*first)).or_insert_with(|| {
            out.push(Group {
                nodes: Vec::new(),
                circle: false,
            });
            out.len() - 1
        });
        out[index].nodes.push(i);
    }
    for var in circles {
        if let Some(group) = by_class.get(&classes.find(var)) {
            out[*group].circle = true;
        }
    }
    let of_var = (0..design.vars.len)
        .map(|v| by_class.get(&classes.find(v)).copied())
        .collect();
    (out, of_var)
}

struct Run<'d> {
    design: &'d Design,
    start: &'d Start<'d>,
    /// The relations that settle now, in the order of the design.
    nodes: Vec<Node<'d>>,
    values: Vec<Quantity>,
    dead: BTreeSet<usize>,
    /// The relations that narrowed a field, in the order they did.
    narrowed: Vec<Vec<usize>>,
    findings: Vec<(Path, Finding)>,
}

fn plan(design: &Design, nodes: &[Node<'_>], numbers: Vec<(usize, usize)>, first: Vec<usize>) -> Plan {
    let (groups, of_var) = groups(design, nodes);
    let reads: Vec<Vec<usize>> = groups
        .iter()
        .map(|g| {
            let read = g.nodes.iter().flat_map(|n| &nodes[*n].constants);
            let mut read: Vec<usize> = read.filter_map(|v| of_var[*v]).collect();
            read.sort_unstable();
            read.dedup();
            read
        })
        .collect();
    let components = graph::components(&reads).into_iter().map(|component| {
        let again = component
            .iter()
            .any(|g| reads[*g].iter().any(|to| component.contains(to)));
        (component, again)
    });
    let group_of = nodes.iter().map(|n| n.live.first().and_then(|v| of_var[*v]));
    Plan {
        nodes: numbers,
        first,
        group_of: group_of.collect(),
        components: components.collect(),
        groups,
        reads,
    }
}
impl<'d> Run<'d> {
    fn new(design: &'d Design, start: &'d Start<'d>) -> Run<'d> {
        let values =
            (0..design.vars.len).map(|var| start.get(&var).map_or(Quantity::ENTIRE, |(set, _)| set.clone()));
        Run {
            design,
            start,
            nodes: Vec::new(),
            values: values.collect(),
            dead: BTreeSet::new(),
            narrowed: vec![Vec::new(); design.vars.len],
            findings: Vec::new(),
        }
    }

    fn done(self) -> Settled {
        Settled {
            values: self.values,
            dead: self.dead,
            guards: BTreeMap::new(),
            findings: self.findings,
        }
    }

    /// Settles a component of `plan` with none but its own relations, which keep their order.
    fn of_plan(&mut self, plan: &Plan, component: &[usize], again: bool) {
        let mut numbers: Vec<usize> = component
            .iter()
            .flat_map(|g| &plan.groups[*g].nodes)
            .copied()
            .collect();
        numbers.sort_unstable();
        let design = self.design;
        let nodes = numbers.iter().map(|n| {
            let (at, i) = plan.nodes[*n];
            node(design, at, &design.instances[at].fragment.relations[i])
        });
        self.nodes = nodes.collect();
        let groups = component.iter().map(|g| {
            let of = &plan.groups[*g];
            let nodes = of.nodes.iter().filter_map(|n| numbers.binary_search(n).ok());
            Group {
                nodes: nodes.collect(),
                circle: of.circle,
            }
        });
        let groups: Vec<Group> = groups.collect();
        self.component(&groups.iter().collect::<Vec<_>>(), again);
    }
    /// Settles groups that read each other's bounds; `again` if they do.
    fn component(&mut self, groups: &[&Group], again: bool) {
        ran(|c| &mut c.settled);
        let vars: BTreeSet<usize> = groups
            .iter()
            .flat_map(|g| &g.nodes)
            .flat_map(|n| self.nodes[*n].live.iter().copied())
            .collect();
        let findings = self.findings.len();
        let mut before: BTreeMap<usize, Quantity> = BTreeMap::new();
        for round in 0.. {
            for var in &vars {
                let start = self.start.get(var);
                self.values[*var] = start.map_or(Quantity::ENTIRE, |(set, _)| set.clone());
                self.dead.remove(var);
                self.narrowed[*var].clear();
            }
            self.findings.truncate(findings);
            // Bounds of settled groups are constants already; those of this one are not known in the first round.
            let constants = Constants {
                open: again.then_some((&vars, &before)),
            };
            for group in groups {
                self.group(group, constants);
            }
            if !again {
                return;
            }
            let now: BTreeMap<usize, Quantity> = vars.iter().map(|v| (*v, self.values[*v].clone())).collect();
            if round > 0 && before == now {
                return;
            }
            if round + 1 == FROZEN {
                let nodes: Vec<usize> = groups.iter().flat_map(|g| g.nodes.iter().copied()).collect();
                self.unconverged(&nodes);
                return;
            }
            before = now;
        }
    }

    fn group(&mut self, group: &Group, constants: Constants<'_>) {
        let mut readers: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for n in &group.nodes {
            for var in &self.nodes[*n].live {
                readers.entry(*var).or_default().push(*n);
            }
        }
        let mut dirty: BTreeSet<usize> = group.nodes.iter().copied().collect();
        let mut passes = 0;
        while !dirty.is_empty() {
            if group.circle && passes == PASSES {
                // The bounds reached are sound; a field without any value would have been found.
                self.unconverged(&group.nodes);
                return;
            }
            if group.circle && passes > 0 && passes % STRIDE == 0 {
                for var in self.circle(group, constants) {
                    dirty.extend(readers.get(&var).into_iter().flatten());
                }
            }
            passes += 1;
            for n in std::mem::take(&mut dirty) {
                for var in self.apply(n, constants) {
                    let others = readers.get(&var).into_iter().flatten();
                    dirty.extend(others.copied().filter(|o| *o != n || group.circle));
                }
            }
        }
    }

    /// Narrows the fields of one relation; gives back those that changed.
    fn apply(&mut self, n: usize, constants: Constants<'_>) -> Vec<usize> {
        let Node {
            at, relation, live, ..
        } = &self.nodes[n];
        if live.iter().any(|v| self.dead.contains(v)) {
            return Vec::new();
        }
        let mut wanted: Vec<(usize, Quantity)> = Vec::new();
        {
            let view = Reading {
                design: self.design,
                at: *at,
                values: &self.values,
                constants,
            };
            let mut narrow = |of: &Sym, want: &Quantity| {
                of.narrow(want, &view, &mut |cell, want| {
                    wanted.extend(self.design.var(*at, cell).map(|var| (var, want)));
                });
            };
            let right = relation.right.eval(&view);
            narrow(&relation.left, &right);
            if relation.narrows == Narrows::Both {
                let left = relation.left.eval(&view);
                narrow(&relation.right, &left.with_nominal(None));
            }
        }
        let mut changed = Vec::new();
        for (var, want) in wanted {
            match self.narrow(n, var, &want) {
                Some(true) => changed.push(var),
                Some(false) => {}
                None => break,
            }
        }
        changed
    }

    /// Narrows a field by the relation `n`, and says whether that changed it; `None` if nothing is left.
    fn narrow(&mut self, n: usize, var: usize, want: &Quantity) -> Option<bool> {
        let before = &self.values[var];
        let now = before.intersect(want);
        if now == *before {
            return Some(false);
        }
        if now.is_empty() {
            let why = format!("{before} and {want} have no value in common");
            self.empty(n, var, &why);
            return None;
        }
        if !now.same_set(before) {
            self.narrowed[var].push(n);
        }
        self.values[var] = now;
        Some(true)
    }

    /// Asks the cycle solver what the relations of a circle narrow to; gives back the fields that changed.
    fn circle(&mut self, group: &Group, constants: Constants<'_>) -> Vec<usize> {
        let mut circle = Circle::default();
        for n in &group.nodes {
            let Node {
                at, relation, live, ..
            } = &self.nodes[*n];
            if live.iter().any(|v| self.dead.contains(v)) {
                continue;
            }
            live.iter().for_each(|v| circle.field(*v, &self.values[*v]));
            let view = Reading {
                design: self.design,
                at: *at,
                values: &self.values,
                constants,
            };
            let var = |cell| self.design.var(*at, cell);
            let both = relation.narrows == Narrows::Both;
            let mut sight = Sight::new(&view, &var);
            circle.relation(*n, &relation.left, &relation.right, both, &mut sight);
        }
        let mut changed = Vec::new();
        match circle.solve() {
            Answer::Bounds(found) => {
                for bound in found {
                    match self.narrow(bound.by, bound.var, &bound.to.into()) {
                        Some(true) => changed.push(bound.var),
                        Some(false) => {}
                        None => break,
                    }
                }
            }
            Answer::Endless { var, by } => {
                self.empty(by, var, "the circle of these relations narrows it without end");
            }
        }
        changed
    }

    /// Where a relation stands in the order that decides which statement of a conflict is at fault: the outermost, of
    /// equals the later one.
    fn rank(&self, n: usize) -> (std::cmp::Reverse<usize>, Loc, &Path) {
        let node = &self.nodes[n];
        let instance = &self.design.instances[node.at];
        (
            // A patch speaks for the scope that states it.
            std::cmp::Reverse(instance.depth.saturating_sub(node.relation.up as usize)),
            node.relation.loc,
            &instance.path,
        )
    }

    fn empty(&mut self, n: usize, var: usize, why: &str) {
        self.dead.insert(var);
        // Every statement the two sets come from.
        let mut reasons: BTreeSet<usize> = BTreeSet::from([n]);
        let mut open: Vec<usize> = self.nodes[n].live.clone();
        open.push(var);
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        while let Some(var) = open.pop() {
            if !seen.insert(var) {
                continue;
            }
            for by in &self.narrowed[var] {
                if reasons.insert(*by) {
                    open.extend(&self.nodes[*by].live);
                }
            }
        }
        let mut reasons: Vec<usize> = reasons.into_iter().collect();
        reasons.sort_by(|a, b| self.rank(*b).cmp(&self.rank(*a)));
        let Some((at_fault, others)) = reasons.split_first() else {
            return;
        };
        let mut message = format!("nothing is left of this field: {why}");
        let parts: BTreeSet<&str> = seen
            .iter()
            .filter_map(|var| Some(self.start.get(var)?.1))
            .collect();
        if !parts.is_empty() {
            let parts: Vec<&str> = parts.into_iter().collect();
            message.push_str(&format!(", with {}", parts.join(", ")));
        }
        let mut finding = Finding::error(codes::FIELD_EMPTY, self.nodes[*at_fault].relation.loc, message);
        for other in others.iter().take(4) {
            finding = finding.with_label(self.nodes[*other].relation.loc, "against this");
        }
        let path = self.design.instances[self.nodes[*at_fault].at].path.clone();
        self.findings.push((path, finding));
    }

    /// Whether a relation is part of a circle: two of its fields hang together without it.
    fn closes(&self, n: usize, group: &[usize]) -> bool {
        let live = &self.nodes[n].live;
        let mut classes = Classes::new(self.design.vars.len);
        for other in group.iter().filter(|o| **o != n) {
            for pair in self.nodes[*other].live.windows(2) {
                classes.join(pair[0], pair[1]);
            }
        }
        live.iter()
            .enumerate()
            .any(|(i, a)| live[..i].iter().any(|b| classes.find(*a) == classes.find(*b)))
    }

    fn unconverged(&mut self, nodes: &[usize]) {
        let place = |n: &usize| (self.nodes[*n].relation.loc, self.nodes[*n].at);
        let circle = nodes.iter().copied().filter(|n| self.closes(*n, nodes));
        let first = circle
            .min_by_key(place)
            .or_else(|| nodes.iter().copied().min_by_key(place));
        let Some(first) = first else { return };
        let node = &self.nodes[first];
        let message = "this circle of relations still narrows; the bounds reached so far are kept";
        let finding = Finding::error(codes::SETTLE_UNCONVERGED, node.relation.loc, message);
        let path = self.design.instances[node.at].path.clone();
        self.findings.push((path, finding.with_severity(Severity::Info)));
    }
}
