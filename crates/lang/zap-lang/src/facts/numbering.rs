//! What a context says about designators (spec section 10.3), as plain data: which parts are numbered together for each
//! role, by which policy, and which texts are assigned. The numbers themselves are pinned and given in `zap-build`.

use std::collections::BTreeMap;

use zap_base::diag::{Diagnostic, Span};
use zap_model::{Design as Model, Path, refdes};

use super::super::program::DefId;
use super::super::query::design::Design;
use super::super::query::value::{Callable, Value};
use super::super::query::world::World;
use super::codes::FACT_CONFLICT;
use super::model::text;
use super::read::Read;

/// The parts of a design and how each role numbers them.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// Every part, fitted or not, in path order.
    pub parts: Vec<Part>,
    /// The boards, in path order.
    pub boards: Vec<Unit>,
    pub print: Rule,
    pub assembly: Rule,
    /// Two texts for one part.
    pub conflicts: Vec<Diagnostic>,
}

#[derive(Clone, Debug)]
pub struct Part {
    pub path: Path,
    /// The letters of its class.
    pub prefix: String,
    /// The `let` of the part.
    pub span: Span,
    /// By position in [`Plan::boards`].
    pub board: Option<usize>,
    instance: usize,
}

/// An instance with the parts in it, by position in [`Plan::parts`].
#[derive(Clone, Debug)]
pub struct Unit {
    pub path: Path,
    pub module: String,
    pub parts: Vec<usize>,
}

/// How one role is numbered.
#[derive(Clone, Debug, Default)]
pub enum Rule {
    /// As the other role.
    #[default]
    Same,
    Own {
        policy: Policy,
        scopes: Vec<Scope>,
    },
}

/// The parts whose designators differ from each other.
#[derive(Clone, Debug)]
pub struct Scope {
    pub of: Unit,
    /// In source order; one for a part.
    pub assigned: Vec<Assigned>,
}

/// A text that `designate` fixes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assigned {
    /// By position in [`Plan::parts`].
    pub part: usize,
    pub text: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Policy {
    PathOrder,
    Position,
    Locked,
    /// The template, with `{board}`, `{copy}` and `{print}`.
    PrefixBoard(String),
    /// The instances of the module, each with the parts it numbers.
    Hundreds(Vec<Unit>),
    By(Callable),
}

/// Where a role numbers its parts together.
enum Within {
    Root,
    Board,
    Panel,
    Each(DefId),
}

/// Reads what the context of `design` says; `model` is the design as the engines see it.
pub fn plan(w: &World<'_>, design: &Design, model: &Model) -> Plan {
    w.set_rates(design.context.value("rates"));
    let read = Read::new(w, design);
    let mut order: Vec<usize> = (0..design.instances.len()).collect();
    order.sort_by_key(|i| design.instances.get(*i).map(|i| &i.path));
    let mut out = Plan::default();
    let mut boards: Vec<usize> = design.boards(w).collect();
    boards.sort_by_key(|i| design.instances.get(*i).map(|i| &i.path));
    for at in order {
        let path = read.path_of(at);
        let Some(prefix) = refdes::prefix(model, &path) else {
            continue;
        };
        let board = read.around(at).find_map(|i| boards.iter().position(|b| *b == i));
        out.parts.push(Part {
            prefix: prefix.into_owned(),
            span: read.span_of(at),
            board,
            instance: at,
            path,
        });
    }
    out.boards = units(&read, &out.parts, &boards);
    let designators = match design.context.value("designators") {
        Some(Value::Struct(s)) => Some(s),
        _ => None,
    };
    for role in ["print", "assembly"] {
        let stated = designators.and_then(|s| s.field(role));
        let (rule, conflicts) = rule(&read, &out.parts, role, stated);
        out.conflicts.extend(conflicts);
        match role {
            "print" => out.print = rule,
            _ => out.assembly = rule,
        }
    }
    if let (Rule::Same, Rule::Same) = (&out.print, &out.assembly) {
        let (rule, conflicts) = own(&read, &out.parts, "print", &Within::Board, Policy::PathOrder);
        out.print = rule;
        out.conflicts.extend(conflicts);
    }
    out
}

/// The parts inside each of `instances`, those of a nested one with the inner.
fn units(read: &Read<'_, '_>, parts: &[Part], instances: &[usize]) -> Vec<Unit> {
    let mut within: BTreeMap<usize, Vec<usize>> = instances.iter().map(|i| (*i, Vec::new())).collect();
    for (at, part) in parts.iter().enumerate() {
        let inner = read.around(part.instance).find(|i| within.contains_key(i));
        if let Some(of) = inner.and_then(|i| within.get_mut(&i)) {
            of.push(at);
        }
    }
    let unit = |i: &usize| Unit {
        path: read.path_of(*i),
        module: module_name(read, *i),
        parts: within.remove(i).unwrap_or_default(),
    };
    instances.iter().map(unit).collect()
}

fn module_name(read: &Read<'_, '_>, instance: usize) -> String {
    let of = read.design.instances.get(instance);
    of.map_or_else(String::new, |i| read.w.name(i.fragment.module).to_owned())
}

fn rule(read: &Read<'_, '_>, parts: &[Part], role: &str, stated: Option<&Value>) -> (Rule, Vec<Diagnostic>) {
    let Some(("scope", data)) = stated.and_then(|v| read.data(v)) else {
        return (Rule::Same, Vec::new());
    };
    let module = |v: Option<&Value>| match v.map(Value::plain) {
        Some(Value::Module(m)) => Some(m.def),
        _ => None,
    };
    let mut data = data.iter().map(|(_, v)| v);
    let within = match data.next().and_then(|v| read.data(v)) {
        Some(("root", _)) => Within::Root,
        Some(("panel", _)) => Within::Panel,
        Some(("each", of)) => module(of.first().map(|(_, v)| v)).map_or(Within::Root, Within::Each),
        _ => Within::Board,
    };
    let policy = match data.next().and_then(|v| read.data(v)) {
        Some(("position", _)) => Policy::Position,
        Some(("locked", _)) => Policy::Locked,
        Some(("prefix_board", of)) => {
            let template = of.first().and_then(|(_, v)| text(v));
            Policy::PrefixBoard(template.unwrap_or_default())
        }
        Some(("hundreds", of)) => {
            let instances = module(of.first().map(|(_, v)| v)).map(|def| instances_of(read, def));
            Policy::Hundreds(units(read, parts, &instances.unwrap_or_default()))
        }
        Some(("by", of)) => match of.first().map(|(_, v)| v.plain()) {
            Some(Value::Function(f)) => Policy::By((**f).clone()),
            _ => Policy::PathOrder,
        },
        _ => Policy::PathOrder,
    };
    own(read, parts, role, &within, policy)
}

/// The instances of a module and of those derived from it, in path order.
fn instances_of(read: &Read<'_, '_>, def: DefId) -> Vec<usize> {
    let all = read.design.instances.iter().enumerate();
    let mut found: Vec<_> = all
        .filter(|(_, i)| read.w.derives(i.fragment.module, def))
        .collect();
    found.sort_by_key(|(_, i)| &i.path);
    found.into_iter().map(|(at, _)| at).collect()
}

fn own(
    read: &Read<'_, '_>,
    parts: &[Part],
    role: &str,
    within: &Within,
    policy: Policy,
) -> (Rule, Vec<Diagnostic>) {
    let boards: Vec<usize> = read.design.boards(read.w).collect();
    let is = |i: usize| match within {
        Within::Root => false,
        Within::Board => boards.contains(&i),
        Within::Panel => read.kind(i) == "panel",
        Within::Each(def) => {
            let of = read.design.instances.get(i);
            of.is_some_and(|i| read.w.derives(i.fragment.module, *def))
        }
    };
    let mut scopes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (at, part) in parts.iter().enumerate() {
        // What stands outside of every scope is numbered in the build.
        let scope = read.around(part.instance).find(|i| is(*i)).unwrap_or(0);
        scopes.entry(scope).or_default().push(at);
    }
    let mut conflicts = Vec::new();
    let mut out: Vec<Scope> = scopes
        .into_iter()
        .map(|(at, own)| Scope {
            assigned: assigned(read, parts, role, at, &own, &mut conflicts),
            of: Unit {
                path: read.path_of(at),
                module: module_name(read, at),
                parts: own,
            },
        })
        .collect();
    // The first part decides, so that scopes come in path order.
    out.sort_by_key(|s| s.of.parts.first().copied());
    (Rule::Own { policy, scopes: out }, conflicts)
}

/// What the module of the scope `at` and the context assign to the parts of it.
fn assigned(
    read: &Read<'_, '_>,
    parts: &[Part],
    role: &str,
    at: usize,
    own: &[usize],
    conflicts: &mut Vec<Diagnostic>,
) -> Vec<Assigned> {
    let program = read.w.program;
    let stated = read.facts("design", "Designation").filter(|(by, _)| *by == at);
    let stated = stated.map(|(by, f)| (by, &f.value, f.loc.span(program), false));
    let context = read.design.context.designations.iter();
    let context = context.map(|(s, loc)| (0, s, loc.span(program), true));
    let mut out: Vec<Assigned> = Vec::new();
    // What a context says replaces what the one it extends says, as with its patches.
    let mut settled = Vec::new();
    for (by, fact, span, of_context) in stated.chain(context) {
        let of = fact.field("role").and_then(|v| read.variant(v));
        if of != Some(role) {
            continue;
        }
        let Some(text) = fact.field("text").and_then(text) else {
            continue;
        };
        let instances = fact
            .field("part")
            .map_or_else(Vec::new, |v| read.instances(by, v));
        for instance in instances {
            let Some(part) = own
                .iter()
                .copied()
                .find(|p| parts.get(*p).is_some_and(|p| p.instance == instance))
            else {
                continue;
            };
            if of_context && settled.contains(&part) {
                continue;
            }
            if of_context {
                settled.push(part);
            }
            match out.iter().find(|a| a.part == part) {
                Some(first) if first.text != text => {
                    let path = read.path_of(instance);
                    let message = format!("`{path}` is `{}` already, not `{text}`", first.text);
                    conflicts.push(
                        Diagnostic::error(FACT_CONFLICT, span, message)
                            .with_label(first.span, "the other designator")
                            .with_path(path.to_string()),
                    );
                }
                Some(_) => {}
                None => out.push(Assigned {
                    part,
                    text: text.clone(),
                    span,
                }),
            }
        }
    }
    out
}

impl Plan {
    /// What the function of [`Policy::By`] makes of each part and its number.
    pub fn texts(
        &self,
        w: &World<'_>,
        design: &Design,
        f: &Callable,
        numbers: &[(usize, u32)],
    ) -> (Vec<Option<String>>, Vec<Diagnostic>) {
        w.set_rates(design.context.value("rates"));
        let read = Read::new(w, design);
        let mut found = Vec::new();
        let mut text = |(part, n): &(usize, u32)| {
            let part = self.parts.get(*part)?;
            let (text, wrong) = read.selection.text_of(f, part.instance, i64::from(*n));
            for finding in wrong {
                let of = finding.diagnostic(w.program);
                if !found.contains(&of) {
                    found.push(of);
                }
            }
            text
        };
        (numbers.iter().map(&mut text).collect(), found)
    }
}
