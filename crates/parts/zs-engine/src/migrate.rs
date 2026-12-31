//! A new home from one of the first store: its log is replayed with ids minted from keys and without
//! anything a rule derived. The old home is only read.

use crate::util::{err, locator, model_locators};
use crate::{Result, home_upstream};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use zs_identity::{OUTLINE, Outline, PACKAGE_NAME, migrate_package_key};
use zs_model::{Artifact, ArtifactKind, Claim, EntityKind, Hash, Id, Identity, Key, Route, Time, Value};
use zs_store::{Entry, Event, Observation, Seen, Store, derived_claim_id};

/// What a migration took over.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Migration {
    pub identities: BTreeMap<String, usize>,
    /// Parts of the old store that only an ordering table named. They are not stored; the extraction of
    /// that datasheet names them again.
    pub mentions: usize,
    /// Kept claims by route.
    pub claims: BTreeMap<String, usize>,
    /// Extracted claims left behind; the next extraction states them again.
    pub derived_claims: usize,
    /// Claims the registry has no place for: they say nothing.
    pub empty_claims: usize,
    pub retractions: usize,
    pub candidates: usize,
    pub offers: usize,
    pub source_files: usize,
    pub fetched: usize,
    pub failed_fetches: usize,
    /// Recorded files whose bytes the old store does not have.
    pub missing_files: Vec<Hash>,
}

/// States a source or a person caused. The others (answers, jobs, results) are a cache now.
fn is_fact(ns: &str) -> bool {
    ns.starts_with("sync.") || ns == "offers" || ns == crate::util::DECLARED
}

const FAILURES: &str = "negative";

struct Old {
    entries: Vec<Entry>,
    /// Last failure by its key.
    failures: BTreeMap<String, (Time, serde_json::Value)>,
}

impl Old {
    fn read(home: &Path) -> Result<Old> {
        let path = home.join("store/log.jsonl");
        let file = File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut old = Old {
            entries: vec![],
            failures: BTreeMap::new(),
        };
        let mut lines = BufReader::new(file).lines().enumerate().peekable();
        while let Some((n, line)) = lines.next() {
            let line = line.map_err(err)?;
            let entry: Entry = match serde_json::from_str(&line) {
                Ok(entry) => entry,
                // A process may be writing the last line right now.
                Err(_) if lines.peek().is_none() => break,
                Err(e) => return Err(format!("{} line {}: {e}", path.display(), n + 1)),
            };
            match entry.event {
                Event::State { ns, key, value } if ns == FAILURES => {
                    old.failures.insert(key, (entry.time, value));
                }
                Event::StateDeleted { ns, key } if ns == FAILURES => {
                    old.failures.remove(&key);
                }
                Event::State { ref ns, .. } | Event::StateDeleted { ref ns, .. } if !is_fact(ns) => {}
                _ => old.entries.push(entry),
            }
        }
        Ok(old)
    }
}

/// The keys of an identity today. A package name of the first model stood for an outline, which is the
/// identity now, with the names that lead to it alone.
fn keys_today(keys: Vec<Key>) -> Vec<Key> {
    let mut out: Vec<Key> = Vec::new();
    for key in keys {
        let outline = (key.namespace == PACKAGE_NAME)
            .then(|| migrate_package_key(&key.value))
            .flatten();
        for k in outline.map_or_else(|| vec![key], |o| o.keys()) {
            if !out.contains(&k) {
                out.push(k);
            }
        }
    }
    out
}

fn outline_label(keys: &[Key]) -> Option<String> {
    let k = keys.iter().find(|k| k.namespace == OUTLINE)?;
    Some(Outline::from_form(&k.value)?.label())
}
/// What the replay has to know of the whole log before it starts.
struct Plan {
    ids: HashMap<Id, Id>,
    /// Locator to its connection and the source behind it.
    locators: HashMap<String, (String, Option<String>)>,
    /// Text derived from a document, to that document: evidence names the recorded file.
    documents: HashMap<Hash, Hash>,
    /// Parts that nothing but an extraction speaks for, rows of ordering tables, and the manufacturers that
    /// have no other parts. They are not taken over; the next extraction of the datasheet names them again,
    /// as mentions.
    mentions: HashSet<Id>,
}

/// The parts nothing speaks for but extracted claims. An offer hangs on an orderable, whose parent the part
/// is; a merge or a split into something was somebody's decision.
fn mentions(entries: &[Entry]) -> HashSet<Id> {
    let mut parts = HashSet::new();
    let mut made: HashMap<&Id, Vec<&Id>> = HashMap::new();
    let mut kept: HashSet<&Id> = HashSet::new();
    let mut hangs: Vec<(&Id, &Id)> = Vec::new();
    for e in entries {
        match &e.event {
            Event::IdentityCreated { identity } => {
                if identity.kind == EntityKind::Part {
                    parts.insert(identity.id.clone());
                }
                if identity.kind == EntityKind::Manufacturer {
                    made.entry(&identity.id).or_default();
                }
                hangs.extend(identity.parents.iter().map(|p| (p, &identity.id)));
            }
            Event::ParentAdded { id, parent } => hangs.push((parent, id)),
            Event::ClaimAdded { claim } if claim.route != Route::Extract => {
                kept.insert(&claim.subject);
            }
            Event::ArtifactAdded { artifact } if !artifact.origin.contains('@') => {
                kept.extend(&artifact.subject);
            }
            Event::Merged { from, into, .. } => kept.extend([from, into]),
            Event::CandidateResolved { a, b, resolution } if resolution != "distinct" => {
                kept.extend([a, b]);
            }
            Event::Split { from, into, .. } if !into.is_empty() => {
                kept.insert(from);
                kept.extend(into);
            }
            _ => {}
        }
    }
    for (parent, child) in hangs {
        match made.get_mut(parent) {
            Some(children) => children.push(child),
            None => drop(kept.insert(parent)),
        }
    }
    parts.retain(|id| !kept.contains(id));
    // The tables brought their manufacturers along.
    made.retain(|id, children| {
        !kept.contains(*id) && !children.is_empty() && children.iter().all(|c| parts.contains(*c))
    });
    parts.extend(made.into_keys().cloned());
    parts
}
impl Plan {
    fn of(entries: &[Entry]) -> Plan {
        let mut p = Plan {
            ids: HashMap::new(),
            locators: HashMap::new(),
            documents: HashMap::new(),
            mentions: mentions(entries),
        };
        let mut taken = HashSet::new();
        for e in entries {
            match &e.event {
                Event::IdentityCreated { identity } => {
                    let keys = keys_today(identity.keys.clone());
                    let mut id = Id::mint(identity.kind, &keys);
                    // Two names of one outline are one package now. Any other repetition is a key that was
                    // free again after a split, and what was split stays apart.
                    if !taken.insert(id.clone()) && outline_label(&keys).is_none() {
                        id = Id::unique(identity.kind);
                    }
                    p.ids.insert(identity.id.clone(), id);
                }
                Event::ClaimAdded { claim } => {
                    if claim.property.starts_with("locator.")
                        && let Some((conn, loc)) = claim.value.as_text().and_then(|t| t.split_once('|'))
                    {
                        p.locators
                            .insert(loc.into(), (conn.into(), claim.upstream.clone()));
                    }
                }
                Event::ArtifactAdded { artifact } if artifact.kind == ArtifactKind::PageText => {
                    if let Some(d) = artifact.inputs.first() {
                        p.documents.insert(artifact.hash.clone(), d.clone());
                    }
                }
                _ => {}
            }
        }
        p
    }

    fn id(&self, id: &Id) -> Id {
        self.ids.get(id).unwrap_or(id).clone()
    }

    /// Whether an event only serves an identity that is not taken over.
    fn is_about_a_mention(&self, event: &Event) -> bool {
        let gone = |id: &Id| self.mentions.contains(id);
        match event {
            Event::IdentityCreated { identity } => gone(&identity.id),
            Event::KeyAdded { id, .. } | Event::ParentAdded { id, .. } => gone(id),
            Event::Split { from, .. } => gone(from),
            Event::CandidateFound { candidate: c } => gone(&c.a) || gone(&c.b),
            Event::CandidateResolved { a, b, .. } => gone(a) || gone(b),
            _ => false,
        }
    }
    fn claim(&self, mut c: Claim) -> Option<Claim> {
        c.subject = self.id(&c.subject);
        if c.property.starts_with("rel.")
            && let Some(t) = c.value.as_text()
        {
            c.value = Value::text(self.id(&Id(t.to_owned())).as_str());
        }
        for a in &mut c.evidence {
            if let Some(d) = self.documents.get(&a.document) {
                a.document = d.clone();
            }
        }
        zs_schema::migrate_claim(&c)
    }

    fn identity(&self, i: Identity) -> Identity {
        let id = self.id(&i.id);
        let keys = keys_today(i.keys);
        Identity {
            label: outline_label(&keys).unwrap_or(i.label),
            parents: i
                .parents
                .iter()
                .map(|p| self.id(p))
                .filter(|p| *p != id)
                .collect(),
            keys,
            id,
            ..i
        }
    }

    /// A downloaded file as the answer of its connection.
    fn observation(&self, a: Artifact) -> Option<Observation> {
        let locator = a.labels.first()?.clone();
        let (connection, upstream) = self.locators.get(&locator)?.clone();
        Some(Observation {
            time: a.created,
            upstream,
            seen: Seen::Fetched {
                artifact: Artifact {
                    subject: None,
                    origin: connection.clone(),
                    labels: vec![locator.clone()],
                    ..a
                },
            },
            connection,
            locator,
        })
    }
}

/// Makes the home `to` from the first-version home `from`. The facts arrive in one transaction, so a
/// migration that failed left an empty store.
pub fn migrate(from: &Path, to: &Path) -> Result<Migration> {
    if to.join("store/facts.db").exists() {
        return Err(format!("{} has a store already", to.display()));
    }
    let old = Old::read(from)?;
    let store = Store::open(to).map_err(err)?;
    let plan = Plan::of(&old.entries);
    let mut done = Migration::default();
    let events = replay(old.entries, &plan, from, &store, &mut done)?;
    store.append_at(events).map_err(err)?;
    let failed = failures(&store, &plan, old.failures);
    done.failed_fetches = failed.len();
    store.append_at(failed).map_err(err)?;
    let (upstream, target) = (home_upstream(from), home_upstream(to));
    if upstream.is_dir() && !target.exists() {
        copy_tree(&upstream, &target).map_err(|e| format!("{}: {e}", target.display()))?;
    }
    Ok(done)
}

fn replay(
    entries: Vec<Entry>,
    plan: &Plan,
    from: &Path,
    store: &Store,
    done: &mut Migration,
) -> Result<Vec<(Time, Event)>> {
    let mut out = Vec::with_capacity(entries.len());
    let mut left_behind: HashMap<u64, Claim> = HashMap::new();
    let mut seen_as: HashMap<(String, String), Hash> = HashMap::new();
    let mut offers = BTreeSet::new();
    // `false` when the bytes are gone.
    let mut adopt = |hash: &Hash| -> Result<bool> {
        let hex = hash.hex();
        let file = from.join("store/blobs").join(&hex[..2]).join(&hex[2..]);
        if !file.exists() {
            done.missing_files.push(hash.clone());
            return Ok(false);
        }
        store.adopt_file(hash, &file).map_err(err)?;
        Ok(true)
    };
    for Entry { time, event, .. } in entries {
        if plan.is_about_a_mention(&event) {
            if matches!(&event, Event::IdentityCreated { identity } if identity.kind == EntityKind::Part) {
                done.mentions += 1;
            }
            continue;
        }
        let event = match event {
            Event::IdentityCreated { identity } => {
                let alias = identity.id.clone();
                let identity = plan.identity(identity);
                *done.identities.entry(identity.kind.prefix().into()).or_default() += 1;
                let id = identity.id.clone();
                out.push((time, Event::IdentityCreated { identity }));
                Event::AliasAdded { alias, id }
            }
            Event::KeyAdded { id, key } => {
                for key in keys_today(vec![key]) {
                    let id = plan.id(&id);
                    out.push((time, Event::KeyAdded { id, key }));
                }
                continue;
            }
            Event::ParentAdded { id, parent } => {
                let (id, parent) = (plan.id(&id), plan.id(&parent));
                if id == parent {
                    continue;
                }
                Event::ParentAdded { id, parent }
            }
            // What the outline made one needs no merge, and a merge into itself would be a loop.
            Event::Merged { from, into, reason } => {
                let (from, into) = (plan.id(&from), plan.id(&into));
                if from == into {
                    continue;
                }
                Event::Merged { from, into, reason }
            }
            Event::Unmerged { from } => Event::Unmerged { from: plan.id(&from) },
            Event::Split { from, into, reason } => Event::Split {
                from: plan.id(&from),
                into: into.iter().map(|i| plan.id(i)).collect(),
                reason,
            },
            Event::CandidateFound { mut candidate } => {
                candidate.a = plan.id(&candidate.a);
                candidate.b = plan.id(&candidate.b);
                if candidate.a == candidate.b {
                    continue;
                }
                done.candidates += 1;
                Event::CandidateFound { candidate }
            }
            Event::CandidateResolved { a, b, resolution } => Event::CandidateResolved {
                a: plan.id(&a),
                b: plan.id(&b),
                resolution,
            },
            Event::ClaimAdded { claim } => {
                let recorded = claim.route != Route::Extract;
                let Some(claim) = plan.claim(claim) else {
                    if recorded {
                        done.empty_claims += 1;
                    } else {
                        done.derived_claims += 1;
                    }
                    continue;
                };
                if !recorded {
                    done.derived_claims += 1;
                    left_behind.insert(claim.id, claim);
                    continue;
                }
                *done.claims.entry(route_name(claim.route)).or_default() += 1;
                Event::ClaimAdded { claim }
            }
            Event::ClaimRetracted { claim, reason } => {
                done.retractions += 1;
                // The rejection of an extracted value holds when the extraction states it again.
                let claim = left_behind.get(&claim).map_or(claim, |c| derived_claim_id(c, 0));
                Event::ClaimRetracted { claim, reason }
            }
            Event::ArtifactAdded { artifact } if artifact.origin.starts_with("fetch.") => {
                let Some(o) = plan.observation(artifact) else {
                    continue;
                };
                let hash = o.hash().cloned().unwrap_or_else(|| Hash::of(b""));
                // One file was recorded once per part that asked for it.
                let place = (o.connection.clone(), o.locator.clone());
                if seen_as.get(&place) == Some(&hash) || !adopt(&hash)? {
                    continue;
                }
                seen_as.insert(place, hash);
                done.fetched += 1;
                Event::Observed { observation: o }
            }
            Event::ArtifactAdded { mut artifact } => {
                let pinned = artifact.labels.iter().any(|l| l == "supply-snapshot");
                let derived = artifact.origin.contains('@') && !pinned;
                if derived || !adopt(&artifact.hash)? {
                    continue;
                }
                artifact.subject = artifact.subject.map(|s| plan.id(&s));
                done.source_files += 1;
                Event::ArtifactAdded { artifact }
            }
            Event::State { ns, key, mut value } => {
                if let Some(id) = value.get("id").and_then(|v| v.as_str()) {
                    value["id"] = plan.id(&Id(id.to_owned())).0.into();
                }
                if ns == "offers" {
                    offers.insert(key.clone());
                }
                Event::State { ns, key, value }
            }
            Event::ChangeSet(_)
            | Event::TermsRecorded { .. }
            | Event::StateDeleted { .. }
            | Event::Activity { .. }
            | Event::AliasAdded { .. }
            | Event::Observed { .. } => event,
        };
        out.push((time, event));
    }
    done.offers = offers.len();
    Ok(out)
}

fn route_name(r: Route) -> String {
    serde_json::to_value(r)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Downloads that failed, so that nothing asks for them again unprompted. The old store kept the part and
/// not the locator; a part whose locator moved on since is left out.
fn failures(
    store: &Store,
    plan: &Plan,
    failures: BTreeMap<String, (Time, serde_json::Value)>,
) -> Vec<(Time, Event)> {
    let mut out = Vec::new();
    let mut known = HashSet::new();
    for (time, v) in failures.into_values() {
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        let (rule, reason) = (text("rule"), text("reason"));
        let id = plan.id(&Id(text("subject")));
        let asked = match rule.split('@').next() {
            Some("fetch.document") => locator(store, &id, "locator.document"),
            Some("fetch.model3d") => model_locators(store, &id)
                .into_iter()
                .next()
                .map(|(c, l)| (c, l, None)),
            _ => None,
        };
        let Some((connection, locator, upstream)) = asked else {
            continue;
        };
        let other = plan
            .locators
            .values()
            .any(|(c, _)| *c != connection && reason.starts_with(&format!("{c}: ")));
        if other
            || store.observation(&connection, &locator).is_some()
            || !known.insert((connection.clone(), locator.clone()))
        {
            continue;
        }
        out.push((
            time,
            Event::Observed {
                observation: Observation {
                    connection,
                    locator,
                    time,
                    upstream,
                    seen: Seen::Failed { reason },
                },
            },
        ));
    }
    out
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(entry.path())?, target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}
