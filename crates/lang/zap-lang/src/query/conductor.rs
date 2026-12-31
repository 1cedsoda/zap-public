//! Conductors between nets (spec section 9.8): system nets, and what a device or cabinet is wired with.
//!
//! A conductor is a fact of `std::conductor` with two connection points of any medium. It joins no nets: each side keeps
//! its own, so a board has the same nets alone and in a device.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::Arc;

use zap_base::num::Bound;

use super::super::program::{DefId, Space};
use super::codes;
use super::design::{Design, View};
use super::facts::Identity;
use super::fragment::{Finding, PointRole};
use super::path::Path;
use super::quantity::Quantity;
use super::union::Classes;
use super::value::{Loc, MeaningRef, PointRef, Value};
use super::world::World;

/// A conductor of the design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conductor {
    /// The instance that states it, by position in [`Design::instances`].
    pub instance: usize,
    pub identity: Identity,
    /// A variant of `ConductorKind`.
    pub kind: Arc<str>,
    /// The nets at its ends, by position in [`Design::nets`].
    pub ends: [usize; 2],
    pub section: Option<Quantity>,
    pub length: Option<Quantity>,
    pub color: Option<Arc<str>>,
}

/// Which nets conductors join, by position in [`Design::nets`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Systems {
    of: Vec<usize>,
}

/// A wire, or one core of a cable, with the pins at its ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireEntry {
    pub path: Path,
    pub identity: Identity,
    /// Empty where the end is open.
    pub ends: [Vec<Path>; 2],
    pub section: Option<Quantity>,
    pub length: Option<Quantity>,
    pub color: Option<Arc<str>>,
}

/// An instance with cores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CableEntry {
    pub path: Path,
    pub module: DefId,
    pub cores: usize,
    /// Those with something at both ends.
    pub used: usize,
    pub section: Option<Quantity>,
    pub length: Option<Quantity>,
    /// What it runs between: the outermost instances that do not hold the cable, looking through mated connectors.
    pub ends: [Vec<Path>; 2],
}

impl Systems {
    /// The number of the system net a net belongs to.
    pub fn class(&self, net: usize) -> Option<usize> {
        self.of.get(net).copied()
    }
    /// The nets of one system net, `net` among them.
    pub fn with(&self, net: usize) -> impl Iterator<Item = usize> + '_ {
        let class = self.of.get(net).copied();
        let nets = self.of.iter().enumerate();
        nets.filter(move |(_, c)| class == Some(**c)).map(|(i, _)| i)
    }
}

impl World<'_> {
    /// The fact type of a conductor.
    pub(super) fn conductor(&self) -> Option<DefId> {
        self.program.std_def("conductor", Space::Value, "Conductor")
    }
}

impl Design {
    /// The conductors in force: the instances from the root inwards, those of one instance by identity.
    pub fn conductors(&self, w: &World<'_>) -> Vec<Conductor> {
        let Some(def) = w.conductor() else {
            return Vec::new();
        };
        let facts = self.facts().filter(|(_, f)| f.value.def == def);
        let read = |(at, fact): (usize, &super::facts::Fact)| {
            let end = |name| match fact.value.field(name)?.plain() {
                Value::Point(point) => self.net(at, *point),
                _ => None,
            };
            let variant = |name| match fact.value.field(name)?.plain() {
                Value::Variant { def, index, .. } => Some(Arc::from(w.variant(*def, *index)?)),
                _ => None,
            };
            let quantity = |name| {
                let value = match fact.value.field(name)?.plain() {
                    Value::Quantity(q) => (**q).clone(),
                    Value::Sym(s) => s.eval(&View { design: self, at }),
                    _ => return None,
                };
                (!value.is_entire()).then_some(value)
            };
            Some(Conductor {
                instance: at,
                identity: fact.identity.clone(),
                kind: variant("kind")?,
                ends: [end("a")?, end("b")?],
                section: quantity("section"),
                length: quantity("length"),
                color: variant("color"),
            })
        };
        facts.filter_map(read).collect()
    }

    /// What conductors join, over any number of them.
    pub fn systems(&self, w: &World<'_>) -> Systems {
        let mut classes = Classes::new(self.nets.len());
        for conductor in self.conductors(w) {
            let [a, b] = conductor.ends;
            classes.join(a, b);
        }
        Systems {
            of: (0..self.nets.len()).map(|i| classes.find(i)).collect(),
        }
    }

    /// The physical boards: instances of a kind that numbers its parts for print. By position in
    /// [`Design::instances`].
    pub fn boards<'s>(&'s self, w: &'s World<'_>) -> impl Iterator<Item = usize> + 's {
        let is = |def: DefId| {
            let kind = w.signatures.modules.get(&def).and_then(|m| m.kind.as_ref());
            kind.is_some_and(|k| k.designator_scope.as_deref() == Some("print"))
        };
        let all = self.instances.iter().enumerate();
        all.filter(move |(_, i)| is(i.fragment.module)).map(|(at, _)| at)
    }

    /// The wires and cores, in path order.
    pub fn wiring(&self, w: &World<'_>) -> Vec<WireEntry> {
        let conductors: Vec<Conductor> = self.conductors(w).into_iter().filter(is_laid).collect();
        let laid = conductors.iter().map(|c| c.instance).collect();
        let mut out: Vec<WireEntry> = conductors
            .into_iter()
            .map(|c| WireEntry {
                path: self.instances[c.instance].path.clone(),
                ends: c.ends.map(|net| self.at_end(w, &laid, net, c.instance)),
                identity: c.identity,
                section: c.section,
                length: c.length,
                color: c.color,
            })
            .collect();
        out.sort_by(|a, b| (&a.path, &a.identity).cmp(&(&b.path, &b.identity)));
        out
    }

    /// The cables, in path order.
    pub fn cables(&self, w: &World<'_>) -> Vec<CableEntry> {
        let conductors = self.conductors(w);
        let laid = conductors
            .iter()
            .filter(|c| is_laid(c))
            .map(|c| c.instance)
            .collect();
        let mut out: Vec<CableEntry> = Vec::new();
        let cables: BTreeSet<usize> = conductors
            .iter()
            .filter(|c| &*c.kind == "core")
            .map(|c| c.instance)
            .collect();
        for at in cables {
            let cores: Vec<&Conductor> = conductors
                .iter()
                .filter(|c| c.instance == at && &*c.kind == "core")
                .collect();
            let used = |c: &&&Conductor| {
                c.ends
                    .iter()
                    .all(|net| !self.at_end(w, &laid, *net, at).is_empty())
            };
            let side = |end: usize| {
                let mut found = BTreeSet::new();
                for core in &cores {
                    let net = core.ends[end];
                    // A plug that is mated stands for what its socket belongs to.
                    let mut nets: Vec<usize> = conductors
                        .iter()
                        .filter(|c| &*c.kind == "contact" && c.ends.contains(&net))
                        .map(|c| if c.ends[0] == net { c.ends[1] } else { c.ends[0] })
                        .collect();
                    if nets.is_empty() {
                        nets.push(net);
                    }
                    for net in nets {
                        let parts = self.parts_on(w, &laid, net, at).into_iter();
                        found.extend(parts.map(|part| self.apart(part, at)));
                    }
                }
                found
                    .into_iter()
                    .map(|i| self.instances[i].path.clone())
                    .collect()
            };
            let first = cores.first();
            out.push(CableEntry {
                path: self.instances[at].path.clone(),
                module: self.instances[at].fragment.module,
                cores: cores.len(),
                used: cores.iter().filter(used).count(),
                section: first.and_then(|c| c.section.clone()),
                length: first.and_then(|c| c.length.clone()),
                ends: [side(0), side(1)],
            });
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    /// The pins on a net but those of the instance `but`, and the ports of the root.
    /// The pins at one end of a conductor of the instance `but`, and the ports of the root there. Other wires on the net
    /// count only where nothing else is.
    fn at_end(&self, w: &World<'_>, laid: &BTreeSet<usize>, net: usize, but: usize) -> Vec<Path> {
        let pins = self.nets[net].points.iter().filter(|(at, _)| *at != but);
        let pins = pins.filter_map(|(at, i)| {
            let of = &self.instances[*at];
            let point = of.fragment.points.get(*i as usize)?;
            let shown = *at == 0 || w.is_component(of.fragment.module);
            (shown && point.role == PointRole::Port).then(|| (laid.contains(at), of.path.join(&point.path)))
        });
        let (wires, mut parts): (Vec<_>, Vec<_>) = pins.partition(|(wire, _)| *wire);
        if parts.is_empty() {
            parts = wires;
        }
        let mut out: Vec<Path> = parts.into_iter().map(|(_, path)| path).collect();
        out.sort();
        out
    }

    /// The parts with a pin on a net, but the instance `but`.
    /// The parts with a pin on a net, but the instance `but`; other wires count only where nothing else is.
    fn parts_on(&self, w: &World<'_>, laid: &BTreeSet<usize>, net: usize, but: usize) -> Vec<usize> {
        let on = self.nets[net].points.iter().map(|(at, _)| *at);
        let parts = on.filter(|at| *at != but && w.is_component(self.instances[*at].fragment.module));
        let (wires, parts): (Vec<_>, Vec<_>) = parts.partition(|at| laid.contains(at));
        if parts.is_empty() { wires } else { parts }
    }

    /// The outermost instance around `at` that does not hold `other`.
    fn apart(&self, at: usize, other: usize) -> usize {
        let mut found = at;
        while let Some(parent) = self.parent(found) {
            if self.subtree(parent).contains(&other) {
                break;
            }
            found = parent;
        }
        found
    }

    fn parent(&self, at: usize) -> Option<usize> {
        let depth = self.instances.get(at)?.depth;
        (0..at).rev().find(|i| self.instances[*i].depth < depth)
    }

    /// The `let` that stands for an instance in the project's own text: its own, or that of the instance of std around
    /// it that the project made.
    pub(in super::super) fn written_at(&self, w: &World<'_>, at: usize) -> Option<Loc> {
        let mut at = at;
        loop {
            let parent = self.parent(at)?;
            let of = &self.instances[parent];
            let child = of.children.iter().position(|c| *c == at)?;
            let loc = of.fragment.children.get(child)?.loc;
            if !w.program.is_std(loc.file) {
                return Some(loc);
            }
            at = parent;
        }
    }

    /// Conductors that join nets whose meanings exclude each other: a cable with crossed cores.
    pub(super) fn crossed(
        &self,
        w: &World<'_>,
        families: &[Vec<MeaningRef>],
        found: &mut Vec<(Path, Finding)>,
    ) {
        let conductors = self.conductors(w);
        if conductors.is_empty() {
            return;
        }
        let stated = self.stated();
        for family in families {
            // By net, then by class: the member of the family it has, with the net and the statement that say so.
            let mut member: Vec<Option<(usize, usize, Loc)>> = vec![None; self.nets.len()];
            for (net, meanings) in &stated {
                let of = meanings.iter().filter_map(|(_, meaning, loc)| {
                    let implied = w.implied(meaning);
                    let i = family.iter().position(|m| implied.contains(m))?;
                    Some((i, *net, *loc))
                });
                member[*net] = of.min_by_key(|(i, _, loc)| (*loc, *i));
            }
            let mut classes = Classes::new(self.nets.len());
            for conductor in &conductors {
                let (a, b) = (classes.find(conductor.ends[0]), classes.find(conductor.ends[1]));
                if let (Some((i, net, loc)), Some((j, other, other_loc))) = (member[a], member[b])
                    && i != j
                {
                    let name = |i: usize| family.get(i).map_or("", |m| w.name(m.def));
                    let path = &self.instances[conductor.instance].path;
                    let message = format!(
                        "`{path}` joins `{}`, which is {}, to `{}`, which is {}; they exclude each other",
                        self.nets[net].name,
                        name(i),
                        self.nets[other].name,
                        name(j)
                    );
                    let at = self.written_at(w, conductor.instance).unwrap_or(loc);
                    // What a crossed conductor carries says nothing more.
                    let of_rule = |f: &Finding| f.loc == at && f.code == codes::ASSERT_FAILED;
                    found.retain(|(_, f)| !of_rule(f));
                    let finding = Finding::error(codes::MEANING_EXCLUSIVE, at, message)
                        .with_label(loc, format!("{} here", name(i)))
                        .with_label(other_loc, format!("{} here", name(j)));
                    found.push((path.clone(), finding));
                    // Joined, every further conductor would repeat it.
                    continue;
                }
                classes.join(a, b);
                member[classes.find(a)] = member[a].or(member[b]);
            }
        }
    }

    // ---- reference formats (spec section 16.5) ---------------------------------------------------------------------------

    /// The netlist of each board in its own names, after a line `[path]`.
    pub fn board_netlists(&self, w: &World<'_>) -> String {
        let mut out = String::new();
        for at in self.boards(w) {
            let _ = writeln!(out, "[{}]", self.instances[at].path);
            out.push_str(&self.netlist_of(w, at, None));
        }
        out
    }

    /// One line per system net of two or more nets.
    pub fn system_list(&self, w: &World<'_>) -> String {
        let systems = self.systems(w);
        let mut out = String::new();
        for net in 0..self.nets.len() {
            let nets: Vec<usize> = systems.with(net).collect();
            if nets.len() < 2 || nets.first() != Some(&net) {
                continue;
            }
            let names: Vec<String> = nets.iter().map(|n| self.nets[*n].name.to_string()).collect();
            let _ = writeln!(out, "{}", names.join(", "));
        }
        out
    }

    /// One line per wire and core.
    pub fn wiring_list(&self, w: &World<'_>) -> String {
        let mut out = String::new();
        for wire in self.wiring(w) {
            let _ = write!(out, "{}{}: {}", wire.path, wire.identity, between(&wire.ends));
            let color = wire.color.as_deref().map(str::to_owned);
            for part in [square_mm(wire.section.as_ref()), mm(wire.length.as_ref()), color] {
                let _ = part.map_or(Ok(()), |p| write!(out, ", {p}"));
            }
            out.push('\n');
        }
        out
    }

    /// One line per cable.
    pub fn cable_list(&self, w: &World<'_>) -> String {
        let mut out = String::new();
        for cable in self.cables(w) {
            let _ = write!(out, "{}: {} {}", cable.path, w.name(cable.module), cable.cores);
            if let Some(section) = square_mm(cable.section.as_ref()) {
                let _ = write!(out, " x {section}");
            }
            if let Some(length) = mm(cable.length.as_ref()) {
                let _ = write!(out, ", {length}");
            }
            let _ = writeln!(
                out,
                ", {}, {} of {} cores used",
                between(&cable.ends),
                cable.used,
                cable.cores
            );
        }
        out
    }
}

/// Whether someone lays it: contacts and terminals come with their part.
fn is_laid(conductor: &Conductor) -> bool {
    matches!(&*conductor.kind, "wire" | "core")
}

fn between(ends: &[Vec<Path>; 2]) -> String {
    let [a, b] = ends.each_ref().map(|end| {
        let names: Vec<String> = end.iter().map(Path::to_string).collect();
        if names.is_empty() {
            "nc".to_owned()
        } else {
            names.join(" + ")
        }
    });
    format!("{a} - {b}")
}

fn square_mm(area: Option<&Quantity>) -> Option<String> {
    Some(format!("{}mm2", scaled(area?, 1_000_000)))
}

fn mm(length: Option<&Quantity>) -> Option<String> {
    Some(format!("{}mm", scaled(length?, 1000)))
}

fn scaled(q: &Quantity, by: i64) -> Quantity {
    q.mul(&Quantity::point(Bound::from(by)))
}

/// The own points of a fragment that its conductors end at.
pub(super) fn ends_of(w: &World<'_>, facts: &super::facts::Facts) -> Vec<PointRef> {
    let Some(def) = w.conductor() else {
        return Vec::new();
    };
    let ends = facts
        .of(def)
        .flat_map(|f| [f.value.field("a"), f.value.field("b")]);
    ends.flatten()
        .filter_map(|v| match v.plain() {
            Value::Point(point) => Some(*point),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests;
