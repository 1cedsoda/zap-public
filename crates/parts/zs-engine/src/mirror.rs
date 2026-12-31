//! Shards for other installations (`docs/parts/17-model-v2.typ`, "Storage at scale"): one per manufacturer and one
//! for the packages and symbols that parts of many of them share.
//!
//! A shard is a function of its content. It holds no local number and no time of writing, so it stays
//! byte-identical while nothing in it changes, and one hash tells a reader that there is nothing to fetch.
//!
//! ```text
//! manifest.json                 every shard with the hash of its manifest
//! shards/<name>/manifest.json   files with hashes, licence classes, terms
//! shards/<name>/facts.jsonl     identities, claims, files and downloads: what another home takes over
//! shards/<name>/parts.jsonl     parts with their reduced values, for readers without an engine
//! shards/<name>/NOTICES.txt
//! artifacts/<hex>               files and drawings, each once
//! ```

use crate::util::*;
use crate::view::{PublishReport, PullReport, ShardView};
use crate::{Engine, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use zs_derive::Reader;
use zs_model::{
    Artifact, Claim, EntityKind, Hash, Id, Identity, IdentityStatus, Key, Route, TermsRecord, TermsRef, Value,
};
use zs_overlap::{Policy, Reliability};
use zs_store::{Candidate, ChangeSet, Event, Observation, Reads, Seen};
use zs_terms::{Audience, Exit};

const FORMAT: u32 = 1;
/// Packages, symbols and their files. Parts point into it, so it belongs to every other shard.
const LIBRARY: &str = "library";
const UNKNOWN: &str = "unknown";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Top {
    format: u32,
    version: String,
    /// Which installation wrote it, so that a reader can tell its shards from another one's.
    origin: String,
    shards: Vec<ShardView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Manifest {
    format: u32,
    name: String,
    parts: usize,
    files: BTreeMap<String, Hash>,
    licences: Vec<String>,
    terms: Vec<TermsRecord>,
    artifacts: Vec<File>,
}

/// An artifact without what differs between two installations that made the same one.
#[derive(Clone, Debug, PartialEq, PartialOrd, Eq, Ord, Serialize, Deserialize)]
struct File {
    hash: Hash,
    kind: String,
    media_type: String,
    subject: Option<Id>,
    origin: String,
    inputs: Vec<Hash>,
    terms: Vec<TermsRef>,
    size: u64,
    labels: Vec<String>,
}

/// A line of `facts.jsonl`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "fact", rename_all = "snake_case")]
enum Fact {
    Identity {
        identity: Identity,
        /// Ids that lead here: identities merged into it, ids of an older store.
        also: Vec<Id>,
    },
    /// `id` and `change_set` are 0: they number the claims of one log.
    Claim {
        claim: Claim,
    },
    /// A file a source gave with its record.
    File {
        artifact: Artifact,
    },
    Download {
        observation: Observation,
    },
}

fn sorted_json<T: Serialize>(items: impl IntoIterator<Item = T>) -> Result<String> {
    let mut lines = items
        .into_iter()
        .map(|i| serde_json::to_string(&i).map_err(err))
        .collect::<Result<Vec<String>>>()?;
    lines.sort_unstable();
    lines.dedup();
    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

/// The shard of an identity; a manufacturer slug is safe as a directory name once nothing but letters,
/// digits and dashes is left.
fn shard_of(p: &dyn Reads, i: &Identity) -> String {
    let maker = match i.kind {
        EntityKind::Package | EntityKind::Symbol | EntityKind::Document => return LIBRARY.into(),
        EntityKind::Manufacturer => i.keys.iter().find(|k| k.namespace == "manufacturer"),
        EntityKind::Orderable => {
            return i
                .parents
                .iter()
                .filter_map(|x| p.identity(x))
                .find(|x| x.kind == EntityKind::Part)
                .map_or_else(|| UNKNOWN.into(), |x| shard_of(p, &x));
        }
        _ => i.keys.iter().find(|k| k.namespace == "mpn"),
    };
    let slug: String = maker
        .map(|k| k.value.split('/').next().unwrap_or_default())
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    match slug.as_str() {
        "" => UNKNOWN.into(),
        // A maker of that name must not end up in the shared shard.
        LIBRARY | UNKNOWN => format!("{slug}-maker"),
        _ => slug,
    }
}

/// Properties a subject has several of at once; of the others a source's later statement replaces its
/// earlier one.
fn is_list(property: &str) -> bool {
    zs_schema::get(property).is_some_and(|d| d.matching == zs_schema::Matching::Many)
}

/// What a source said, without when it was recorded and under which number.
fn statement(c: &Claim) -> String {
    let said = (
        &c.subject,
        &c.property,
        &c.value,
        &c.conditions,
        &c.source,
        &c.upstream,
        c.route,
    );
    Hash::of(&serde_json::to_vec(&said).unwrap_or_default()).hex()[..24].to_owned()
}

fn same_place(a: &Claim, b: &Claim) -> bool {
    a.property == b.property
        && a.source == b.source
        && a.upstream == b.upstream
        && a.conditions == b.conditions
}

/// Who reviewed, for a reader elsewhere: two installations' reviewers are two people, and neither
/// overrules the other because both call their source `review`.
fn reviewers(origin: &str) -> String {
    format!("review:{origin}")
}

#[derive(Default)]
struct Draft {
    facts: Vec<Fact>,
    parts: Vec<serde_json::Value>,
    files: BTreeSet<File>,
    terms: BTreeSet<TermsRef>,
}

/// Writes the shards of everything `permit(.., Exit::Publish, Anyone)` lets through, one after the other:
/// only the ids and hashes of all of them are ever held. A shard that did not change is not touched, files
/// nothing refers to any more are deleted.
pub(crate) fn publish(e: &mut Engine, out: &Path, version: &str) -> Result<PublishReport> {
    fs::create_dir_all(out.join("artifacts")).map_err(err)?;
    let before = read_top(out);
    let mut all = Published {
        origin: origin(e)?,
        ..Published::default()
    };
    let mut shards = Vec::new();
    for (name, seeds) in shard_seeds(e)? {
        e.store.forget();
        let draft = draft(e, &name, seeds, &mut all)?;
        if draft.facts.is_empty() && draft.files.is_empty() {
            continue;
        }
        for f in &draft.files {
            let path = out.join("artifacts").join(f.hash.hex());
            if !path.exists() {
                fs::write(path, e.store.read_artifact(&f.hash).map_err(err)?).map_err(err)?;
            }
        }
        shards.push(write_shard(e, out, &name, draft)?);
    }
    for old in before.iter().flat_map(|t| &t.shards) {
        if !shards.iter().any(|s| s.name == old.name) && is_name(&old.name) {
            fs::remove_dir_all(out.join("shards").join(&old.name)).map_err(err)?;
        }
    }
    for f in fs::read_dir(out.join("artifacts")).map_err(err)? {
        let f = f.map_err(err)?;
        let hash = Hash(format!("sha256:{}", f.file_name().to_string_lossy()));
        if !all.kept.contains(&hash) {
            fs::remove_file(f.path()).map_err(err)?;
        }
    }
    let used: Vec<TermsRef> = all.terms.into_iter().collect();
    let notices = e.notices(&used);
    fs::write(out.join("NOTICES.txt"), &notices).map_err(err)?;
    let top = Top {
        format: FORMAT,
        version: version.to_owned(),
        origin: all.origin,
        shards,
    };
    let bytes = serde_json::to_vec_pretty(&top).map_err(err)?;
    fs::write(out.join("manifest.json"), &bytes).map_err(err)?;
    let report = PublishReport {
        version: version.to_owned(),
        parts: all.parts,
        artifacts: all.kept.len(),
        refused: all.refused.into_iter().collect(),
        manifest: Hash::of(&bytes),
        notices,
        shards: top.shards,
    };
    let detail = serde_json::json!({
        "version": version, "parts": report.parts, "artifacts": report.artifacts, "refused": report.refused.len(),
        "shards": report.shards.len(), "manifest": report.manifest, "out": out.display().to_string()
    });
    e.store
        .append(vec![Event::Activity {
            connection: "zapsourcing".into(),
            kind: "publish".into(),
            detail,
        }])
        .map_err(err)?;
    Ok(report)
}

/// What is known of all shards together.
#[derive(Default)]
struct Published {
    origin: String,
    parts: usize,
    kept: BTreeSet<Hash>,
    refused: BTreeMap<Hash, String>,
    terms: BTreeSet<TermsRef>,
}

/// Where the identities of a shard are found.
#[derive(Default)]
struct Seeds {
    /// Manufacturer slugs whose part numbers belong to it.
    makers: BTreeSet<String>,
    ids: Vec<Id>,
}

/// One walk over the identities. Parts with a number and their order codes are only counted in by their
/// manufacturer, so what is held grows with the manufacturers and not with the parts.
fn shard_seeds(e: &Engine) -> Result<BTreeMap<String, Seeds>> {
    let mut out: BTreeMap<String, Seeds> = BTreeMap::new();
    out.entry(LIBRARY.into()).or_default();
    for kind in EntityKind::ALL {
        let mut after = String::new();
        loop {
            e.store.forget();
            let ids = e.store.facts().ids(kind, &after, 1000).map_err(err)?;
            let Some(last) = ids.last() else { break };
            after = last.0.clone();
            for id in ids {
                let Some(i) = e.store.identity(&id) else {
                    continue;
                };
                let maker = match kind {
                    EntityKind::Part => i.keys.iter().find_map(|k| maker_in(k)),
                    _ => None,
                };
                let of_part = kind == EntityKind::Orderable && shard_of(&e.store, &i) != UNKNOWN;
                let shard = out.entry(shard_of(&e.store, &i)).or_default();
                match maker {
                    Some(m) => {
                        shard.makers.insert(m.to_owned());
                    }
                    // Found again as a child of its part.
                    None if of_part => {}
                    None => shard.ids.push(id),
                }
            }
        }
    }
    Ok(out)
}

fn maker_in(k: &Key) -> Option<&str> {
    (k.namespace == "mpn").then(|| k.value.split_once('/').map(|(maker, _)| maker))?
}

fn draft(e: &Engine, name: &str, seeds: Seeds, all: &mut Published) -> Result<Draft> {
    let p = &e.view();
    let (policy, rel) = (e.policy(), e.reliability());
    let mut draft = Draft::default();
    let mut ids: BTreeSet<Id> = seeds.ids.into_iter().collect();
    for m in &seeds.makers {
        for (_, part) in p.keys("mpn", &format!("{m}/")) {
            let codes = p.children(&part);
            ids.extend(
                codes
                    .iter()
                    .filter(|i| i.kind == EntityKind::Orderable)
                    .map(|i| i.id.clone()),
            );
            ids.insert(part);
        }
    }
    if name == LIBRARY {
        // Downloads belong to a locator, and some results to a document: neither has an identity.
        let mut loose = e.store.facts().all_artifacts().map_err(err)?;
        loose.retain(|a| a.subject.is_none());
        for a in loose {
            if permitted(e, &a, all) {
                if let Some(o) = e.store.facts().observed_as(&a.hash).map_err(err)? {
                    draft.facts.push(Fact::Download { observation: o });
                }
                draft.add(&a, None);
            }
        }
        let subjects = e
            .store
            .cache()
            .outputs()
            .map_err(err)?
            .into_iter()
            .map(|(_, s)| s);
        for s in subjects.collect::<BTreeSet<Id>>() {
            if p.identity(&s).is_none() {
                for a in p.artifacts_of(&s) {
                    if permitted(e, &a, all) {
                        draft.add(&a, None);
                    }
                }
            }
        }
    }
    for id in &ids {
        let Some(i) = p.identity(id) else { continue };
        let mut drawn = false;
        for a in p.artifacts_of(id) {
            if permitted(e, &a, all) {
                drawn = true;
                draft.add(&a, Some(id));
            }
        }
        add_facts(e, p, &i, drawn, all, &mut draft, (&policy, &rel))?;
    }
    all.terms.extend(draft.terms.iter().cloned());
    all.kept.extend(draft.files.iter().map(|f| f.hash.clone()));
    Ok(draft)
}

fn permitted(e: &Engine, a: &Artifact, all: &mut Published) -> bool {
    match e.permit_artifact(a, Exit::Publish, &Audience::Anyone) {
        Ok(()) => true,
        Err(r) => {
            all.refused.insert(a.hash.clone(), r.to_string());
            false
        }
    }
}

impl Draft {
    fn add(&mut self, a: &Artifact, subject: Option<&Id>) {
        self.terms.extend(a.terms.iter().cloned());
        self.files.insert(File {
            hash: a.hash.clone(),
            kind: a.kind.name().into(),
            media_type: a.media_type.clone(),
            subject: subject.cloned(),
            origin: a.origin.clone(),
            inputs: a.inputs.clone(),
            terms: a.terms.clone(),
            size: a.size,
            labels: a.labels.clone(),
        });
    }
}

fn add_facts(
    e: &Engine,
    p: &Reader,
    i: &Identity,
    drawn: bool,
    all: &mut Published,
    draft: &mut Draft,
    (policy, rel): (&Policy, &Reliability),
) -> Result<()> {
    let id = &i.id;
    let mut claims = public_claims(p, id);
    claims.retain(|c| e.permit_claim(c, Exit::Publish, &Audience::Anyone).is_ok());
    let mut files = e.store.files_of(id, None);
    files.retain(|a| e.permit_artifact(a, Exit::Publish, &Audience::Anyone).is_ok());
    // A name nobody may pass on says nothing; its number alone would still tell who lists it.
    let needed = matches!(
        i.kind,
        EntityKind::Package | EntityKind::Manufacturer | EntityKind::Series
    );
    if claims.is_empty() && files.is_empty() && !drawn && !needed {
        return Ok(());
    }
    if i.kind == EntityKind::Part {
        all.parts += 1;
        let reduced = e.reduce_with(&refs(&claims), policy, rel);
        let values: BTreeMap<&String, &Value> = reduced.iter().map(|(k, r)| (k, &r.value)).collect();
        draft.parts.push(serde_json::json!({
            "id": i.id, "label": i.label, "keys": i.keys, "parents": i.parents, "values": values,
        }));
    }
    draft.terms.extend(claims.iter().map(|c| c.terms.clone()));
    claims.retain(|c| !zs_store::is_derived_id(c.id));
    for c in &claims {
        let replaced = !is_list(&c.property) && claims.iter().any(|d| d.id > c.id && same_place(c, d));
        if replaced {
            continue;
        }
        let mut claim = Claim {
            id: 0,
            change_set: 0,
            ..(**c).clone()
        };
        if claim.route == Route::Review {
            claim.upstream.get_or_insert_with(|| reviewers(&all.origin));
        }
        draft.facts.push(Fact::Claim { claim });
    }
    draft.facts.extend(files.iter().map(|a| Fact::File {
        artifact: (**a).clone(),
    }));
    let mut also = e.store.facts().names_of(id).map_err(err)?;
    also.retain(|x| x != id);
    let mut identity = i.clone();
    identity.keys.sort();
    identity.parents.sort();
    draft.facts.push(Fact::Identity { identity, also });
    Ok(())
}

fn write_shard(e: &Engine, out: &Path, name: &str, draft: Draft) -> Result<ShardView> {
    let terms: Vec<TermsRef> = draft.terms.into_iter().collect();
    let mut records = e.current_terms(&terms);
    records.sort_by(|a, b| a.id.cmp(&b.id));
    // When our copy of the terms was read is not part of them.
    records.iter_mut().for_each(|t| t.fetched = None);
    let licences: BTreeSet<String> = records.iter().map(|t| class_name(t.licence.class)).collect();
    let parts = draft.parts.len();
    let contents = [
        ("facts.jsonl", sorted_json(draft.facts)?),
        ("parts.jsonl", sorted_json(draft.parts)?),
        ("NOTICES.txt", e.notices(&terms)),
    ];
    let manifest = Manifest {
        format: FORMAT,
        name: name.to_owned(),
        parts,
        files: contents
            .iter()
            .map(|(n, text)| ((*n).to_owned(), Hash::of(text.as_bytes())))
            .collect(),
        licences: licences.iter().cloned().collect(),
        terms: records,
        artifacts: draft.files.into_iter().collect(),
    };
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(err)?;
    let dir = out.join("shards").join(name);
    let path = dir.join("manifest.json");
    let view = ShardView {
        name: name.to_owned(),
        manifest: Hash::of(&bytes),
        parts,
        artifacts: manifest.artifacts.len(),
        licences: manifest.licences,
    };
    if fs::read(&path).is_ok_and(|old| old == bytes) {
        return Ok(view);
    }
    fs::create_dir_all(&dir).map_err(err)?;
    for (file, text) in contents {
        fs::write(dir.join(file), text).map_err(err)?;
    }
    // Last, so a manifest never names files that are not there yet.
    fs::write(path, bytes).map_err(err)?;
    Ok(view)
}

fn read_top(dir: &Path) -> Option<Top> {
    serde_json::from_slice(&fs::read(dir.join("manifest.json")).ok()?).ok()
}

/// A name this module would write; anything else in a manifest is not a path to follow.
fn is_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The id of this installation, made when it first publishes.
fn origin(e: &Engine) -> Result<String> {
    const PLACE: (&str, &str) = ("mirror", "origin");
    if let Some(v) = e.store.state(PLACE.0, PLACE.1)
        && let Some(id) = v.as_str()
    {
        return Ok(id.to_owned());
    }
    let id = Id::unique(EntityKind::Document).0.split_off("doc_".len());
    e.store
        .append(vec![Event::State {
            ns: PLACE.0.into(),
            key: PLACE.1.into(),
            value: id.clone().into(),
        }])
        .map_err(err)?;
    Ok(id)
}

/// Reads a file of a mirror by its path in it.
pub type Read<'a> = dyn FnMut(&str) -> Result<Vec<u8>> + 'a;

/// What was taken over from a shard: the claims, so that one the origin withdraws can be withdrawn here.
#[derive(Default, Serialize, Deserialize)]
struct Taken {
    manifest: Option<Hash>,
    claims: BTreeMap<String, u64>,
}

/// Merges the shards of another installation. Claims keep their source, record and upstream, so a value both
/// homes have from one source is one value with one root, and values of different sources that disagree are a
/// conflict as if both had been synced here. Drawings are not taken over: the rules here make them.
pub(crate) fn pull(e: &mut Engine, read: &mut Read, makers: &[String]) -> Result<PullReport> {
    let top: Top = serde_json::from_slice(&read("manifest.json")?).map_err(err)?;
    if top.format != FORMAT {
        return Err(format!(
            "the mirror has format {}, this build reads {FORMAT}",
            top.format
        ));
    }
    if e.store
        .state("mirror", "origin")
        .is_some_and(|v| v == top.origin.as_str())
    {
        return Err("this mirror was published by this home".into());
    }
    let wanted: BTreeSet<String> = makers.iter().map(|m| zs_identity::manufacturer_slug(m)).collect();
    if let Some(m) = wanted.iter().find(|m| !top.shards.iter().any(|s| s.name == **m)) {
        return Err(format!("the mirror has no shard {m}"));
    }
    let mut report = PullReport {
        origin: top.origin.clone(),
        ..PullReport::default()
    };
    // The shared packages first: parts refer to them.
    let mut shards = top.shards;
    shards.retain(|s| wanted.is_empty() || s.name == LIBRARY || wanted.contains(&s.name));
    shards.sort_by_key(|s| (s.name != LIBRARY, s.name.clone()));
    for s in &shards {
        if !is_name(&s.name) {
            return Err(format!("`{}` is no shard name", s.name));
        }
        let ns = format!("mirror.{}", top.origin);
        let taken: Taken = e
            .store
            .state(&ns, &s.name)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        if taken.manifest.as_ref() == Some(&s.manifest) {
            report.unchanged += 1;
            continue;
        }
        let dir = format!("shards/{}", s.name);
        let manifest: Manifest =
            serde_json::from_slice(&checked(read, &format!("{dir}/manifest.json"), &s.manifest)?)
                .map_err(err)?;
        let hash = manifest.files.get("facts.jsonl").ok_or("a shard without facts")?;
        let facts = checked(read, &format!("{dir}/facts.jsonl"), hash)?;
        let facts = std::str::from_utf8(&facts)
            .map_err(err)?
            .lines()
            .map(|l| serde_json::from_str(l).map_err(err))
            .collect::<Result<Vec<Fact>>>()?;
        merge(e, read, s, &ns, &manifest, facts, taken, &mut report)?;
        report.shards += 1;
    }
    let detail = serde_json::to_value(&report).map_err(err)?;
    e.store
        .append(vec![Event::Activity {
            connection: ns_connection(&top.origin),
            kind: "mirror_pull".into(),
            detail,
        }])
        .map_err(err)?;
    Ok(report)
}

fn ns_connection(origin: &str) -> String {
    format!("mirror.{origin}")
}

fn checked(read: &mut Read, path: &str, hash: &Hash) -> Result<Vec<u8>> {
    let bytes = read(path)?;
    if Hash::of(&bytes) != *hash {
        return Err(format!(
            "{path} is not what the manifest names; it changed or is damaged"
        ));
    }
    Ok(bytes)
}

#[expect(
    clippy::too_many_arguments,
    reason = "one shard on its way in; none of them belong together"
)]
fn merge(
    e: &mut Engine,
    read: &mut Read,
    shard: &ShardView,
    ns: &str,
    manifest: &Manifest,
    facts: Vec<Fact>,
    before: Taken,
    report: &mut PullReport,
) -> Result<()> {
    let store = &e.store;
    let mut identities = Vec::new();
    let mut claims = Vec::new();
    let mut files = Vec::new();
    let mut downloads = Vec::new();
    for f in facts {
        match f {
            Fact::Identity { identity, also } => identities.push((identity, also)),
            Fact::Claim { claim } => claims.push(claim),
            Fact::File { artifact } => files.push(artifact),
            Fact::Download { observation } => downloads.push(observation),
        }
    }
    // Our reading of a source's terms counts here, not theirs; theirs only where we have none.
    let unknown = |t: &&TermsRecord| store.latest_terms(&t.id).is_none();
    let terms = manifest.terms.iter().filter(unknown);
    let terms = terms.map(|t| Event::TermsRecorded { terms: t.clone() }).collect();
    store.append(terms).map_err(err)?;

    let ids = store
        .together(|| merge_identities(e, identities, report))
        .map_err(err)??;
    let store = &e.store;
    let here = |id: &Id| {
        ids.get(id)
            .cloned()
            .or_else(|| store.resolve(id))
            .unwrap_or_else(|| id.clone())
    };

    let mut events = vec![Event::ChangeSet(ChangeSet {
        id: 0,
        author: "zs mirror".into(),
        reason: format!("shard {} of {}", shard.name, report.origin),
        time: zs_model::now(),
    })];
    let mut taken = Taken {
        manifest: Some(shard.manifest.clone()),
        claims: BTreeMap::new(),
    };
    let mut added = Vec::new();
    let own = store.state("mirror", "origin");
    let own_reviewers = own.and_then(|v| v.as_str().map(reviewers));
    for mut c in claims {
        c.subject = here(&c.subject);
        if c.property.starts_with("rel.")
            && let Some(t) = c.value.as_text()
        {
            c.value = Value::text(here(&Id(t.to_owned())).as_str());
        }
        c.terms = current_ref(store, &c.terms.id);
        if store.may_keep([&c.terms]).is_err() {
            report.refused += 1;
            continue;
        }
        // Our own reviews on their way back.
        if c.route == Route::Review && c.upstream == own_reviewers {
            c.upstream = None;
        }
        let key = statement(&c);
        if let Some(id) = before.claims.get(&key) {
            taken.claims.insert(key, *id);
            continue;
        }
        let known = store.claims_of(&c.subject, &[&c.property]);
        let same = known.iter().any(|k| statement(k) == key);
        let newer = !is_list(&c.property)
            && known
                .iter()
                .any(|k| same_place(k, &c) && k.recorded >= c.recorded);
        if same || newer {
            continue;
        }
        added.push(key);
        events.push(Event::ClaimAdded { claim: c });
    }
    for (key, id) in &before.claims {
        if !taken.claims.contains_key(key) && !store.is_retracted(*id) {
            report.withdrawn += 1;
            events.push(Event::ClaimRetracted {
                claim: *id,
                reason: "no longer in the shard it came from".into(),
            });
        }
    }
    for mut a in files {
        a.subject = a.subject.as_ref().map(&here);
        a.terms = a.terms.iter().map(|t| current_ref(store, &t.id)).collect();
        let known = a.subject.as_ref().is_some_and(|s| {
            store
                .files_of(s, Some(a.kind))
                .iter()
                .any(|k| k.hash == a.hash && k.origin == a.origin)
        });
        if known || store.may_keep(&a.terms).is_err() {
            continue;
        }
        let bytes = checked(read, &format!("artifacts/{}", a.hash.hex()), &a.hash)?;
        store.put_observed(&bytes).map_err(err)?;
        report.files += 1;
        events.push(Event::ArtifactAdded { artifact: a });
    }
    for mut o in downloads {
        let Seen::Fetched { artifact } = &mut o.seen else {
            continue;
        };
        artifact.terms = artifact.terms.iter().map(|t| current_ref(store, &t.id)).collect();
        let settled = store
            .observation(&o.connection, &o.locator)
            .is_some_and(|k| k.is_settled());
        if settled || store.may_keep(&artifact.terms).is_err() {
            continue;
        }
        let bytes = checked(
            read,
            &format!("artifacts/{}", artifact.hash.hex()),
            &artifact.hash,
        )?;
        store.put_observed(&bytes).map_err(err)?;
        report.files += 1;
        events.push(Event::Observed { observation: o });
    }
    let entries = store.append(events).map_err(err)?;
    let numbers = entries.iter().filter_map(|x| match &x.event {
        Event::ClaimAdded { claim } => Some(claim.id),
        _ => None,
    });
    report.claims += added.len();
    taken.claims.extend(added.into_iter().zip(numbers));
    store
        .append(vec![Event::State {
            ns: ns.to_owned(),
            key: shard.name.clone(),
            value: serde_json::to_value(&taken).map_err(err)?,
        }])
        .map_err(err)?;
    Ok(())
}

/// Finds or creates the identities of a shard; returns under which id each of theirs is known here.
fn merge_identities(
    e: &Engine,
    mut identities: Vec<(Identity, Vec<Id>)>,
    report: &mut PullReport,
) -> Result<HashMap<Id, Id>> {
    let store = &e.store;
    let mut ids: HashMap<Id, Id> = HashMap::new();
    // Parents before their children: parts before order codes, a package before the drawings of it.
    let kind = |i: &Identity| EntityKind::ALL.iter().position(|k| *k == i.kind);
    identities.sort_by_key(|(i, _)| (kind(i), i.parents.len(), i.id.clone()));
    for (theirs, also) in identities {
        let mut events = Vec::new();
        // The same id is the same key it was minted from, whatever either side added later.
        let known = store.identity(&theirs.id).map(|i| i.id.clone());
        let resolution = match known {
            Some(id) => zs_identity::Resolution::Known(id),
            None => zs_identity::resolve(store, &theirs.keys).map_err(err)?,
        };
        let id = match resolution {
            zs_identity::Resolution::Known(id) => {
                let free = |k: &&Key| store.lookup(k).is_none();
                for key in theirs.keys.iter().filter(free) {
                    events.push(Event::KeyAdded {
                        id: id.clone(),
                        key: key.clone(),
                    });
                }
                if id != theirs.id && store.identity_raw(&theirs.id).is_none() {
                    events.push(Event::AliasAdded {
                        alias: theirs.id.clone(),
                        id: id.clone(),
                    });
                }
                id
            }
            zs_identity::Resolution::New { candidates } => {
                report.identities += 1;
                events.push(Event::IdentityCreated {
                    identity: Identity {
                        parents: vec![],
                        status: IdentityStatus::Active,
                        ..theirs.clone()
                    },
                });
                for (b, score, reason, advice) in candidates {
                    report.candidates += 1;
                    let candidate = Candidate {
                        a: theirs.id.clone(),
                        b,
                        score,
                        reason,
                        advice,
                        resolved: None,
                    };
                    events.push(Event::CandidateFound { candidate });
                }
                theirs.id.clone()
            }
        };
        let has = store.identity(&id).map(|i| i.parents.clone()).unwrap_or_default();
        for x in &theirs.parents {
            let parent = ids
                .get(x)
                .cloned()
                .or_else(|| store.resolve(x))
                .unwrap_or_else(|| x.clone());
            let known = has.iter().any(|h| store.resolve(h).as_ref() == Some(&parent));
            if parent != id && !known {
                events.push(Event::ParentAdded {
                    id: id.clone(),
                    parent,
                });
            }
        }
        for a in also {
            match store.identity_raw(&a) {
                None if store.resolve(&a).as_ref() != Some(&id) => {
                    events.push(Event::AliasAdded {
                        alias: a,
                        id: id.clone(),
                    });
                }
                // Merged there and two things here: a decision about identity is a person's.
                Some(i) if i.status == IdentityStatus::Active && i.id != id => {
                    let decided = store.candidates_of(&a).iter().any(|c| c.a == id || c.b == id);
                    if !decided {
                        report.candidates += 1;
                        events.push(Event::CandidateFound {
                            candidate: Candidate {
                                a,
                                b: id.clone(),
                                score: 0.8,
                                reason: format!("merged in the installation {}", report.origin),
                                advice: "review".into(),
                                resolved: None,
                            },
                        });
                    }
                }
                _ => {}
            }
        }
        store.append(events).map_err(err)?;
        ids.insert(theirs.id, id);
    }
    Ok(ids)
}
