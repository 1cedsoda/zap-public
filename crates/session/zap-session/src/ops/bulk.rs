//! One value for many parts: written once for each statement that gives it to some of them, wherever that stands.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Diagnostic, Span};
use zap_lang::query::design::Design;
use zap_lang::query::origin::{Places, Written};
use zap_protocol::op::ObjectPath;

use super::circuit::set_override;
use super::draft::Draft;
use super::view::{ProjectView, base_name, canonical, error, expr_text, unknown};
use crate::ops::codes;

/// How many parts a note names.
const NAMED: usize = 8;

/// The parts one place gives their value.
struct Group {
    written: Written,
    chosen: Vec<usize>,
    others: Vec<usize>,
}

pub(super) fn set_arguments(
    draft: &mut Draft<'_, '_>,
    instances: &[ObjectPath],
    param: &str,
    value: &str,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let value = expr_text(value)?;
    let Some(design) = view.design else {
        return Err(error(codes::UNKNOWN_PATH, "the design has not elaborated yet"));
    };
    let places = Places::new(view.checked, design);
    let mut chosen = BTreeSet::new();
    for path in instances {
        let at = instance(view, design, path)?;
        if places.written(at, param).is_none() {
            let message = format!("`{path}` has no parameter `{param}`");
            return Err(error(codes::UNKNOWN_PARAM, message).with_path(path.to_string()));
        }
        chosen.insert(at);
    }
    for group in groups(&places, design, &chosen, param) {
        write(draft, design, &places, group, param, &value)?;
    }
    Ok(())
}

/// The instance a path names, from the root of the design or from a module of the project.
fn instance(view: &ProjectView<'_>, design: &Design, path: &ObjectPath) -> Result<usize, Diagnostic> {
    let (scope, rest) = view.split(path)?;
    let wanted = canonical(&rest.join("."));
    let around = design.instances.iter().filter(|i| i.fragment.module == scope.def);
    let around: Vec<_> = around.collect();
    let below = |of: &zap_lang::query::design::Instance| {
        around.iter().any(|a| {
            let rest = of.path.below(&a.path).filter(|p| !p.is_root());
            rest.is_some_and(|p| p.to_string() == wanted)
        })
    };
    design
        .instances
        .iter()
        .position(below)
        .ok_or_else(|| unknown(path, "instance").with_path(path.to_string()))
}

/// The places that give the chosen parts their value, each with the other parts that have it from there.
fn groups(places: &Places<'_>, design: &Design, chosen: &BTreeSet<usize>, param: &str) -> Vec<Group> {
    let mut out: BTreeMap<(u32, u32, u32), Group> = BTreeMap::new();
    let mut others = Vec::new();
    for at in 0..design.instances.len() {
        let Some(written) = places.written(at, param) else {
            continue;
        };
        if !chosen.contains(&at) {
            others.push((at, key(&written)));
            continue;
        }
        let group = out.entry(key(&written)).or_insert_with(|| Group {
            written,
            chosen: Vec::new(),
            others: Vec::new(),
        });
        group.chosen.push(at);
    }
    for (at, key) in others {
        if let Some(group) = out.get_mut(&key) {
            group.others.push(at);
        }
    }
    out.into_values().collect()
}

fn key(written: &Written) -> (u32, u32, u32) {
    let at = place(written);
    (at.file.0, at.start, at.end)
}

fn place(written: &Written) -> Span {
    match written {
        Written::Argument(at) | Written::Computed(at) => *at,
        Written::Open { call, .. } => *call,
        Written::Patch(by) | Written::Default(by) => by.value.unwrap_or(by.statement),
    }
}

fn write(
    draft: &mut Draft<'_, '_>,
    design: &Design,
    places: &Places<'_>,
    group: Group,
    param: &str,
    value: &str,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let at = place(&group.written);
    let names = |of: &[usize]| {
        let paths = of.iter().take(NAMED).filter_map(|i| design.instances.get(*i));
        let mut names: Vec<String> = paths.map(|i| format!("`{}`", i.path)).collect();
        if of.len() > NAMED {
            names.push(format!("{} more", of.len() - NAMED));
        }
        names.join(", ")
    };
    let first = |of: &[usize]| {
        let first = of.first().and_then(|i| design.instances.get(*i));
        first.map_or_else(String::new, |i| i.path.to_string())
    };
    let left = |code, why: String| {
        let message = format!("`{param}` of {} {why}; it stays as it is", names(&group.chosen));
        Diagnostic::info(code, at, message).with_path(first(&group.chosen))
    };
    match &group.written {
        Written::Default(by) => {
            let why = format!("comes from the `default` in `{}`", by.scope);
            let hint = "change the `default`, or state the value at the part";
            draft.notes.push(left(codes::FROM_DEFAULT, why).with_hint(hint));
            return Ok(());
        }
        Written::Computed(_) => {
            let why = format!("is made from other values (`{}`)", inline(view.slice(at)));
            draft.notes.push(left(codes::COMPUTED, why));
            return Ok(());
        }
        Written::Argument(_) | Written::Patch(_) | Written::Open { .. } => {}
    }
    let Some(file) = view.file_of(at.file).filter(|f| view.is_writable(*f)) else {
        let why = "is written outside of the project".to_owned();
        draft.notes.push(left(codes::READ_ONLY, why));
        return Ok(());
    };
    // Some elements of a collection: the statement speaks about all of them, so the chosen ones get an `override`.
    if !matches!(group.written, Written::Patch(_)) && !group.others.is_empty() {
        let mut elements = BTreeSet::new();
        for at in &group.chosen {
            if let Some((module, child)) = places.stated_in(*at)
                && let name = child.path.to_string()
                && base_name(&name) != name
            {
                elements.insert((module, name));
            }
        }
        if !elements.is_empty() {
            for (module, name) in elements {
                let scope = view.scope(module).ok_or_else(|| unknown(&name, "instance"))?;
                set_override(draft, &scope, &name, &[(param, value.to_owned())])?;
            }
            return Ok(());
        }
    }
    let is_same = match &group.written {
        Written::Open { last: Some(last), .. } => {
            draft.insert(file, last.end, format!(", {param}: {value}"));
            false
        }
        Written::Open { call, last: None } => {
            draft.insert(file, call.end.saturating_sub(1), format!("{param}: {value}"));
            false
        }
        _ if canonical(view.slice(at)) == canonical(value) => true,
        _ => {
            draft.replace(file, at, value);
            false
        }
    };
    if !is_same && !group.others.is_empty() {
        let message = format!(
            "{} {} `{param}` from the same place as {}",
            names(&group.others),
            if group.others.len() == 1 { "has" } else { "have" },
            names(&group.chosen),
        );
        let note = Diagnostic::info(codes::ALSO_CHANGED, at, message).with_path(first(&group.others));
        draft.notes.push(note);
    }
    Ok(())
}

/// A text of several lines in one.
fn inline(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
