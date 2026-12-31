//! The definitions of a context in layers (its field `libraries`, spec section 10.5): where two layers define a part with
//! one part number, the first one stands for both, in blocks of other people too.

use std::collections::BTreeMap;

use zap_base::diag::Severity;
use zap_base::world::Root;

use super::super::program::DefId;
use super::codes;
use super::eval::parameter;
use super::fragment::Finding;
use super::patch::{Patch, PatchKind, What};
use super::value::{Loc, Value};
use super::world::World;

/// How many pins a message names.
const NAMED: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Layer {
    Project,
    Package(Root),
    /// The standard library.
    Generic,
}

/// A manufacturer and its number, in one spelling.
type Number = (String, String);

/// What stands for what under `libraries`, as patches on the root, and where a pair does not agree on the pins.
pub(super) fn replacements(w: &World<'_>, libraries: Option<&Value>) -> (Vec<Patch>, Vec<Finding>) {
    let stack = stack(w, libraries);
    let numbered = |d: &DefId| {
        let sig = w.signatures.modules.get(d);
        w.is_component(*d) && sig.is_some_and(|s| s.param("part").is_some())
    };
    let parts: Vec<DefId> = w.program.def_ids().filter(numbered).collect();
    // Most projects define no parts, and std has none twice.
    if parts.iter().all(|d| layer(w, *d) == Layer::Generic) {
        return (Vec::new(), Vec::new());
    }
    let mut by_number: BTreeMap<Number, Vec<DefId>> = BTreeMap::new();
    for def in parts {
        if let Some(number) = number(w, def) {
            by_number.entry(number).or_default().push(def);
        }
    }
    let (mut patches, mut findings) = (Vec::new(), Vec::new());
    for defs in by_number.values().filter(|defs| defs.len() > 1) {
        let rank = |d: &DefId| stack.iter().position(|l| *l == layer(w, *d));
        let Some(first) = defs.iter().filter_map(rank).min() else {
            continue;
        };
        let mut firsts = defs.iter().filter(|d| rank(d) == Some(first));
        // Of two in one layer none is the one that is meant.
        let (Some(by), None) = (firsts.next(), firsts.next()) else {
            continue;
        };
        // A layer nobody lists keeps its parts from std, which knows less of them, but not from the project.
        let gives_way = |d: &DefId| match rank(d) {
            Some(at) => at > first,
            None => stack.get(first) != Some(&Layer::Generic),
        };
        for from in defs.iter().filter(|d| gives_way(d)) {
            let loc = name_of(w, *by);
            let (lacks, differs) = disagreement(w, *from, *by);
            if !lacks.is_empty() || !differs.is_empty() {
                let (new, old) = (w.name(*by), w.name(*from));
                let message = if lacks.is_empty() {
                    format!(
                        "`{new}` takes the place of `{old}` with other pins: {}",
                        differs.join(", ")
                    )
                } else {
                    format!(
                        "`{new}` is the same part as `{old}` and cannot take its place: it lacks {}",
                        lacks.join(", ")
                    )
                };
                let finding = Finding::error(codes::LIBRARY_PINS, loc, message)
                    .with_severity(Severity::Warning)
                    .with_label(name_of(w, *from), "the one it takes the place of")
                    .with_hint("compare both with the datasheet");
                findings.push(finding);
            }
            if lacks.is_empty() {
                patches.push(Patch {
                    loc,
                    up: 1,
                    sealed: false,
                    kind: PatchKind::Override,
                    what: What::Library { from: *from, by: *by },
                });
            }
        }
    }
    (patches, findings)
}

fn stack(w: &World<'_>, libraries: Option<&Value>) -> Vec<Layer> {
    let stated = libraries.and_then(Value::elements).unwrap_or_default();
    let layer = |value: &Value| {
        let Value::Variant { def, index, data } = value.plain() else {
            return None;
        };
        match (w.variant(*def, *index)?, data.first().map(|(_, v)| v.plain())) {
            ("project", _) => Some(Layer::Project),
            ("generic", _) => Some(Layer::Generic),
            ("package", Some(Value::Str(name))) => {
                w.program.dependencies.get(&**name).cloned().map(Layer::Package)
            }
            _ => None,
        }
    };
    stated.iter().filter_map(|(_, v)| layer(v)).collect()
}

fn layer(w: &World<'_>, def: DefId) -> Layer {
    let file = w.program.def(def).file;
    if w.program.is_std(file) {
        return Layer::Generic;
    }
    match &w.program.file(file).path.root {
        Root::Project => Layer::Project,
        root => Layer::Package(root.clone()),
    }
}

fn number(w: &World<'_>, def: DefId) -> Option<Number> {
    let part = parameter(w, def, "part")?;
    let Value::Struct(part) = part.plain() else {
        return None;
    };
    let text = |name: &str| match part.field(name).map(Value::plain) {
        Some(Value::Str(text)) if !text.trim().is_empty() => Some(text.trim().to_lowercase()),
        _ => None,
    };
    Some((text("manufacturer")?, text("mpn")?))
}

pub(super) fn name_of(w: &World<'_>, def: DefId) -> Loc {
    let of = w.program.def(def);
    w.loc(of.file, w.module(def).map_or(of.span, |m| m.name.span))
}
/// A pad, or several as `1+6`.
fn shown(w: &World<'_>, pad: &Value) -> String {
    match pad.elements() {
        Some(pads) => pads
            .iter()
            .map(|(_, p)| shown(w, p))
            .collect::<Vec<_>>()
            .join("+"),
        None => w
            .key(pad)
            .map_or_else(String::new, |k| k.to_string().replace('"', "")),
    }
}

/// The ports of `from` that `by` does not have, and the pins they have on different pads.
pub(super) fn disagreement(w: &World<'_>, from: DefId, by: DefId) -> (Vec<String>, Vec<String>) {
    let of = |def| w.signatures.modules.get(&def);
    let (Some(old), Some(new)) = (of(from), of(by)) else {
        return (Vec::new(), Vec::new());
    };
    let has = |name: &str| new.ports.iter().any(|p| p.name == name);
    let ports = old.ports.iter().filter(|_| !old.open && !new.open);
    let same_type =
        |p: &&super::super::sig::Member| new.ports.iter().any(|n| n.name == p.name && n.ty == p.ty);
    let lacks = ports
        .filter(|p| !same_type(p))
        .map(|p| match has(&p.name) {
            true => format!("a port `{}` of the same kind", p.name),
            false => format!("`{}`", p.name),
        })
        .collect();
    let pads = |def| -> BTreeMap<String, String> {
        let pads = parameter(w, def, "pads").and_then(|p| p.elements());
        let pads = pads.unwrap_or_default().into_iter();
        pads.map(|(pin, pad)| (pin.to_string().replace('"', ""), shown(w, &pad)))
            .collect()
    };
    let (here, there) = (pads(by), pads(from));
    // A part that says nothing of its pads takes them from its package.
    if here.is_empty() || there.is_empty() {
        return (lacks, Vec::new());
    }
    let pins: std::collections::BTreeSet<&String> = here.keys().chain(there.keys()).collect();
    let on = |pad: Option<&String>| pad.map_or_else(|| "on no pad".to_owned(), |p| format!("on pad {p}"));
    let mut differs: Vec<String> = pins
        .into_iter()
        .filter(|pin| here.get(*pin) != there.get(*pin))
        .map(|pin| {
            let (new, old) = (on(here.get(pin)), on(there.get(pin)));
            format!("`{pin}` is {new}, there {old}")
        })
        .collect();
    let more = differs.len().saturating_sub(NAMED);
    differs.truncate(NAMED);
    if more > 0 {
        differs.push(format!("{more} more"));
    }
    (lacks, differs)
}
