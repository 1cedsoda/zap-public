use core::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use zap_base::diag::{Diagnostic, Span};

use crate::codes::{NAMED_NETS_CONNECTED, NC_CONNECTED, UNCONNECTED_PIN};
use crate::fast::FastMap;
use crate::{Design, Link, Node, NodeKind, Path, Segment, Sym};

#[cfg(test)]
mod tests;

/// One derived net: the leaf nets it joins, the pins among them and its derived name ([`net_name`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Net {
    /// `name_path` as text.
    pub name: String,
    /// The candidate that gives the name ([`net_name`]).
    pub name_path: Path,
    /// `name_path` when it is a declared net, a port of a hierarchical instance or an interface member
    /// rather than a pin; `None` when a pin names the net.
    pub named_by: Option<Path>,
    /// Every leaf net joined, in path order.
    pub members: Vec<Path>,
    /// The physical pins among the members, in path order.
    pub pins: Vec<Path>,
}

/// The nets of a design that join at least one pin, in path order of their names, and the findings
/// about connectivity.
#[derive(Clone, Debug, PartialEq)]
pub struct Netlist {
    nets: Vec<Net>,
    /// Each member and each name to the index of its net.
    by_member: FastMap<Path, usize>,
    by_name: BTreeMap<String, usize>,
    diagnostics: Vec<Diagnostic>,
}

impl Netlist {
    fn new(nets: Vec<Net>, diagnostics: Vec<Diagnostic>) -> Netlist {
        let mut by_member = FastMap::default();
        let mut by_name = BTreeMap::new();
        for (i, net) in nets.iter().enumerate() {
            by_name.insert(net.name.clone(), i);
            for member in &net.members {
                by_member.insert(member.clone(), i);
            }
        }
        Netlist {
            nets,
            by_member,
            by_name,
            diagnostics,
        }
    }
    pub fn nets(&self) -> &[Net] {
        &self.nets
    }
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
    /// The net that joins the leaf net or pin at `path`.
    pub fn net_of(&self, path: &Path) -> Option<&Net> {
        self.by_member.get(path).and_then(|&i| self.nets.get(i))
    }
    pub fn net(&self, name: &str) -> Option<&Net> {
        self.by_name.get(name).and_then(|&i| self.nets.get(i))
    }

    /// Where [`Netlist::net_of`] is in [`Netlist::nets`]: for tables beside the nets.
    pub fn index_of(&self, path: &Path) -> Option<usize> {
        self.by_member.get(path).copied()
    }
    /// Where [`Netlist::net`] is in [`Netlist::nets`].
    pub fn index_named(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }
    /// One net per line, `name: pin, pin`, lines in path order of the names and pins in path order (the
    /// netlist reference format, spec section 16).
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for net in &self.nets {
            out.push_str(&net.name);
            out.push(':');
            for (i, pin) in net.pins.iter().enumerate() {
                out.push_str(if i == 0 { " " } else { ", " });
                let _ = write!(out, "{pin}");
            }
            out.push('\n');
        }
        out
    }
}

/// Union-find over indices. The smaller index becomes the root, so the result does not depend on the order
/// of the unions.
struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(len: usize) -> UnionFind {
        UnionFind {
            parent: (0..len).collect(),
        }
    }
    fn find(&mut self, mut i: usize) -> usize {
        let mut root = i;
        while self.parent[root] != root {
            root = self.parent[root];
        }
        while self.parent[i] != root {
            let next = self.parent[i];
            self.parent[i] = root;
            i = next;
        }
        root
    }
    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            self.parent[hi] = lo;
        }
    }
}

/// The level of a scope (spec section 7.3): the number of instances from the root to it. The root is
/// level 0; an instance, also an element of an instance collection, adds one.
pub fn scope_level(scope: &Path) -> usize {
    scope.name_depth()
}

/// The name of a net (spec section 7.4). The candidates are all named net points of the
/// net — pins, ports of every instance including the root's, `net` declarations and members of
/// interface values, aliases too — each given with the scope that declares it. The name is the candidate
/// in the scope of the lowest [`scope_level`]; among equals the first in `path_order`, the path order of
/// section 16.1 (`|a, b| a.cmp(b)` where no collection is keyed by an enum). `None` only without
/// candidates.
pub fn net_name<'a, 's>(
    candidates: impl IntoIterator<Item = (&'a Path, &'s Path)>,
    path_order: impl Fn(&Path, &Path) -> Ordering,
) -> Option<&'a Path> {
    candidates
        .into_iter()
        .min_by(|(a, scope_a), (b, scope_b)| {
            scope_level(scope_a)
                .cmp(&scope_level(scope_b))
                .then_with(|| path_order(a, b))
        })
        .map(|(path, _)| path)
}

impl Design {
    /// The leaf nets grouped by connection, each group in path order, groups ordered by their first member.
    pub fn net_classes(&self) -> Vec<Vec<Path>> {
        let paths: Vec<&Path> = self.nodes().keys().collect();
        let mut index: FastMap<&Path, usize> = FastMap::default();
        index.reserve(paths.len());
        index.extend(paths.iter().enumerate().map(|(i, p)| (*p, i)));
        let mut uf = UnionFind::new(paths.len());
        for link in self.net_links() {
            if let (Some(&i), Some(&j)) = (index.get(&link.a), index.get(&link.b)) {
                uf.union(i, j);
            }
        }
        // A union keeps the smaller root, so a class's root is its first member: classes come out in the
        // order of their first member.
        let mut slot = vec![usize::MAX; paths.len()];
        let mut classes: Vec<Vec<Path>> = Vec::new();
        for (i, path) in paths.iter().enumerate() {
            let root = uf.find(i);
            if slot[root] == usize::MAX {
                slot[root] = classes.len();
                classes.push(Vec::new());
            }
            classes[slot[root]].push((*path).clone());
        }
        classes
    }

    /// [`net_name`] of the net made of `members` (leaf nets of this design, each with the scope of its
    /// node; paths that are not leaf nets are not candidates).
    pub fn net_name_of<'a>(
        &self,
        members: &'a [Path],
        path_order: impl Fn(&Path, &Path) -> Ordering,
    ) -> Option<&'a Path> {
        net_name(
            members
                .iter()
                .filter_map(|m| self.nodes().get(m).map(|node| (m, &node.scope))),
            path_order,
        )
    }

    /// [`Design::netlist_in`] with plain [`Path`] order, derived once for each state of the design.
    pub fn netlist(&self) -> Arc<Netlist> {
        let derive = || Arc::new(self.netlist_in(&|a: &Path, b: &Path| a.cmp(b)));
        Arc::clone(self.netlist.get_or_init(derive))
    }

    /// Derives the nets that join a pin, names them ([`net_name`]) and reports connectivity findings:
    /// two named nets of one scope joined indirectly, `nc` pins that are connected, and pins connected to
    /// nothing. `path_order` orders names, members and pins (spec section 16.1).
    pub fn netlist_in(&self, path_order: &dyn Fn(&Path, &Path) -> Ordering) -> Netlist {
        let mut nets = Vec::new();
        let mut diagnostics = Vec::new();
        for mut members in self.net_classes() {
            members.sort_by(|a, b| path_order(a, b));
            let nodes: Vec<(&Path, &Node)> = members
                .iter()
                .filter_map(|p| self.nodes().get_key_value(p))
                .collect();
            let pins: Vec<Path> = nodes
                .iter()
                .filter(|(_, n)| n.kind == NodeKind::Pin)
                .map(|(p, _)| (*p).clone())
                .collect();
            let firm: Vec<(&Path, &Node)> = nodes
                .iter()
                .filter(|(_, n)| n.kind != NodeKind::Pin && !n.alias)
                .copied()
                .collect();
            let name = net_name(nodes.iter().map(|(p, n)| (*p, &n.scope)), path_order).map(|p| {
                let pin = nodes.iter().any(|(q, n)| *q == p && n.kind == NodeKind::Pin);
                (p.clone(), pin)
            });

            self.check_named(&firm, &mut diagnostics);
            let exported = nodes
                .iter()
                .any(|(_, n)| n.kind == NodeKind::Port && n.scope.is_root());
            for (path, node) in nodes.iter().filter(|(_, n)| n.kind == NodeKind::Pin) {
                match node.nc {
                    Some(span) if members.len() > 1 => diagnostics.push(
                        Diagnostic::warning(
                            NC_CONNECTED,
                            span,
                            format!("`{path}` is marked `nc` but is connected"),
                        )
                        .with_path(path.to_string())
                        .with_hint("remove the `nc` marker or the connection"),
                    ),
                    None if pins.len() == 1 && !exported => diagnostics.push(
                        Diagnostic::warning(
                            UNCONNECTED_PIN,
                            node.span,
                            format!("pin `{path}` is not connected to any other pin"),
                        )
                        .with_path(path.to_string())
                        .with_hint("connect it, or mark it `nc` if it is unused on purpose"),
                    ),
                    _ => {}
                }
            }

            let lone_nc = pins.len() == 1 && members.len() == 1 && nodes.iter().all(|(_, n)| n.nc.is_some());
            if pins.is_empty() || lone_nc {
                continue;
            }
            let Some((name_path, by_pin)) = name else {
                continue;
            };
            nets.push(Net {
                name: name_path.to_string(),
                named_by: (!by_pin).then(|| name_path.clone()),
                name_path,
                members,
                pins,
            });
        }
        nets.sort_by(|a, b| path_order(&a.name_path, &b.name_path));
        Netlist::new(nets, diagnostics)
    }

    /// Two different named nets of one scope in one net are reported unless one is an alias or the two
    /// are connected to each other directly, which is a deliberate statement rather than a merge.
    fn check_named(&self, firm: &[(&Path, &Node)], diagnostics: &mut Vec<Diagnostic>) {
        let mut by_scope: BTreeMap<&Path, Vec<&Path>> = BTreeMap::new();
        for &(path, node) in firm {
            by_scope.entry(&node.scope).or_default().push(path);
        }
        for (scope, paths) in by_scope {
            let mut pairs = Vec::new();
            for (i, a) in paths.iter().enumerate() {
                for b in &paths[i + 1..] {
                    if !self.directly_linked(a, b) {
                        pairs.push((*a, *b));
                    }
                }
            }
            let Some((a, b)) = pairs.first() else { continue };
            let span = self.nodes().get(*a).map_or(Span::DETACHED, |n| n.span);
            let scope_name = if scope.is_root() {
                "the top component".to_owned()
            } else {
                format!("`{scope}`")
            };
            let mut diagnostic = Diagnostic::warning(
                NAMED_NETS_CONNECTED,
                span,
                format!("the named nets `{a}` and `{b}` of {scope_name} are connected"),
            )
            .with_path(a.to_string());
            for path in &paths {
                if let Some(node) = self.nodes().get(*path) {
                    diagnostic = diagnostic.with_label(node.span, format!("`{path}` is declared here"));
                }
            }
            diagnostics.push(
                diagnostic.with_hint("if both names are meant for one net, declare one of them an alias"),
            );
        }
    }

    fn directly_linked(&self, a: &Path, b: &Path) -> bool {
        self.net_links()
            .contains(&Link::new(a.clone(), b.clone(), Span::DETACHED))
    }

    /// Field pairs that are the same field: unified by connecting interfaces, and same-named fields of leaf
    /// nets that ended up in one net (`vbus.voltage` and `j1.vbus.voltage`). Sorted and without duplicates.
    pub fn field_equalities(&self) -> Vec<Link> {
        let mut out: Vec<Link> = self
            .field_equality_pairs()
            .into_iter()
            .map(|(a, b, span)| Link::new(a.clone(), b.clone(), span))
            .collect();
        // The smallest span of a pair stays, as `insert_link` keeps it.
        out.sort_by(|x, y| x.cmp(y).then(x.span.cmp(&y.span)));
        out.dedup_by(|later, kept| later == kept);
        out
    }

    /// The pairs [`Design::field_equalities`] is made of, unsorted and possibly repeated (a pair can be both
    /// unified and joined by a net), each pair in either order: for callers that sort by their own key.
    pub fn field_equality_pairs(&self) -> Vec<(&Path, &Path, Span)> {
        self.field_equality_pairs_in(&self.net_classes())
    }

    /// [`Design::field_equality_pairs`] with the [`Design::net_classes`] computed already.
    pub fn field_equality_pairs_in(&self, classes: &[Vec<Path>]) -> Vec<(&Path, &Path, Span)> {
        let mut out: Vec<(&Path, &Path, Span)> =
            self.field_links().iter().map(|l| (&l.a, &l.b, l.span)).collect();
        // A net of one leaf joins no fields.
        for class in classes.iter().filter(|c| c.len() > 1) {
            let mut first: BTreeMap<&Sym, &Path> = BTreeMap::new();
            for member in class {
                // The fields directly below the member, in path order.
                let depth = member.segments().len() + 1;
                let below = self
                    .fields()
                    .range(member.clone()..)
                    .take_while(|(path, _)| path.starts_with(member))
                    .map(|(path, _)| path)
                    .filter(|path| path.segments().len() == depth);
                for field in below {
                    let Some(Segment::Name(name)) = field.last() else {
                        continue;
                    };
                    match first.get(name) {
                        Some(head) => out.push((*head, field, Span::DETACHED)),
                        None => {
                            first.insert(name, field);
                        }
                    }
                }
            }
        }
        out
    }
}
