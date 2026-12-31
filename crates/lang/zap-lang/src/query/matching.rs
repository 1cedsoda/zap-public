//! What a module says about the ports of its children and about its own names (spec sections 7.3 and 7.4).

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::Severity;

use super::super::program::{DefId, Space};
use super::codes;
use super::fragment::{Bearer, Finding, Fragment, Match, PointRole};
use super::path::Path;
use super::union::Classes;
use super::value::{Loc, PointRef};
use super::world::World;

/// Checks a fragment whose children are in place, and records which of its points are one net. `part`: its ports are
/// the pins of a component.
pub(super) fn check(w: &World<'_>, out: &mut Fragment, part: bool) {
    // Own points first, then those of each child.
    let own = out.points.len();
    let mut offsets = Vec::with_capacity(out.children.len());
    let mut total = own;
    for child in &out.children {
        offsets.push(total);
        total += child.body.points.len();
    }
    let at = |point: PointRef| match point {
        PointRef::Own(i) => i as usize,
        PointRef::Child(c, i) => offsets.get(c as usize).map_or(usize::MAX, |o| o + i as usize),
    };
    let mut nets = Classes::new(total);
    let mut direct = Classes::new(own);
    let mut linked = BTreeSet::new();
    for link in &out.links {
        let (a, b) = (at(link.a), at(link.b));
        if a >= total || b >= total {
            continue;
        }
        nets.join(a, b);
        if a < own && b < own {
            direct.join(a, b);
        }
        linked.extend([link.a, link.b]);
    }
    for (child, offset) in out.children.iter().zip(&offsets) {
        for (i, class) in child.body.classes.iter().enumerate() {
            nets.join(offset + i, offset + *class as usize);
        }
    }
    out.classes = (0..own)
        .map(|i| u32::try_from(nets.find(i)).unwrap_or(u32::MAX))
        .collect();
    // The class of an own point is one of its own points: `join` keeps the least number.
    let mut findings = Vec::new();
    children(w, out, &linked, &mut findings);
    if !out.children.is_empty() {
        merged(out, &mut nets, &mut direct, &mut findings);
    }
    if !part {
        unused(w, out, &mut nets, own, total, &mut findings);
    }
    out.findings.extend(findings);
}

fn children(w: &World<'_>, out: &Fragment, linked: &BTreeSet<PointRef>, findings: &mut Vec<Finding>) {
    let mut nc: BTreeMap<PointRef, Loc> = BTreeMap::new();
    let mut rest: BTreeMap<PointRef, Loc> = BTreeMap::new();
    let mut broken = BTreeSet::new();
    for m in &out.matches {
        match m {
            Match::Nc(point, loc) => {
                nc.insert(*point, *loc);
            }
            Match::Rest(point, loc) => {
                rest.insert(*point, *loc);
            }
            Match::Broken(point) => {
                broken.insert(*point);
            }
        }
    }
    for (point, loc) in &nc {
        if linked.contains(point) {
            let name = out.point(*point).map(|(path, _)| path).unwrap_or_default();
            let message = format!("`{name}` is marked `nc` and connected elsewhere");
            findings.push(Finding::error(codes::CONNECT_NC_CONNECTED, *loc, message));
        }
    }
    // What feeds a part, by the medium of the pin.
    let feeds = |kind: DefId, meaning: DefId| {
        let named = |name| w.beside(kind, Space::Meaning, name) == Some(meaning);
        named("Supply") || named("Return")
    };
    let kind = |of: DefId| w.module(of).map(|m| m.kind.name.as_str());
    let is_panel = kind(out.module) == Some("panel");
    for (c, child) in out.children.iter().enumerate() {
        // The boards of a panel are cut apart: what is open there is open on purpose.
        if is_panel && kind(child.body.module) == Some("board") {
            continue;
        }
        let mut open: Vec<String> = Vec::new();
        let mut hidden: BTreeMap<Loc, Vec<String>> = BTreeMap::new();
        for (i, point) in child.body.points.iter().enumerate() {
            let index = PointRef::Child(
                u32::try_from(c).unwrap_or(u32::MAX),
                u32::try_from(i).unwrap_or(u32::MAX),
            );
            if point.role != PointRole::Port
                || linked.contains(&index)
                || broken.contains(&index)
                || nc.contains_key(&index)
            {
                continue;
            }
            let Some(loc) = rest.get(&index) else {
                if !point.unused {
                    open.push(point.path.to_string());
                }
                continue;
            };
            let on = Bearer::Point(PointRef::Own(u32::try_from(i).unwrap_or(u32::MAX)));
            let stated = child.body.meanings.iter().filter(|m| m.on == on && !m.offer);
            if stated
                .flat_map(|m| w.implied(&m.meaning))
                .any(|m| feeds(point.kind, m.def))
            {
                hidden.entry(*loc).or_default().push(point.path.to_string());
            }
        }
        if !open.is_empty() {
            let message = format!(
                "`{}` leaves {} open: connect it or say `nc`",
                child.path,
                open.join(", ")
            );
            // What a transform made is checked on its output (spec 7.4).
            let (code, loc) = match child.made {
                Some(loc) => (codes::TRANSFORM_UNMATCHED, loc),
                None => (codes::CONNECT_UNMATCHED, child.loc),
            };
            findings.push(Finding::error(code, loc, message));
        }
        for (loc, names) in hidden {
            let message = format!(
                "`_: nc` leaves the supply pin {} of `{}` open",
                names.join(", "),
                child.path
            );
            findings.push(
                Finding::error(codes::CONNECT_REST_HIDES, loc, message).with_severity(Severity::Warning),
            );
        }
    }
}

/// Names of one module that became one net without a statement that joins them.
fn merged(out: &Fragment, nets: &mut Classes, direct: &mut Classes, findings: &mut Vec<Finding>) {
    let mut groups: BTreeMap<usize, BTreeMap<usize, (Path, Loc)>> = BTreeMap::new();
    for (i, point) in out.points.iter().enumerate() {
        if !point.role.is_named() {
            continue;
        }
        let group = groups.entry(nets.find(i)).or_default();
        let here = (point.path.clone(), point.loc);
        let first = group.entry(direct.find(i)).or_insert_with(|| here.clone());
        if here.0 < first.0 {
            *first = here;
        }
    }
    for group in groups.into_values().filter(|g| g.len() > 1) {
        let mut names: Vec<(Path, Loc)> = group.into_values().collect();
        names.sort();
        let Some(((first, first_loc), rest)) = names.split_first() else {
            continue;
        };
        for (path, loc) in rest {
            let message = format!("`{path}` and `{first}` are one net, but no statement joins them");
            findings.push(
                Finding::error(codes::NET_MERGED, *loc, message)
                    .with_severity(Severity::Warning)
                    .with_label(*first_loc, "the other name")
                    .with_hint(format!("write `connect {first}, {path}` if this is meant")),
            );
        }
    }
}

/// Ports of the module that reach neither a pin nor a conductor inside.
fn unused(
    w: &World<'_>,
    out: &Fragment,
    nets: &mut Classes,
    own: usize,
    total: usize,
    findings: &mut Vec<Finding>,
) {
    let mut reached: BTreeSet<usize> = (own..total).map(|i| nets.find(i)).collect();
    // A conductor goes on where the pins of a part would be.
    for end in super::conductor::ends_of(w, &out.facts) {
        if let PointRef::Own(i) = end {
            reached.insert(nets.find(i as usize));
        }
    }
    let broken: BTreeSet<PointRef> = out
        .matches
        .iter()
        .filter_map(|m| match m {
            Match::Broken(p) => Some(*p),
            _ => None,
        })
        .collect();
    // One finding per declaration, unless some part of the port is used.
    let mut ports: BTreeMap<Loc, (Path, bool)> = BTreeMap::new();
    for (i, point) in out
        .points
        .iter()
        .enumerate()
        .filter(|(_, p)| p.role == PointRole::Port)
    {
        let used = point.unused
            || reached.contains(&nets.find(i))
            || broken.contains(&PointRef::Own(u32::try_from(i).unwrap_or(u32::MAX)));
        let port = ports
            .entry(point.loc)
            .or_insert_with(|| (point.path.clone(), false));
        port.1 |= used;
    }
    for (loc, (path, _)) in ports.into_iter().filter(|(_, (_, used))| !used) {
        let message = format!(
            "the port `{path}` reaches neither a pin nor a conductor inside; write `= nc` if that is meant"
        );
        findings.push(Finding::error(codes::CONNECT_PORT_UNUSED, loc, message));
    }
}
