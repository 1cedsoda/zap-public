//! Keeps the store's search index up to date: which parts have to be read again, and what a list shows of
//! each of them.

use crate::util::{class_name, err, public_claims, text};
use crate::{Engine, Result};
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::mpsc::sync_channel;
use zs_derive::{Goal, Reader};
use zs_model::{ArtifactKind, EntityKind, Id, IdentityStatus};
use zs_overlap::{Policy, Reliability};
use zs_store::{IndexPage, IndexQuery, PartDoc, Reads};

/// Parts read and written at once.
const CHUNK: usize = 500;
/// Fewer parts than this are read faster than other handles are opened.
const ALONE: usize = 64;
/// Behind by more log entries than this, walking the parts is cheaper than walking the log.
const FAR_BEHIND: u64 = 200_000;

pub(crate) fn search(e: &Engine, q: &IndexQuery) -> Result<IndexPage> {
    e.store.refresh().map_err(err)?;
    let stale = e.store.cache().stale().map_err(err)?;
    let behind = e.store.head().saturating_sub(stale.head) + stale.subjects.len() as u64;
    // Even a half built index answers now; waiting for a million parts takes minutes.
    let wait = !stale.announced;
    if wait {
        refresh(e)?;
    }
    let page = e.store.cache().search(q).map_err(err)?;
    Ok(IndexPage {
        behind: if wait { 0 } else { behind },
        ..page
    })
}

/// Reads the parts again that facts or results have touched since they were indexed.
pub(crate) fn refresh(e: &Engine) -> Result<()> {
    e.store.refresh().map_err(err)?;
    let stale = e.store.cache().stale().map_err(err)?;
    let head = e.store.head();
    if stale.head == head && stale.subjects.is_empty() {
        return Ok(());
    }
    let mut walk_all = stale.head == 0 || head.saturating_sub(stale.head) > FAR_BEHIND;
    let mut touched: BTreeSet<Id> = stale.subjects.into_iter().collect();
    if !walk_all {
        let since = e.store.touched_since(stale.head).map_err(err)?;
        // The licence is a filter, and data that may not be kept any more must leave every row.
        walk_all = since.licences;
        touched.extend(since.ids);
    }
    if walk_all {
        e.store.cache().index_clear().map_err(err)?;
        all(e)?;
        e.store.cache().indexing(false).map_err(err)?;
    } else {
        let (parts, gone) = parts_of(e, &touched);
        e.store.cache().index_put(&[], &gone).map_err(err)?;
        let mut parts = parts.into_iter().collect::<Vec<Id>>();
        // A thousand changed parts in two chunks would keep two cores busy and the others waiting.
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let size = parts.len().div_ceil(2 * cores).clamp(ALONE, CHUNK);
        write(e, |_| {
            let rest = parts.split_off(parts.len().min(size));
            Ok(std::mem::replace(&mut parts, rest))
        })?;
    }
    e.store.cache().index_done(head, stale.mark).map_err(err)
}

fn all(e: &Engine) -> Result<()> {
    write(e, |last| {
        // Renewed with every chunk, so that nobody else starts the same walk.
        e.store.cache().indexing(true).map_err(err)?;
        let after = last.map_or("", Id::as_str);
        let ids = e.store.facts().ids(EntityKind::Part, after, CHUNK);
        ids.map_err(err)
    })
}

/// The active parts these identities show in, and the ones that are none any more.
fn parts_of(e: &Engine, touched: &BTreeSet<Id>) -> (BTreeSet<Id>, Vec<Id>) {
    let s = &e.store;
    let (mut parts, mut gone) = (BTreeSet::new(), Vec::new());
    let is_part = |id: &Id| s.identity(id).filter(|i| i.kind == EntityKind::Part);
    for id in touched {
        let Some(i) = s.identity_raw(id) else {
            continue;
        };
        match i.kind {
            EntityKind::Part if i.status == IdentityStatus::Active => {
                parts.insert(i.id.clone());
            }
            EntityKind::Part => {
                gone.push(i.id.clone());
                parts.extend(
                    is_part(id)
                        .filter(|w| w.status == IdentityStatus::Active)
                        .map(|w| w.id.clone()),
                );
            }
            EntityKind::Orderable => {
                parts.extend(i.parents.iter().filter_map(is_part).map(|p| p.id.clone()));
            }
            _ => {}
        }
    }
    (parts, gone)
}

/// Reads parts on all cores and writes their rows here. `next` gives the parts behind the last one given.
fn write(e: &Engine, mut next: impl FnMut(Option<&Id>) -> Result<Vec<Id>>) -> Result<()> {
    let (rel, policy) = (e.reliability(), e.policy());
    let mut chunk = next(None)?;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut workers = Vec::new();
    // The first chunk tells whether there is enough to do.
    for _ in 0..if chunk.len() < ALONE { 0 } else { threads } {
        match e.worker()? {
            Some(w) => workers.push(w),
            None => break,
        }
    }
    let put = |docs: Vec<PartDoc>| e.store.cache().index_put(&docs, &[]).map_err(err);
    if workers.is_empty() {
        while let Some(last) = chunk.last().cloned() {
            put(docs(e, &chunk, &rel, &policy))?;
            chunk = next(Some(&last))?;
        }
        return Ok(());
    }
    // Bounded on both sides, so neither ids nor rows pile up.
    let (give, take) = sync_channel::<Vec<Id>>(workers.len());
    let (done, rows) = sync_channel::<Vec<PartDoc>>(workers.len());
    let take = Mutex::new(take);
    std::thread::scope(|scope| {
        let (take, rel, policy) = (&take, &rel, &policy);
        for w in workers {
            let done = done.clone();
            scope.spawn(move || {
                loop {
                    let job = take.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(ids) = job else { break };
                    if done.send(docs(&w, &ids, rel, policy)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(done);
        let mut given = 0usize;
        let mut written = 0usize;
        while let Some(last) = chunk.last().cloned() {
            // One chunk in, one out, once every worker has one waiting.
            if given - written >= 2 * threads {
                put(rows.recv().map_err(err)?)?;
                written += 1;
            }
            give.send(chunk).map_err(err)?;
            given += 1;
            chunk = next(Some(&last))?;
        }
        drop(give);
        for docs in rows {
            put(docs)?;
        }
        Ok(())
    })
}

fn docs(e: &Engine, ids: &[Id], rel: &Reliability, policy: &Policy) -> Vec<PartDoc> {
    // A walk over all parts would otherwise remember all of them.
    e.store.forget();
    let p = &e.view();
    ids.iter().filter_map(|id| doc(e, p, id, rel, policy)).collect()
}

fn doc(e: &Engine, p: &Reader, id: &Id, rel: &Reliability, policy: &Policy) -> Option<PartDoc> {
    let ident = p.identity(id)?;
    let hit = e.hit(p, &ident.id, rel, policy, |_| true)?;
    let terms: Vec<_> = public_claims(p, id).iter().map(|c| c.terms.clone()).collect();
    let body = p.cached(&Goal::new(id.clone(), ArtifactKind::Body));
    let words = [
        hit.manufacturer.as_str(),
        &hit.orderables.join(" "),
        &hit.description,
        hit.package.as_deref().unwrap_or_default(),
        // What the source calls the package, beside the outline it was taken to mean.
        &text(p, id, "package_text").unwrap_or_default(),
        hit.category.as_deref().unwrap_or_default(),
        &ident.label,
    ];
    Some(PartDoc {
        id: id.0.clone(),
        number: hit.mpn.clone(),
        text: words.join(" "),
        maker: hit.manufacturer.clone(),
        category: hit.category.clone().unwrap_or_default(),
        package: hit.package.clone().unwrap_or_default(),
        verification: hit.verification.clone(),
        licence: class_name(e.licence(&terms).class),
        sources: hit.sources.clone(),
        stock: hit.stock,
        has_symbol: hit.symbol.is_some(),
        has_footprint: hit.footprint.is_some(),
        has_body: body.is_some_and(|b| b.artifact().is_some()),
        hit: serde_json::to_value(&hit).ok()?,
    })
}
