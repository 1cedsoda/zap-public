//! Facts (spec section 8.8): values of `fact` structs, named by the instance that emits them and their site.
//!
//! The store knows no vocabulary. It holds what was stated, finds facts by type, and reports two facts with one name;
//! what facts about one subject mean together is the matter of the packages that declare them.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use super::super::program::DefId;
use super::fragment::Patched;
use super::path::{Key, Path};
use super::value::{Loc, MeaningRef, Struct};

/// The first argument of a call as it names a fact.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Subject {
    /// `place(r_fb, ..)`; the root path is the instance itself.
    Path(Path),
    /// `align([a, b], ..)`.
    List(Arc<[Path]>),
    /// `waive("code", ..)`.
    Text(Arc<str>),
}

/// The call that made a fact, as far as it names it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Site {
    pub function: Arc<str>,
    pub subject: Option<Subject>,
    /// The arguments of `key` parameters by name, as text; without a value for a rest parameter, whose names count.
    pub keys: Vec<(Arc<str>, Option<Arc<str>>)>,
    /// The element of a broadcast that no subject tells apart.
    pub element: Option<Key>,
}

/// What names a fact within its instance and facet.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Identity {
    /// Bound with `let`; with keys where the bound value is a collection.
    Named(Path),
    Site(Arc<Site>),
}

/// A fact of the design.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Fact {
    pub identity: Identity,
    /// The facet of its type: `layout`, or `any`.
    pub facet: Arc<str>,
    pub value: Arc<Struct>,
    pub loc: Loc,
    /// The phase-2 guard it stands in, by index into [`Fragment::guards`](super::fragment::Fragment::guards).
    pub guard: Option<u32>,
    /// The fields a patch set, with its entry.
    pub patched: Vec<Patched>,
    /// The purpose whose meaning implies it.
    pub by: Option<Arc<Identity>>,
    /// The meaning whose body states it; `loc` is then the statement that gives something this meaning.
    pub meaning: Option<MeaningRef>,
}

/// The facet and identity of a fact, and the purpose that implies it.
type FactKey = (Arc<str>, Identity, Option<Arc<Identity>>);

/// The facts one instance emits, in path order of their identities within a facet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Facts {
    /// What a purpose implies stands beside a statement that says the same.
    all: BTreeMap<FactKey, Fact>,
}

impl Facts {
    /// Adds a fact, or gives back the place of the earlier one with its name.
    pub fn emit(&mut self, fact: Fact) -> Result<(), Loc> {
        use std::collections::btree_map::Entry;
        let key = (Arc::clone(&fact.facet), fact.identity.clone(), fact.by.clone());
        match self.all.entry(key) {
            Entry::Vacant(slot) => {
                slot.insert(fact);
                Ok(())
            }
            Entry::Occupied(slot) => Err(slot.get().loc),
        }
    }

    /// Changes the facts in place; none may change its name.
    pub(super) fn update(&mut self, mut f: impl FnMut(&mut Fact)) {
        self.all.values_mut().for_each(&mut f);
    }
    pub fn iter(&self) -> impl Iterator<Item = &Fact> {
        self.all.values()
    }

    pub fn of(&self, def: DefId) -> impl Iterator<Item = &Fact> {
        self.iter().filter(move |f| f.value.def == def)
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn len(&self) -> usize {
        self.all.len()
    }

    /// The facts a selector `#facet::site` names. Key arguments may be left out where one fact matches without them,
    /// so more than one result means that the selector is not exact enough.
    pub fn find(&self, facet: Option<&str>, wanted: &Identity) -> Vec<&Fact> {
        self.iter()
            .filter(|f| {
                f.by.is_none() && facet.is_none_or(|facet| *f.facet == *facet) && matches(wanted, &f.identity)
            })
            .collect()
    }
}

fn matches(wanted: &Identity, have: &Identity) -> bool {
    match (wanted, have) {
        (Identity::Named(a), Identity::Named(b)) => a == b,
        (Identity::Site(a), Identity::Site(b)) => {
            a.function == b.function
                && a.subject == b.subject
                && (a.element.is_none() || a.element == b.element)
                && a.keys.iter().all(|key| b.keys.contains(key))
        }
        _ => false,
    }
}

impl fmt::Display for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Identity::Named(path) => write!(f, "#{path}"),
            Identity::Site(site) => write!(f, "#{site}"),
        }
    }
}

impl fmt::Display for Subject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = |p: &Path| {
            if p.is_root() {
                "self".to_owned()
            } else {
                p.to_string()
            }
        };
        match self {
            Subject::Path(p) => f.write_str(&path(p)),
            Subject::Text(text) => write!(f, "{text:?}"),
            Subject::List(paths) => {
                let paths: Vec<String> = paths.iter().map(path).collect();
                write!(f, "[{}]", paths.join(", "))
            }
        }
    }
}

impl fmt::Display for Site {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.function)?;
        if let Some(subject) = &self.subject {
            write!(f, "@{subject}")?;
        }
        if let Some(key) = &self.element {
            write!(f, "[{key}]")?;
        }
        for (i, (name, value)) in self.keys.iter().enumerate() {
            f.write_str(if i == 0 { "(" } else { ", " })?;
            f.write_str(name)?;
            if let Some(value) = value {
                write!(f, ": {value}")?;
            }
        }
        if !self.keys.is_empty() {
            f.write_str(")")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
