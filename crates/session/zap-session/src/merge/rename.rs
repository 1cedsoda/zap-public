//! Renames in a merge: what one side renamed is renamed in the base and in the other side before they are compared, so
//! that edits of the renamed object, and new references to it, follow it.

use std::collections::{BTreeMap, BTreeSet};

use zap_syntax::rowan::{self, NodeOrToken};

use super::outline::{Grammar, Key, Node, Role, Shape};

/// A name one side changed. Within `scope` (a component) or, at the top level, everywhere.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rename {
    pub scope: Option<String>,
    pub old: String,
    pub new: String,
}

impl Rename {
    /// Adds the renames `next`, which came after those in `so_far`: each stays one from the name an object had at first,
    /// in a scope by its first name, to the one it has last.
    pub fn follow(so_far: &mut Vec<Rename>, next: &[Rename]) {
        let before = so_far.clone();
        for rename in next {
            let first = |scope: &String| {
                let renamed = before.iter().find(|r| r.scope.is_none() && r.new == *scope);
                renamed.map_or_else(|| scope.clone(), |r| r.old.clone())
            };
            let scope = rename.scope.as_ref().map(first);
            // Against what was there before `next`: two names may have been swapped in it.
            let earlier = before
                .iter()
                .position(|r| r.scope == scope && r.new == rename.old);
            match earlier.and_then(|i| so_far.get_mut(i)) {
                Some(earlier) => earlier.new.clone_from(&rename.new),
                None => so_far.push(Rename {
                    scope,
                    old: rename.old.clone(),
                    new: rename.new.clone(),
                }),
            }
        }
        so_far.retain(|r| r.old != r.new);
    }
}
/// The renames between two versions of a file. A name counts as renamed when a new `moved` says so, or when the only
/// difference between a declaration that is gone and one that is new is its name.
pub fn renames(base: &Node, side: &Node) -> Vec<Rename> {
    let mut out = Vec::new();
    scan(None, base, side, &mut out);
    out.sort();
    out
}

fn body(node: &Node) -> &[Node] {
    let parts = node.parts.as_deref().unwrap_or(&[]);
    if node.key.is_empty() {
        return parts;
    }
    parts
        .iter()
        .find(|p| p.key == "body")
        .and_then(|b| b.parts.as_deref())
        .unwrap_or(&[])
}

fn scan(scope: Option<&str>, base: &Node, side: &Node, out: &mut Vec<Rename>) {
    let (b, s) = (body(base), body(side));
    let named = |n: &&Node| matches!(n.shape, Shape::Declaration | Shape::Container);
    fn keys(nodes: &[Node]) -> BTreeSet<&str> {
        nodes.iter().map(|n| n.key.as_str()).collect()
    }
    let (in_base, in_side) = (keys(b), keys(s));
    let gone: Vec<&Node> = b
        .iter()
        .filter(named)
        .filter(|n| !in_side.contains(n.key.as_str()))
        .collect();
    let new: Vec<(&Node, String)> = s
        .iter()
        .filter(named)
        .filter(|n| !in_base.contains(n.key.as_str()))
        .map(|n| (n, mask(n)))
        .collect();
    let mut taken = vec![false; new.len()];
    let told: Vec<(&str, &str)> = s
        .iter()
        .filter(|n| n.shape == Shape::Moved && !in_base.contains(n.key.as_str()))
        .filter_map(|n| match n.canon.split(' ').collect::<Vec<_>>().as_slice() {
            [_, old, "->", new] => Some((*old, *new)),
            _ => None,
        })
        .collect();
    for old in gone {
        let masked = mask(old);
        let mut same = new
            .iter()
            .enumerate()
            .filter(|(i, (n, _))| !taken[*i] && n.shape == old.shape)
            .filter(|(_, (n, mask))| {
                *mask == masked || told.iter().any(|(a, b)| *a == old.name && *b == n.name)
            });
        if let (Some((i, (found, _))), None) = (same.next(), same.next()) {
            out.push(Rename {
                scope: scope.map(str::to_owned),
                old: old.name.clone(),
                new: found.name.clone(),
            });
            taken[i] = true;
        }
    }
    for part in b.iter().filter(|n| n.shape == Shape::Container) {
        if let Some(other) = s.iter().find(|m| m.key == part.key) {
            scan(Some(&part.name), part, other, out);
        }
    }
}

/// The declaration with its own name blanked.
fn mask(node: &Node) -> String {
    node.canon
        .split(' ')
        .map(|word| if word == node.name { "\u{1}" } else { word })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` with `renames` applied to every reference. `root` is the component the statements outside every block of a
/// layout or schematic file belong to.
pub fn apply<G: Grammar>(text: &str, renames: &[Rename], root: Option<&str>) -> String {
    if renames.is_empty() {
        return text.to_owned();
    }
    let mut by_name: BTreeMap<&str, Vec<&Rename>> = BTreeMap::new();
    for rename in renames {
        by_name.entry(&rename.old).or_default().push(rename);
    }
    let (tree, _) = G::parse(text);
    let mut out = String::with_capacity(text.len());
    let mut before = Role::Space;
    for token in tree.descendants_with_tokens().filter_map(NodeOrToken::into_token) {
        let role = G::role(token.kind());
        let candidates = by_name
            .get(token.text())
            .filter(|_| role == Role::Word && before != Role::Access);
        let new = candidates.and_then(|candidates| {
            if labels::<G>(&token) {
                return None;
            }
            let scopes = scopes::<G>(&token)?;
            candidates
                .iter()
                .find(|r| match &r.scope {
                    None => true,
                    Some(scope) if scopes.is_empty() => root == Some(scope),
                    Some(scope) => scopes.contains(scope),
                })
                .map(|r| r.new.as_str())
        });
        out.push_str(new.unwrap_or(token.text()));
        if !matches!(role, Role::Space | Role::Comment) {
            before = role;
        }
    }
    out
}

/// Whether `token` is the name of an argument or a field (`a` in `R(a: x)`), which belongs to what is called.
fn labels<G: Grammar>(token: &rowan::SyntaxToken<G::Tree>) -> bool {
    let Some(parent) = token.parent().filter(|p| G::role(p.kind()) == Role::Item) else {
        return false;
    };
    parent
        .children_with_tokens()
        .filter(|c| !matches!(G::role(c.kind()), Role::Space | Role::Comment))
        .take(2)
        .last()
        .is_some_and(|c| matches!(G::role(c.kind()), Role::Colon))
}

/// The components whose bodies hold `token`, by the names in their headers; `None` inside a `moved`, which tells of
/// names as they were.
fn scopes<G: Grammar>(token: &rowan::SyntaxToken<G::Tree>) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for node in token.parent_ancestors() {
        if G::is_moved(node.kind()) {
            return None;
        }
        if G::role(node.kind()) == Role::Statement(Key::Container) {
            out.extend(
                node.children_with_tokens()
                    .take_while(|c| !matches!(G::role(c.kind()), Role::Body))
                    .filter(|c| !matches!(G::role(c.kind()), Role::List))
                    .flat_map(|c| match c {
                        NodeOrToken::Token(t) => vec![t],
                        NodeOrToken::Node(n) => n
                            .descendants_with_tokens()
                            .filter_map(NodeOrToken::into_token)
                            .collect(),
                    })
                    .filter(|t| G::role(t.kind()) == Role::Word)
                    .map(|t| t.text().to_owned()),
            );
        }
    }
    Some(out)
}

/// [`apply`] of one rename of an object in `scope`, for tests.
#[cfg(test)]
pub(super) fn apply_for_test(text: &str, scope: &str, old: &str, new: &str) -> String {
    let rename = [Rename {
        scope: Some(scope.to_owned()),
        old: old.to_owned(),
        new: new.to_owned(),
    }];
    apply::<super::Zap>(text, &rename, None)
}
