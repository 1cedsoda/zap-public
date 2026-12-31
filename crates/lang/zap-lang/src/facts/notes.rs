//! Notes, tasks and waivers (spec section 11.2), and what waivers take away from the findings.

use std::collections::BTreeSet;
use std::sync::Arc;

use zap_base::diag::{Diagnostic, Severity, Span};
use zap_base::world::Date;
use zap_model::Path;

use super::super::query::design;
use super::super::query::facts::Fact;
use super::super::query::fragment::Finding;
use super::super::query::path::Path as LocalPath;
use super::super::query::value::Value;
use super::read::Read;
use super::shape::given;
use super::{Judged, Lowered, codes, model};
use crate::outcome::{Note, Todo, Waiver, WaiverLimit};

/// Codes that say there is no design to judge: no waiver covers them (spec section 11.1).
fn is_final(code: &str) -> bool {
    let area = code.split('.').next().unwrap_or("");
    matches!(
        area,
        "syntax" | "name" | "type" | "elab" | "phase" | "eval" | "wasm"
    ) || code == "field.empty"
}

/// The path of what a fact speaks about.
fn subject(read: &Read<'_, '_>, at: usize, value: &Value) -> Option<Path> {
    if let Some(i) = read.instance(at, value) {
        return Some(read.path_of(i));
    }
    let local = |path: &LocalPath| Some(read.path_of(at).join(&model::path(path)));
    match value.plain() {
        Value::Fact(path, _) | Value::Object(path) => local(path),
        Value::Point(_) => read
            .points(at, value)
            .first()
            .map(|(i, p)| read.point_path(*i, *p)),
        // An interface value is named by the path its members share.
        Value::Bundle(_) => {
            let points = read.points(at, value);
            let first = points.first().map(|(i, p)| read.point_path(*i, *p))?;
            first.parent()
        }
        Value::Some(of) => subject(read, at, of),
        _ => None,
    }
}

fn date(value: Option<&Value>) -> Option<Date> {
    match given(value)? {
        Value::Date(text) => Date::parse(text).ok(),
        _ => None,
    }
}

pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    let text = |fact: &Fact, name: &str| given(fact.value.field(name)).and_then(model::text);
    let path = |at: usize, fact: &Fact| {
        let subject = fact.value.field("at").and_then(|v| subject(read, at, v));
        subject.unwrap_or_else(|| read.path_of(at))
    };
    for (at, fact) in read.facts("design", "Note") {
        out.notes.push(Note {
            path: path(at, fact),
            text: text(fact, "text").unwrap_or_default(),
            span: fact.loc.span(read.w.program),
        });
    }
    for (at, fact) in read.facts("design", "Todo") {
        out.todos.push(Todo {
            path: path(at, fact),
            assignee: text(fact, "who").unwrap_or_default(),
            due: date(fact.value.field("due")),
            text: text(fact, "text").unwrap_or_default(),
            span: fact.loc.span(read.w.program),
        });
    }
}

/// The findings of the design with its waivers applied.
pub(super) fn settle(read: &Read<'_, '_>, out: &mut Lowered, today: Option<Date>) {
    let mut found = design::findings(read.w, Some(read.design));
    found.append(&mut out.findings);
    let mut unused = Vec::new();
    // A patch that a waiver lets through a `sealed let` leaves no finding behind.
    let let_through: BTreeSet<Span> = {
        let used = read.design.instances.iter().flat_map(|i| &i.fragment.used);
        used.map(|loc| loc.span(read.w.program)).collect()
    };
    for (at, fact) in read.facts("design", "Waiver") {
        let field = |name| given(fact.value.field(name));
        let Some(code) = field("code").and_then(model::text) else {
            continue;
        };
        let until = date(field("until"));
        let expired = matches!((until, today), (Some(until), Some(today)) if until < today);
        let paths: Vec<Path> = match field("at") {
            None => vec![read.path_of(at)],
            Some(set) => match subject(read, at, set) {
                Some(path) => vec![path],
                None => {
                    let elements = read.elements(at, set).into_iter();
                    elements
                        .filter_map(|e| Some(model::path(&read.design.path(e)?)))
                        .collect()
                }
            },
        };
        let limit = (field("within").is_some() || field("min").is_some()).then(|| WaiverLimit {
            instance: read.path_of(at),
            within: field("within").and_then(|v| read.zone_shape(at, Some(v))),
            min: read.length(at, field("min")),
        });
        let own = out.waivers.len();
        for path in paths {
            out.waivers.push(Waiver {
                code: code.clone(),
                path,
                reason: field("because").and_then(model::text).unwrap_or_default(),
                until,
                span: fact.loc.span(read.w.program),
                expired,
                limit: limit.clone(),
                suppressed: Vec::new(),
            });
        }
        let own = own..out.waivers.len();
        if expired {
            let message = format!("this waiver of `{code}` has expired; what it covered is reported again");
            let hint = "fix the findings, or state a new `until` with a reason";
            unused.push((
                at,
                fact,
                Finding::error(codes::WAIVE_EXPIRED, fact.loc, message).with_hint(hint),
            ));
            continue;
        }
        // What the checks here find has no place on the board: a limited waiver waits for those that measure.
        if limit.is_none() && !is_final(&code) {
            found.retain(|(path, finding)| {
                if finding.code.as_str() != code {
                    return true;
                }
                let at = model::path(path);
                let mut mine = out.waivers.get_mut(own.clone()).unwrap_or_default().iter_mut();
                let covers = |w: &&mut Waiver| at.starts_with(&w.path) || names(finding, &w.path);
                let Some(waiver) = mine.find(covers) else {
                    return true;
                };
                waiver.suppressed.push(diagnostic(read, path, finding));
                false
            });
        }
        let idle = out
            .waivers
            .get(own)
            .is_some_and(|w| w.iter().all(|w| w.suppressed.is_empty()));
        if idle && !let_through.contains(&fact.loc.span(read.w.program)) {
            let message = format!("this waiver of `{code}` suppresses nothing");
            let hint = "remove it, or check the code and what it is for";
            unused.push((
                at,
                fact,
                Finding::error(codes::WAIVE_UNUSED, fact.loc, message).with_hint(hint),
            ));
        }
    }
    for (at, _, finding) in unused {
        let path = read
            .design
            .instances
            .get(at)
            .map_or_else(LocalPath::root, |i| i.path.clone());
        found.push((path, finding.with_severity(Severity::Warning)));
    }
    out.diagnostics = design::reported(read.w, found);
}

/// The findings of the rules, without those that a waiver takes away as [`settle`] does.
pub(super) fn judged(
    read: &Read<'_, '_>,
    mut found: Vec<(LocalPath, Finding)>,
    waivers: &[Waiver],
) -> Judged {
    let mut used = BTreeSet::new();
    let live = |w: &&Waiver| !w.expired && w.limit.is_none() && !is_final(&w.code);
    let live: Vec<&Waiver> = waivers.iter().filter(live).collect();
    found.retain(|(path, finding)| {
        let of_code = |w: &&&Waiver| w.code == finding.code.as_str();
        let mut mine = live.iter().filter(of_code).peekable();
        if mine.peek().is_none() {
            return true;
        }
        let at = model::path(path);
        let waiver = mine.find(|w| at.starts_with(&w.path) || names(finding, &w.path));
        used.extend(waiver.map(|w| w.span));
        waiver.is_none()
    });
    Judged {
        found: design::reported(read.w, found),
        used: used.into_iter().collect(),
    }
}

/// A finding also belongs to what its message names, and an open `assert` to the part that leaves all of its values open.
fn names(finding: &Finding, path: &Path) -> bool {
    let leaves_open = !finding.open.is_empty()
        && finding
            .open
            .iter()
            .all(|open| model::path(open).starts_with(path));
    !path.is_root() && (leaves_open || finding.message.contains(&format!("`{path}`")))
}

fn diagnostic(read: &Read<'_, '_>, path: &LocalPath, finding: &Finding) -> Diagnostic {
    let mut d = finding.diagnostic(read.w.program);
    d.path = (!path.is_root()).then(|| path.to_string());
    d
}

/// Two facts of one name in one instance.
pub(super) fn repeated(read: &Read<'_, '_>, out: &mut Lowered) {
    let mut seen = Vec::new();
    for (at, instance) in read.design.instances.iter().enumerate() {
        // Instances of one fragment have the same statements.
        if seen.contains(&Arc::as_ptr(&instance.fragment)) {
            continue;
        }
        seen.push(Arc::as_ptr(&instance.fragment));
        for (later, first) in &instance.fragment.repeated {
            let message = "this module states such a fact about the same subject already";
            let finding = Finding::error(codes::FACT_DUPLICATE, *later, message);
            let hint = "keep one of them, or name this one with `let`";
            out.found(
                read,
                at,
                finding.with_label(*first, "the first one").with_hint(hint),
            );
        }
    }
}
