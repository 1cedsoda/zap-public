//! Signal harnesses: which bundles are one, and with them their members of one name.

use std::collections::BTreeMap;

use crate::altium::connect::Union;

/// Something a bundle goes through.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum BundleKey {
    Connector(usize, usize),
    /// An entry of a connector that carries a bundle of its own.
    Nested(usize, usize, usize),
    Line(usize, usize),
    PortOf(usize, String),
    Entry(usize, usize, usize),
    AnyPort(String),
}

#[derive(Debug, Default)]
pub(super) struct Bundles {
    all: Union<BundleKey>,
    /// (bundle, member, the bundle that member is).
    nested: Vec<(usize, String, usize)>,
    /// The labels on harness lines.
    names: Vec<(usize, String)>,
}

impl Bundles {
    pub(super) fn add(&mut self, key: BundleKey) {
        self.all.id(key);
    }

    pub(super) fn join(&mut self, a: BundleKey, b: BundleKey) {
        self.all.join(a, b);
    }

    pub(super) fn nest(&mut self, outer: BundleKey, member: String, inner: BundleKey) {
        let (outer, inner) = (self.all.id(outer), self.all.id(inner));
        self.nested.push((outer, member, inner));
    }

    pub(super) fn name(&mut self, key: BundleKey, name: &str) {
        let id = self.all.id(key);
        self.names.push((id, name.to_owned()));
    }

    pub(super) fn root(&mut self, key: BundleKey) -> usize {
        let id = self.all.id(key);
        self.all.root(id)
    }

    /// Whether a member of the bundle is one itself.
    pub(super) fn has_inner(&mut self, bundle: usize) -> bool {
        let outer: Vec<usize> = self.nested.iter().map(|(outer, _, _)| *outer).collect();
        outer.into_iter().any(|outer| self.all.root(outer) == bundle)
    }

    /// Where bundles are one, their members of one name are one, at any depth.
    pub(super) fn settle(&mut self) {
        loop {
            let mut changed = false;
            let mut first: BTreeMap<(usize, &str), usize> = BTreeMap::new();
            for (outer, member, inner) in &self.nested {
                let outer = self.all.root(*outer);
                let known = *first.entry((outer, member)).or_insert(*inner);
                changed |= self.all.join_ids(known, *inner);
            }
            if !changed {
                break;
            }
        }
    }

    /// The label of a bundle, the first in order where it has several.
    pub(super) fn name_of(&mut self, key: BundleKey) -> Option<String> {
        let wanted = self.root(key);
        let names = self.names.clone();
        names
            .into_iter()
            .filter(|(id, _)| self.all.root(*id) == wanted)
            .map(|(_, name)| name)
            .min()
    }
}
