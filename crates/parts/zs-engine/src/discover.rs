//! Package identities from what is said about parts. Not a rule, because a rule's output cannot create
//! identities.

use crate::util::*;
use crate::{Engine, Result};
use std::collections::BTreeMap;
use zs_model::{EntityKind, Id, Identity, IdentityStatus, Key};
use zs_store::{ChangeSet, Event};

/// A package identity for every one of these parts whose claims name a package the store has none for yet,
/// so the statement alone is enough to generate the package and its footprint from. Package identities
/// otherwise only come from library and distributor syncs. Whoever changes what is said about a part calls
/// this for it. Returns how many were created.
pub(crate) fn packages_of(e: &Engine, parts: &[Id]) -> Result<usize> {
    let p = &e.view();
    let mut wanted: BTreeMap<Key, PartPackage> = BTreeMap::new();
    for part in parts {
        let Some(said) = package_statement(p, part).filter(|s| s.readable() && s.identity(p).is_none())
        else {
            continue;
        };
        if let Some(key) = said.keys().into_iter().next() {
            wanted.entry(key).or_insert(said);
        }
    }
    if wanted.is_empty() {
        return Ok(0);
    }
    let mut ev = vec![Event::ChangeSet(ChangeSet {
        id: 0,
        author: "zs work".into(),
        reason: "package identities for parsed package texts".into(),
        time: zs_model::now(),
    })];
    for said in wanted.values() {
        ev.push(Event::IdentityCreated {
            identity: Identity {
                id: Id(String::new()),
                kind: EntityKind::Package,
                label: said.name.clone(),
                keys: said.keys(),
                status: IdentityStatus::Active,
                parents: vec![],
            },
        });
    }
    e.store.append(ev).map_err(err)?;
    Ok(wanted.len())
}
