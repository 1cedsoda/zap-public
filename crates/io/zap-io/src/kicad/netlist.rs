//! KiCad netlists (`.net`, format `E`) and the comparison of two connectivities by their partition of
//! pins, independent of net names: what proves an import faithful.

use std::collections::{BTreeMap, BTreeSet};

use crate::kicad::error::KicadError;
use crate::kicad::sexpr;

#[cfg(test)]
mod tests;

/// A pin: (reference, pin number or name).
pub type Node = (String, String);

/// The nets of a `.net` file: every node with its net's name.
pub fn parse(text: &str) -> Result<BTreeMap<Node, String>, KicadError> {
    let root = sexpr::parse(text)?;
    if root.head() != Some("export") {
        return Err(KicadError::format(
            "export".to_owned(),
            root.head().unwrap_or("").to_owned(),
        ));
    }
    let mut out = BTreeMap::new();
    if let Some(nets) = root.child("nets") {
        for net in nets.children("net") {
            let name = net.value("name").unwrap_or("").to_owned();
            for node in net.children("node") {
                if let (Some(r), Some(p)) = (node.value("ref"), node.value("pin")) {
                    out.insert((r.to_owned(), p.to_owned()), name.clone());
                }
            }
        }
    }
    Ok(out)
}

/// The nodes on which two connectivities disagree: among the nodes both know, a node is listed when a
/// net of either side splits into several nets on the other and the node is not in the largest part.
pub fn compare(a: &BTreeMap<Node, String>, b: &BTreeMap<Node, String>) -> BTreeSet<Node> {
    let mut bad = BTreeSet::new();
    one_way(a, b, &mut bad);
    one_way(b, a, &mut bad);
    bad
}

fn one_way(a: &BTreeMap<Node, String>, b: &BTreeMap<Node, String>, bad: &mut BTreeSet<Node>) {
    let mut groups: BTreeMap<&str, BTreeMap<&str, Vec<&Node>>> = BTreeMap::new();
    for (node, net) in a {
        if let Some(other) = b.get(node) {
            groups
                .entry(net)
                .or_default()
                .entry(other)
                .or_default()
                .push(node);
        }
    }
    for parts in groups.values() {
        if parts.len() < 2 {
            continue;
        }
        let largest = parts.values().map(Vec::len).max().unwrap_or(0);
        let mut kept = false;
        for nodes in parts.values() {
            if nodes.len() == largest && !kept {
                kept = true;
                continue;
            }
            bad.extend(nodes.iter().map(|n| (*n).clone()));
        }
    }
}
