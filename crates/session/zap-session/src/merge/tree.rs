//! The merge of three outlines and the difference of two.

use std::collections::{BTreeMap, BTreeSet};

use super::judge::Judge;
use super::outline::{Node, Shape};
use super::{Change, Conflict, Prefer};

/// A part with the text its range is in.
#[derive(Clone, Copy)]
pub(super) struct Part<'a> {
    pub source: &'a str,
    pub node: &'a Node,
}

impl<'a> Part<'a> {
    fn text(self) -> &'a str {
        self.node.text(self.source)
    }

    /// The space before the part when it starts its line.
    fn indent(self) -> &'a str {
        let before = self.source.get(..self.node.range.start).unwrap_or("");
        let line = before.rsplit('\n').next().unwrap_or("");
        if line.trim().is_empty() { line } else { "" }
    }
}

/// The keyed parts of one list in one version, and the text around them.
struct List<'a> {
    source: &'a str,
    range: std::ops::Range<usize>,
    parts: Vec<(String, &'a Node)>,
    /// Where each key stands; made by [`separate`], which has the last word on the keys.
    index: BTreeMap<String, usize>,
}

impl<'a> List<'a> {
    /// `None` stands for a version without the list: it has no parts.
    fn new(part: Option<Part<'a>>) -> List<'a> {
        List {
            source: part.map_or("", |p| p.source),
            range: part.map_or(0..0, |p| p.node.range.clone()),
            parts: part
                .and_then(|p| p.node.parts.as_ref())
                .into_iter()
                .flatten()
                .map(|n| (n.key.clone(), n))
                .collect(),
            index: BTreeMap::new(),
        }
    }

    fn position(&self, key: &str) -> Option<usize> {
        self.index.get(key).copied()
    }

    fn get(&self, key: &str) -> Option<Part<'a>> {
        let (_, node) = self.parts.get(self.position(key)?)?;
        Some(Part {
            source: self.source,
            node,
        })
    }

    /// The text before part `i`; with `i` past the last part, the text after it.
    fn gap(&self, i: usize) -> &'a str {
        let start = match i.checked_sub(1).and_then(|i| self.parts.get(i)) {
            Some((_, n)) => n.range.end,
            None => self.range.start,
        };
        let end = self.parts.get(i).map_or(self.range.end, |(_, n)| n.range.start);
        self.source.get(start..end).unwrap_or("")
    }

    /// The gap between two parts that stand next to each other here (`None`: the edge of the list).
    fn between(&self, before: Option<&str>, after: Option<&str>) -> Option<&'a str> {
        let i = match before {
            Some(key) => self.position(key)? + 1,
            None => 0,
        };
        let next = self.parts.get(i).map(|(k, _)| k.as_str());
        (next == after).then(|| self.gap(i))
    }
}

/// Gives every part a key of its own and indexes the lists by them.
fn separate(lists: &mut [List<'_>]) {
    distinguish(lists);
    for list in lists {
        let keys = list.parts.iter().enumerate();
        list.index = keys.map(|(i, (key, _))| (key.clone(), i)).collect();
    }
}
/// Gives parts that share a key keys of their own: by position where every version has as many of them, else by
/// content (then a changed one counts as one gone and one new).
fn distinguish(lists: &mut [List<'_>]) {
    let mut shared: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, list) in lists.iter().enumerate() {
        for (key, _) in &list.parts {
            shared.entry(key.clone()).or_insert_with(|| vec![0; lists.len()])[i] += 1;
        }
    }
    shared.retain(|_, counts| counts.iter().any(|n| *n > 1));
    if shared.is_empty() {
        return;
    }
    for list in lists {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for (key, node) in &mut list.parts {
            let Some(counts) = shared.get(key) else { continue };
            if counts.windows(2).any(|w| w[0] != w[1]) {
                *key = format!("{key}\u{1}{}", node.canon);
            }
            let n = seen.entry(key.clone()).or_default();
            *n += 1;
            if *n > 1 {
                *key = format!("{key}\u{1}{n}");
            }
        }
    }
}

pub(super) struct Merger<'j, 'c> {
    judge: &'j mut Judge<'c>,
    statements: Vec<String>,
    properties: Vec<String>,
}
impl<'j, 'c> Merger<'j, 'c> {
    pub fn new(judge: &'j mut Judge<'c>) -> Merger<'j, 'c> {
        Merger {
            judge,
            statements: Vec::new(),
            properties: Vec::new(),
        }
    }

    /// The merged text of one part; `base` is `None` when both sides added it. The result is `None` when the part was
    /// chosen to go, or the base's is wanted and there is none.
    pub fn part(&mut self, base: Option<Part<'_>>, ours: Part<'_>, theirs: Part<'_>) -> Option<String> {
        let (o, t) = (ours.text(), theirs.text());
        if o == t {
            return Some(o.to_owned());
        }
        if let Some(base) = base {
            let b = base.text();
            if o == b {
                return Some(t.to_owned());
            }
            if t == b {
                return Some(o.to_owned());
            }
        }
        // Both sides added it differently: half of it would be no part of the base.
        let added = self.judge.prefer == Prefer::Base && base.is_none() && !ours.node.key.is_empty();
        // One side changed the layout only: the other side's text, for a list with the layout merged too.
        let whole = !added && base.is_none_or(|b| b.node.parts.is_some());
        if whole && ours.node.parts.is_some() && theirs.node.parts.is_some() {
            return Some(self.list(base, ours, theirs));
        }
        if ours.node.canon == theirs.node.canon || base.is_some_and(|b| b.node.canon == theirs.node.canon) {
            return Some(o.to_owned());
        }
        if base.is_some_and(|b| b.node.canon == ours.node.canon) {
            return Some(t.to_owned());
        }
        self.clash(base.map(Part::text), Some(o), Some(t), ours.indent())
    }

    /// The text that stands of a conflict.
    fn clash(
        &mut self,
        base: Option<&str>,
        ours: Option<&str>,
        theirs: Option<&str>,
        indent: &str,
    ) -> Option<String> {
        let conflict = Conflict {
            file: String::new(),
            path: self.statements.join("."),
            property: self.properties.join("."),
            base: base.map(str::to_owned),
            ours: ours.map(str::to_owned),
            theirs: theirs.map(str::to_owned),
        };
        self.judge.settle(conflict, indent)
    }

    /// Goes into `node`; the result is for [`Merger::leave`].
    fn enter(&mut self, node: &Node) -> Vec<String> {
        let outer = self.properties.clone();
        push(&mut self.statements, &mut self.properties, node);
        outer
    }

    fn leave(&mut self, node: &Node, outer: Vec<String>) {
        if node.is_statement() {
            self.statements.pop();
        }
        self.properties = outer;
    }

    fn list(&mut self, base: Option<Part<'_>>, ours: Part<'_>, theirs: Part<'_>) -> String {
        let mut lists = [List::new(base), List::new(Some(ours)), List::new(Some(theirs))];
        if base.is_none() {
            // Nothing to count against: what both have is compared, the rest is new.
            separate(&mut lists[1..]);
        } else {
            separate(&mut lists);
        }
        let [b, o, t] = &lists;
        let mut merged: BTreeMap<&str, String> = BTreeMap::new();
        let keys: BTreeSet<&str> = o.parts.iter().chain(&t.parts).map(|(k, _)| k.as_str()).collect();
        // In the order of the text, for conflicts in the order of the text.
        for key in ordered(b, o, t, &keys) {
            let part = match (b.get(key), o.get(key), t.get(key)) {
                (None, Some(o), Some(t)) if self.judge.by_statement && differ(o.node, t.node) => {
                    let outer = self.enter(o.node);
                    let text = self.clash(None, Some(o.text()), Some(t.text()), o.indent());
                    self.leave(o.node, outer);
                    text
                }
                (b, Some(o), Some(t)) => {
                    let outer = self.enter(o.node);
                    let text = self.part(b, o, t);
                    self.leave(o.node, outer);
                    text
                }
                (None, Some(new), None) | (None, None, Some(new)) => Some(new.text().to_owned()),
                (Some(old), Some(kept), None) => self.removed(old, kept, true),
                (Some(old), None, Some(kept)) => self.removed(old, kept, false),
                (_, None, None) => None,
            };
            if let Some(part) = part {
                merged.insert(key, part);
            }
        }
        let present: BTreeSet<&str> = merged.keys().copied().collect();
        let order = ordered(b, o, t, &present);
        assemble(b, o, t, &order, &merged)
    }

    /// A part one side removed: gone, unless the other side changed it.
    fn removed(&mut self, old: Part<'_>, kept: Part<'_>, kept_is_ours: bool) -> Option<String> {
        if old.node.canon == kept.node.canon {
            return None;
        }
        let outer = self.enter(kept.node);
        let text = kept.text();
        let (ours, theirs) = if kept_is_ours {
            (Some(text), None)
        } else {
            (None, Some(text))
        };
        let stands = self.clash(Some(old.text()), ours, theirs, kept.indent());
        self.leave(kept.node, outer);
        stands
    }
}

/// Whether two statements of one name say different things. What is in a declaration with a body is compared by itself.
fn differ(a: &Node, b: &Node) -> bool {
    a.is_statement() && a.shape != Shape::Container && a.canon != b.canon
}

fn push(statements: &mut Vec<String>, properties: &mut Vec<String>, node: &Node) {
    if node.is_statement() {
        // A body is no property of the statements in it.
        properties.clear();
        statements.push(node.name.clone());
    } else {
        properties.push(node.name.clone());
    }
}

/// `keys` in the merged order: the side that changed the order of the common parts decides it (ours, when both did),
/// and what only the other side has comes after the part it follows there.
fn ordered<'a>(b: &List<'a>, o: &'a List<'a>, t: &'a List<'a>, keys: &BTreeSet<&str>) -> Vec<&'a str> {
    let common = |list: &List<'_>| -> Vec<String> {
        list.parts
            .iter()
            .map(|(k, _)| k)
            .filter(|k| [b, o, t].iter().all(|l| l.position(k).is_some()))
            .cloned()
            .collect()
    };
    let (spine, other, ours_first) = if common(o) == common(b) {
        (t, o, true)
    } else {
        (o, t, false)
    };
    let mut out: Vec<&'a str> = spine
        .parts
        .iter()
        .map(|(k, _)| k.as_str())
        .filter(|k| keys.contains(k))
        .collect();
    let mut previous: Option<&str> = None;
    for (key, node) in &other.parts {
        if !keys.contains(key.as_str()) {
            continue;
        }
        if spine.position(key).is_none() {
            let mut at = previous
                .and_then(|p| out.iter().position(|k| *k == p))
                .map_or(0, |i| i + 1);
            // Behind the comment on the line of the part before, and, where both sides added something, ours first.
            while node.shape != Shape::Comment || !key.contains("\u{1}//") {
                let Some(next) = out.get(at) else { break };
                let trails = next.contains("\u{1}//");
                let theirs = !ours_first && b.position(next).is_none() && other.position(next).is_none();
                if !trails && !theirs {
                    break;
                }
                at += 1;
            }
            out.insert(at.min(out.len()), key);
        }
        previous = Some(key);
    }
    out
}

fn assemble(
    b: &List<'_>,
    o: &List<'_>,
    t: &List<'_>,
    order: &[&str],
    merged: &BTreeMap<&str, String>,
) -> String {
    let mut out = String::new();
    let mut previous: Option<&str> = None;
    // Where the last part that is no comment ends: a comma goes there, not behind the comment.
    let mut code_end = 0;
    let is_comment = |key: &str| {
        let part = o.get(key).or_else(|| t.get(key));
        part.is_some_and(|p| p.node.shape == Shape::Comment)
    };
    for next in order.iter().copied().map(Some).chain([None]) {
        let mut gap = gap(b, o, t, previous, next);
        let after_comment = previous.is_some_and(is_comment);
        if after_comment {
            let rest = gap.trim_start_matches([' ', '\t']);
            if let Some(rest) = rest.strip_prefix(',') {
                if !out[code_end..].trim_start().starts_with(',') {
                    out.insert(code_end, ',');
                }
                gap = rest.to_owned();
            }
            if !gap.contains('\n') {
                gap.insert(0, '\n');
            }
        }
        out.push_str(&gap);
        if let Some(text) = next.and_then(|n| merged.get(n)) {
            out.push_str(text);
            if !next.is_some_and(is_comment) {
                code_end = out.len();
            }
        }
        previous = next;
    }
    out
}

/// The text between two parts of the merged list, taken from where they stand next to each other.
fn gap(b: &List<'_>, o: &List<'_>, t: &List<'_>, before: Option<&str>, after: Option<&str>) -> String {
    match (o.between(before, after), t.between(before, after)) {
        (Some(ours), Some(theirs)) => {
            if b.between(before, after) == Some(ours) {
                theirs
            } else {
                ours
            }
        }
        (Some(gap), None) | (None, Some(gap)) => gap,
        (None, None) => {
            // The brackets of a version that has something between them.
            let list = if o.parts.is_empty() { t } else { o };
            if before.is_none() && after.is_some() {
                return list.gap(0).to_owned();
            }
            if before.is_none() {
                return format!("{}{}", list.gap(0).trim_end(), list.gap(list.parts.len()));
            }
            // Neighbours in neither version: the gap the later one has where it comes from, else the earlier one's.
            let around = |list: &List<'_>| -> Option<String> {
                match after {
                    Some(key) => list
                        .position(key)
                        .filter(|i| *i > 0)
                        .map(|i| list.gap(i).to_owned()),
                    None => (!list.parts.is_empty()).then(|| list.gap(list.parts.len()).to_owned()),
                }
            };
            let behind = |list: &List<'_>| -> Option<String> {
                let i = list.position(before?)?;
                (i + 1 < list.parts.len()).then(|| list.gap(i + 1).to_owned())
            };
            return around(o)
                .or_else(|| around(t))
                .or_else(|| behind(o))
                .or_else(|| behind(t))
                .unwrap_or_else(|| if o.range.start == 0 { "\n" } else { ", " }.to_owned());
        }
    }
    .to_owned()
}

/// The parts that differ between two versions of a part, deepest first cause.
pub(super) fn changes(before: Part<'_>, after: Part<'_>) -> Vec<Change> {
    let mut out = Vec::new();
    compare(before, after, &mut Vec::new(), &mut Vec::new(), &mut out);
    out
}

fn compare(
    before: Part<'_>,
    after: Part<'_>,
    statements: &mut Vec<String>,
    properties: &mut Vec<String>,
    out: &mut Vec<Change>,
) {
    if before.node.canon == after.node.canon {
        return;
    }
    let change = |statements: &[String], properties: &[String], a: Option<&str>, b: Option<&str>| Change {
        file: String::new(),
        path: statements.join("."),
        property: properties.join("."),
        before: a.map(str::to_owned),
        after: b.map(str::to_owned),
    };
    if before.node.parts.is_none() || after.node.parts.is_none() {
        out.push(change(
            statements,
            properties,
            Some(before.text()),
            Some(after.text()),
        ));
        return;
    }
    let mut lists = [List::new(Some(before)), List::new(Some(after))];
    separate(&mut lists);
    let [a, b] = &lists;
    let found = out.len();
    let keys: BTreeSet<&str> = a.parts.iter().chain(&b.parts).map(|(k, _)| k.as_str()).collect();
    for key in ordered(a, b, a, &keys) {
        let (x, y) = (a.get(key), b.get(key));
        let Some(node) = x.or(y).map(|p| p.node) else {
            continue;
        };
        let outer = properties.clone();
        push(statements, properties, node);
        match (x, y) {
            (Some(x), Some(y)) => compare(x, y, statements, properties, out),
            _ => out.push(change(
                statements,
                properties,
                x.map(Part::text),
                y.map(Part::text),
            )),
        }
        if node.is_statement() {
            statements.pop();
        }
        *properties = outer;
    }
    if out.len() == found {
        // Only the order differs.
        let mut properties = properties.clone();
        properties.push("order".to_owned());
        out.push(change(statements, &properties, None, None));
    }
}
