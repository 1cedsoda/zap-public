//! The three-way merge of `zap.lock` (docs 12, "Git"; docs 20, "The lock as pinned storage").
//!
//! The lock holds results, so a conflict in it is nobody's decision to make: the entry of the base is taken, or none
//! where the base has none. `zap check` reports it as `lock.stale` and `zap lock` records it again.
//!
//! [`entries`] is the rule for any table of pinned results by path, whose open entries are [`UNSETTLED`]. [`merge`]
//! applies it to the modules in `parts.toml`.

use std::collections::{BTreeMap, BTreeSet};

use super::error::SupplyError;
use super::lock::Lock;

#[cfg(test)]
mod tests;

/// The input hash of an entry two branches left open: equal to no input hash, so the entry is stale.
pub const UNSETTLED: &str = "unsettled";

/// A merged lock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedLock {
    pub lock: Lock,
    /// What both sides changed differently, as `modules.wasm/a.wasm`; in the lock the base's stands, for `zap lock` to
    /// record again.
    pub unsettled: Vec<String>,
}

/// One value both sides may have changed; `None` when they did, differently.
fn settled<'a, T: PartialEq + ?Sized>(base: Option<&T>, ours: &'a T, theirs: &'a T) -> Option<&'a T> {
    if ours == theirs || base == Some(theirs) {
        Some(ours)
    } else if base == Some(ours) {
        Some(theirs)
    } else {
        None
    }
}

/// Merges a table entry by entry. Where both sides changed an entry differently, the base's stands (or none) and the
/// key is in the second result.
pub fn entries<V: Clone + PartialEq>(
    base: &BTreeMap<String, V>,
    ours: &BTreeMap<String, V>,
    theirs: &BTreeMap<String, V>,
) -> (BTreeMap<String, V>, BTreeSet<String>) {
    let mut out = BTreeMap::new();
    let mut open = BTreeSet::new();
    let keys: BTreeSet<&String> = base.keys().chain(ours.keys()).chain(theirs.keys()).collect();
    for key in keys {
        let (b, o, t) = (base.get(key), ours.get(key), theirs.get(key));
        let entry = match settled(Some(&b), &o, &t) {
            Some(entry) => *entry,
            None => {
                open.insert(key.clone());
                b
            }
        };
        if let Some(entry) = entry {
            out.insert(key.clone(), entry.clone());
        }
    }
    (out, open)
}

/// Merges what changed from `base` to `ours` and from `base` to `theirs`; without a base both sides made the lock.
pub fn merge(base: Option<&Lock>, ours: &Lock, theirs: &Lock) -> MergedLock {
    let empty = BTreeMap::new();
    let base = base.map_or(&empty, |b| &b.modules);
    let (modules, open) = entries(base, &ours.modules, &theirs.modules);
    MergedLock {
        lock: Lock {
            modules,
            ..Lock::new(0)
        },
        unsettled: open.iter().map(|path| format!("modules.{path}")).collect(),
    }
}

/// The lock in `text`; an error also when it has more than the modules, which a merge would lose.
fn read(text: &str) -> Result<Lock, SupplyError> {
    let lock = Lock::from_toml(text)?;
    let table = |text: &str| {
        text.parse::<toml::Table>()
            .map_err(|e| SupplyError::lock_syntax(e))
    };
    let known = Lock {
        modules: lock.modules.clone(),
        ..Lock::new(0)
    };
    if table(text)? != table(&known.to_toml()?)? {
        return Err(SupplyError::lock_unknown());
    }
    Ok(lock)
}
/// [`merge`] of three versions of `parts.toml` as text.
pub fn merge_text(base: Option<&str>, ours: &str, theirs: &str) -> Result<MergedLock, SupplyError> {
    let base = base.map(read).transpose()?;
    Ok(merge(base.as_ref(), &read(ours)?, &read(theirs)?))
}

/// What differs between two locks, one line each, for a person.
pub fn describe(before: &Lock, after: &Lock) -> Vec<String> {
    let paths: BTreeSet<&String> = before.modules.keys().chain(after.modules.keys()).collect();
    let hash = |lock: &Lock, path: &String| lock.modules.get(path).cloned();
    let changed = paths.into_iter().filter(|p| hash(before, p) != hash(after, p));
    let told = |hash: Option<String>| hash.unwrap_or_else(|| "none".to_owned());
    changed
        .map(|p| {
            format!(
                "~ {p}: {} becomes {}",
                told(hash(before, p)),
                told(hash(after, p))
            )
        })
        .collect()
}
