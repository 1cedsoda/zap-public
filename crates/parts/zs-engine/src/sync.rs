//! The sync pipeline: list a connection, compare every record's
//! fingerprint with the last sync, and for new or changed records resolve identities, write claims for
//! changed facts, store inline files and record locators for the rest. Nothing is deleted: a key that
//! disappeared is reported as gone.

use crate::mentions::Listed;
use crate::util::*;
use crate::view::SyncReport;
use crate::{Engine, Result};
use serde_json::json;
use std::collections::{BTreeSet, HashMap};
use zs_connect::{Capability, Descriptor, Fact, Latency, ListScope, Provider, Record, Target};
use zs_identity::{OUTLINE, PACKAGE_NAME, Resolution, mpn};
use zs_model::{
    Artifact, Claim, EntityKind, Hash, Id, Identity, IdentityStatus, Key, Route, Scope, SourceRef, TermsRef,
    Value,
};
use zs_store::{Candidate, ChangeSet, Entry, Event, Reads, Store, must};

/// State of the connections whose whole catalogue is taken in. It stays: a later sync that lists only what is known
/// would report the rest as gone.
const CATALOGUE: &str = "catalogue";

/// Takes in every part a library names, now and at each later sync.
pub(crate) fn sync_catalogue(engine: &mut Engine, connection: &str) -> Result<SyncReport> {
    engine
        .provider_index(connection)
        .ok_or_else(|| format!("unknown connection {connection}"))?;
    if engine.store.state(CATALOGUE, connection).is_none() {
        let state = Event::State {
            ns: CATALOGUE.into(),
            key: connection.into(),
            value: json!(true),
        };
        engine.store.append(vec![state]).map_err(err)?;
    }
    listed(engine, connection, true)
}

pub(crate) fn sync(engine: &mut Engine, connection: &str) -> Result<SyncReport> {
    listed(engine, connection, true)
}

pub(crate) fn sync_changes(engine: &mut Engine, connection: &str) -> Result<SyncReport> {
    listed(engine, connection, false)
}

fn listed(engine: &mut Engine, connection: &str, full: bool) -> Result<SyncReport> {
    let idx = engine
        .provider_index(connection)
        .ok_or_else(|| format!("unknown connection {connection}"))?;
    let d = engine.providers[idx].descriptor();
    let scope = scope_for(engine, &d);
    let records = match engine.providers[idx].list(&scope) {
        Ok(r) => r,
        Err(e) => {
            let detail = json!({ "error": e.to_string() });
            let _ = engine.store.append(vec![Event::Activity {
                connection: d.id.clone(),
                kind: "sync_failed".into(),
                detail,
            }]);
            return Err(e.to_string());
        }
    };
    run(engine, &d, records, full)
}

pub(crate) fn fetch_part(engine: &mut Engine, connection: &str, key: &str) -> Result<SyncReport> {
    let idx = engine
        .provider_index(connection)
        .ok_or_else(|| format!("unknown connection {connection}"))?;
    let d = engine.providers[idx].descriptor();
    let record = engine.providers[idx]
        .fetch(key)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("{connection} has no record {key}"))?;
    let scope = scope_of_record(&record);
    let mut report = run(engine, &d, vec![record], false)?;
    if scope.mpns.is_empty() && scope.packages.is_empty() {
        return Ok(report);
    }
    // Library-shaped sources only; mirrors (`upstream_of_all`) would just repeat the fetched record.
    for i in 0..engine.providers.len() {
        let od = engine.providers[i].descriptor();
        if i == idx
            || od.latency != Latency::Offline
            || od.upstream_of_all.is_some()
            || !od.capabilities.contains(&Capability::List)
        {
            continue;
        }
        let listed = engine.providers[i].list(&scope).map_err(|e| e.to_string());
        match listed.and_then(|records| run(engine, &od, records, false)) {
            Ok(r) => {
                report.listed += r.listed;
                report.new += r.new;
                report.changed += r.changed;
                report.unchanged += r.unchanged;
                report.identities_created += r.identities_created;
                report.claims_written += r.claims_written;
                report.artifacts_written += r.artifacts_written;
                report.candidates += r.candidates;
                report
                    .errors
                    .extend(r.errors.into_iter().map(|e| format!("{}: {e}", od.id)));
            }
            Err(e) => report.errors.push(format!("{}: {e}", od.id)),
        }
    }
    Ok(report)
}

/// The MPN and package a fetched record names, as the scope of the library sources to pull for it.
fn scope_of_record(r: &Record) -> ListScope {
    let mpns = r
        .facts
        .iter()
        .filter(|f| f.property == "mpn")
        .filter_map(|f| f.value.as_text().map(str::to_owned))
        .collect();
    let packages = r
        .links
        .iter()
        .filter(|l| l.relation == "package")
        .flat_map(|l| {
            l.keys
                .iter()
                .filter(|k| k.namespace == "package")
                .map(|k| k.value.clone())
        })
        .collect();
    ListScope {
        keywords: vec![],
        mpns,
        mentions: vec![],
        packages,
        ..ListScope::default()
    }
}

/// Seeded connections list their keywords; the others list what the store already knows.
fn scope_for(engine: &Engine, d: &Descriptor) -> ListScope {
    if let Some(s) = engine.config.seeds.scope(&d.id) {
        return s;
    }
    let p = &engine.store;
    let mut mpns = BTreeSet::new();
    for i in p.identities(EntityKind::Part) {
        if let Some((_, n)) = golden(p, &i.id) {
            mpns.insert(n);
        }
    }
    let mut packages = BTreeSet::new();
    for i in p.identities(EntityKind::Package) {
        packages.extend(package_names_of(p, &i.id));
    }
    ListScope {
        keywords: vec![],
        mpns: mpns.into_iter().collect(),
        mentions: crate::mentions::plausible_numbers(engine),
        packages: packages.into_iter().collect(),
        per_keyword: 0,
        catalogue: p.state(CATALOGUE, &d.id).is_some(),
    }
}

/// Records written in one transaction. Other writers wait that long.
const TOGETHER: usize = 200;
struct Syncer<'a> {
    store: &'a Store,
    d: &'a Descriptor,
    terms: TermsRef,
    ns: String,
    change_set: Option<u64>,
    report: SyncReport,
    /// Parts the source said something new about.
    touched: BTreeSet<Id>,
    /// Those of them that did not exist before.
    listed: Vec<Listed>,
    new_symbols: bool,
    /// The key of the record being written, the `source.record` of its claims.
    key: String,
}

/// Identity events of one record before they are appended; created identities are `$n` placeholders.
#[derive(Default)]
struct Batch {
    events: Vec<Event>,
    created: usize,
    local: HashMap<Key, Id>,
}

fn run(engine: &mut Engine, d: &Descriptor, records: Vec<Record>, full: bool) -> Result<SyncReport> {
    if !d.terms.licence.may_store() {
        return Err(format!(
            "the terms of {} allow live offers only, nothing to sync",
            d.id
        ));
    }
    let terms = current_ref(&engine.store, &d.terms.id);
    let mut s = Syncer {
        store: &engine.store,
        d,
        terms,
        ns: format!("sync.{}", d.id),
        change_set: None,
        touched: BTreeSet::new(),
        listed: vec![],
        new_symbols: false,
        report: SyncReport {
            connection: d.id.clone(),
            listed: records.len(),
            ..Default::default()
        },
        key: String::new(),
    };
    let mut listed = BTreeSet::new();
    for some in records.chunks(TOGETHER) {
        let store = s.store;
        store.cache().indexing(true).map_err(err)?;
        store
            .together(|| {
                for r in some {
                    // A listing may name one record twice (a LibrePCB device under two parts); the first
                    // counts.
                    if !listed.insert(r.key.clone()) {
                        s.report.listed -= 1;
                        continue;
                    }
                    if let Err(e) = s.record(r) {
                        s.report.errors.push(format!("{}: {e}", r.key));
                    }
                }
            })
            .map_err(err)?;
    }
    if full {
        s.gone(&listed)?;
    }
    s.link_symbols()?;
    let Syncer {
        report,
        touched,
        listed,
        new_symbols,
        ..
    } = s;
    crate::mentions::after_sync(engine, &d.id, &listed, new_symbols)?;
    let touched: Vec<Id> = touched.into_iter().collect();
    crate::discover::packages_of(engine, &touched)?;

    let detail = serde_json::to_value(&report).map_err(err)?;
    engine
        .store
        .append(vec![Event::Activity {
            connection: d.id.clone(),
            kind: "sync".into(),
            detail,
        }])
        .map_err(err)?;
    // Here and not at the next search: who syncs waits anyway.
    crate::index::refresh(engine)?;
    engine.store.cache().indexing(false).map_err(err)?;
    Ok(report)
}

fn created_ids(entries: &[Entry]) -> Vec<Id> {
    entries
        .iter()
        .filter_map(|e| match &e.event {
            Event::IdentityCreated { identity } => Some(identity.id.clone()),
            _ => None,
        })
        .collect()
}

impl Syncer<'_> {
    fn change_set(&mut self) -> Result<u64> {
        if let Some(id) = self.change_set {
            return Ok(id);
        }
        let cs = ChangeSet {
            id: 0,
            author: "zs sync".into(),
            reason: format!("sync {}", self.d.id),
            time: zs_model::now(),
        };
        let entries = self.store.append(vec![Event::ChangeSet(cs)]).map_err(err)?;
        let id = entries
            .iter()
            .find_map(|e| match &e.event {
                Event::ChangeSet(c) => Some(c.id),
                _ => None,
            })
            .ok_or("change set not assigned")?;
        self.change_set = Some(id);
        Ok(id)
    }

    fn record(&mut self, r: &Record) -> Result<()> {
        let fp = r.fingerprint();
        let prev = self.store.state(&self.ns, &r.key);
        let prev_gone = prev.as_ref().is_some_and(|v| v["gone"] == true);
        if prev.as_ref().and_then(|v| v["fingerprint"].as_str()) == Some(fp.0.as_str()) && !prev_gone {
            self.report.unchanged += 1;
            return Ok(());
        }
        if prev.is_some() {
            self.report.changed += 1;
        } else {
            self.report.new += 1;
        }
        let cs = self.change_set()?;
        self.key = r.key.clone();

        // Identities first, so claims and artifacts can name real ids.
        let mut b = Batch::default();
        let parent = r
            .parent
            .as_ref()
            .map(|p| self.identity(&mut b, p.entity, &p.label, &p.keys, None));
        let own = self.identity(&mut b, r.entity, &r.label, &r.keys, parent.as_ref());
        let links: Vec<Option<Id>> = r.links.iter().map(|l| self.link_target(&mut b, l)).collect();
        let entries = self.store.append(b.events).map_err(err)?;
        let created = created_ids(&entries);
        for e in &entries {
            match &e.event {
                Event::IdentityCreated { identity } if identity.kind == EntityKind::Part => {
                    self.listed.push(Listed {
                        part: identity.id.clone(),
                        record: r.key.clone(),
                        is_order: r.entity == EntityKind::Orderable,
                    });
                }
                Event::CandidateFound { .. } => self.report.candidates += 1,
                _ => {}
            }
        }
        self.report.identities_created += created.len();
        let real = |id: &Id| -> Id {
            match id.0.strip_prefix('$').and_then(|n| n.parse::<usize>().ok()) {
                Some(n) => created.get(n).cloned().unwrap_or_else(|| id.clone()),
                None => id.clone(),
            }
        };
        let own = real(&own);
        let parent = parent.as_ref().map(&real);
        let links: Vec<Option<Id>> = links.iter().map(|l| l.as_ref().map(&real)).collect();
        match r.entity {
            EntityKind::Symbol => self.new_symbols = true,
            EntityKind::Part => drop(self.touched.insert(own.clone())),
            _ => self.touched.extend(parent.clone()),
        }
        let subject_of = |t: Target| match t {
            Target::Parent => parent.clone().unwrap_or_else(|| own.clone()),
            Target::Own => own.clone(),
        };

        // Inline files before claims: the record counts as synced only when its files are stored.
        for f in &r.files {
            let Some(bytes) = &f.bytes else { continue };
            let subject = subject_of(f.target);
            let hash = Hash::of(bytes);
            if self
                .store
                .files_of(&subject, Some(f.kind))
                .iter()
                .any(|a| a.hash == hash && a.origin == self.d.id)
            {
                continue;
            }
            let meta = Artifact {
                hash: Hash(String::new()),
                kind: f.kind,
                media_type: f.media_type.clone(),
                subject: Some(subject),
                origin: self.d.id.clone(),
                inputs: vec![],
                terms: vec![self.terms.clone()],
                scope: Scope::Public,
                created: zs_model::now(),
                size: 0,
                labels: vec![f.name.clone()],
            };
            self.store.put_artifact(bytes, meta).map_err(err)?;
            self.report.artifacts_written += 1;
        }

        let mut ev = Vec::new();
        for f in &r.facts {
            if !zs_schema::is_known(&f.property) {
                self.report.errors.push(format!(
                    "{}: {:?} is not in the property registry",
                    r.key, f.property
                ));
                continue;
            }
            let upstream = f.upstream.clone().or_else(|| self.d.upstream_of_all.clone());
            if let Some(c) = self.claim(&subject_of(f.target), f, upstream, cs) {
                ev.push(Event::ClaimAdded { claim: c });
            }
        }
        for (l, t) in r.links.iter().zip(&links) {
            let Some(t) = t else { continue };
            let fact = Fact::own(&format!("rel.{}", l.relation), Value::text(t.as_str()));
            if let Some(c) = self.claim(&own, &fact, self.d.upstream_of_all.clone(), cs) {
                ev.push(Event::ClaimAdded { claim: c });
            }
        }
        for f in &r.files {
            let (None, Some(loc)) = (&f.bytes, &f.locator) else {
                continue;
            };
            let subject = subject_of(f.target);
            let property = format!("locator.{}", f.kind.name());
            let value = Value::text(format!("{}|{loc}", self.d.id));
            let known = self
                .store
                .claims_of(&subject, &[&property])
                .iter()
                .any(|c| c.source.connection == self.d.id && c.value == value);
            if known {
                continue;
            }
            let upstream = f.upstream.clone().or_else(|| self.d.upstream_of_all.clone());
            ev.push(Event::ClaimAdded {
                claim: self.new_claim(&subject, &property, value, vec![], upstream, cs),
            });
        }
        if r.entity == EntityKind::Symbol
            && let Some(name) = r
                .facts
                .iter()
                .find(|f| f.property == "names_part")
                .and_then(|f| f.value.as_text())
        {
            let n = self.link_candidates(&own, name, &mut ev);
            self.report.candidates += n;
        }
        self.report.claims_written += ev
            .iter()
            .filter(|e| matches!(e, Event::ClaimAdded { .. }))
            .count();
        ev.push(Event::State {
            ns: self.ns.clone(),
            key: r.key.clone(),
            value: json!({ "fingerprint": fp, "id": own }),
        });
        self.store.append(ev).map_err(err)?;
        Ok(())
    }

    fn new_claim(
        &self,
        subject: &Id,
        property: &str,
        value: Value,
        conditions: Vec<zs_model::Condition>,
        upstream: Option<String>,
        cs: u64,
    ) -> Claim {
        Claim {
            id: 0,
            subject: subject.clone(),
            property: property.to_owned(),
            value,
            source: SourceRef {
                connection: self.d.id.clone(),
                record: self.key.clone(),
            },
            upstream,
            route: Route::Import,
            evidence: vec![],
            confidence: self.d.trust,
            conditions,
            valid_from: None,
            recorded: zs_model::now(),
            change_set: cs,
            terms: self.terms.clone(),
            scope: Scope::Public,
            rule: None,
        }
    }

    /// A claim for a fact, unless the latest claim of this connection on the property already says it.
    fn claim(&self, subject: &Id, f: &Fact, upstream: Option<String>, cs: u64) -> Option<Claim> {
        let same = self
            .store
            .claims_of(subject, &[&f.property])
            .into_iter()
            .filter(|c| c.source.connection == self.d.id && c.conditions == f.conditions)
            .max_by_key(|c| c.id)
            .is_some_and(|c| c.value == f.value && c.upstream == upstream);
        if same {
            return None;
        }
        Some(self.new_claim(
            subject,
            &f.property,
            f.value.clone(),
            f.conditions.clone(),
            upstream,
            cs,
        ))
    }

    /// Resolve keys to an identity, creating it (with candidates for near misses) when unknown.
    fn identity(
        &mut self,
        b: &mut Batch,
        kind: EntityKind,
        label: &str,
        keys: &[Key],
        parent: Option<&Id>,
    ) -> Id {
        for k in keys {
            if let Some(id) = b.local.get(k) {
                return id.clone();
            }
        }
        let p = self.store;
        let id = match must(zs_identity::resolve(p, keys)) {
            Resolution::Known(id) => {
                for k in keys {
                    if p.lookup(k).is_none() {
                        b.events.push(Event::KeyAdded {
                            id: id.clone(),
                            key: k.clone(),
                        });
                    }
                }
                if let Some(par) = parent {
                    let has = p.identity(&id).is_some_and(|i| i.parents.contains(par));
                    if !has && par != &id {
                        b.events.push(Event::ParentAdded {
                            id: id.clone(),
                            parent: par.clone(),
                        });
                    }
                }
                id
            }
            Resolution::New { candidates } => {
                let ph = Id(format!("${}", b.created));
                b.created += 1;
                b.events.push(Event::IdentityCreated {
                    identity: Identity {
                        id: Id(String::new()),
                        kind,
                        label: label.to_owned(),
                        keys: keys.to_vec(),
                        status: IdentityStatus::Active,
                        parents: parent.into_iter().cloned().collect(),
                    },
                });
                for (other, score, reason, advice) in candidates {
                    b.events.push(Event::CandidateFound {
                        candidate: Candidate {
                            a: ph.clone(),
                            b: other,
                            score,
                            reason,
                            advice,
                            resolved: None,
                        },
                    });
                }
                ph
            }
        };
        for k in keys {
            b.local.insert(k.clone(), id.clone());
        }
        id
    }

    /// The identity a link points at; created from its own keys when unknown, under the package its outline
    /// and name keys mean. A link with only those means the package itself.
    fn link_target(&mut self, b: &mut Batch, l: &zs_connect::Link) -> Option<Id> {
        let of_package = |k: &Key| k.namespace == OUTLINE || k.namespace == PACKAGE_NAME;
        let own = l.keys.iter().take_while(|k| !of_package(k)).count();
        if own == 0 {
            l.keys.first()?;
            return Some(self.identity(b, l.entity, &l.label, &l.keys, None));
        }
        let (keys, package) = l.keys.split_at(own);
        for k in keys {
            if let Some(id) = b.local.get(k).cloned().or_else(|| self.store.lookup(k)) {
                return Some(id);
            }
        }
        // The readable name labels the package, the outline key identifies it.
        let label = package.iter().find(|k| k.namespace == PACKAGE_NAME);
        let parent = label.map(|k| self.identity(b, EntityKind::Package, &k.value, package, None));
        Some(self.identity(b, l.entity, &l.label, keys, parent.as_ref()))
    }

    /// `link` candidates from a symbol to every part whose number it names, unless already recorded.
    fn link_candidates(&self, symbol: &Id, name: &str, ev: &mut Vec<Event>) -> usize {
        let named = must(self.store.facts().named("mpn", &mpn(name)));
        let parts = named.iter().filter_map(|(key, id)| {
            let (_, number) = key.value.split_once('/')?;
            zs_connect::providers::kicad::names_part(name, number).then_some((id, number))
        });
        let before = ev.len();
        for (part, number) in parts {
            self.link(symbol, name, part, number, ev);
        }
        ev.len() - before
    }

    fn link(&self, symbol: &Id, name: &str, part: &Id, number: &str, ev: &mut Vec<Event>) {
        let known = self
            .store
            .candidates_of(symbol)
            .iter()
            .any(|c| (&c.a == symbol && &c.b == part) || (&c.a == part && &c.b == symbol))
            || ev.iter().any(|e| {
                matches!(e, Event::CandidateFound { candidate } if &candidate.a == symbol && &candidate.b == part)
            });
        if !known {
            ev.push(Event::CandidateFound {
                candidate: Candidate {
                    a: symbol.clone(),
                    b: part.clone(),
                    score: 0.6,
                    reason: format!("symbol {name} names part number {number}"),
                    advice: "link".into(),
                    resolved: None,
                },
            });
        }
    }

    /// Parts that arrived after a symbol was synced still get their link, whoever brought them: everything
    /// the log says since the last time this ran is looked at, once.
    fn link_symbols(&mut self) -> Result<()> {
        const PLACE: (&str, &str) = ("links", "symbols");
        const FAR: u64 = 200_000;
        let p = self.store;
        let symbols: Vec<(Id, String)> = p
            .identities(EntityKind::Symbol)
            .iter()
            .filter_map(|s| Some((s.id.clone(), text(p, &s.id, "names_part")?)))
            .collect();
        let done = p
            .state(PLACE.0, PLACE.1)
            .and_then(|v| v["head"].as_u64())
            .unwrap_or(0);
        // The log of a store that was filled otherwise can be far longer than the list of symbols.
        let from_symbols = p.head() - done > FAR;
        let parts: Vec<(Id, String)> = if from_symbols || symbols.is_empty() {
            vec![]
        } else {
            let touched = p.touched_since(done).map_err(err)?.ids.into_iter();
            touched
                .filter_map(|id| Some((id.clone(), golden(p, &id)?.1)))
                .collect()
        };
        if parts.is_empty() && !from_symbols {
            return Ok(());
        }
        let mut by_name: HashMap<String, Vec<(Id, String)>> = HashMap::new();
        let mut ev = Vec::new();
        for (id, name) in symbols {
            if from_symbols {
                self.link_candidates(&id, &name, &mut ev);
            }
            by_name.entry(mpn(&name)).or_default().push((id, name));
        }
        for (part, number) in &parts {
            // A symbol's name is the beginning of the number it stands for.
            for end in number.char_indices().map(|(i, c)| i + c.len_utf8()) {
                for (symbol, name) in by_name.get(&number[..end]).into_iter().flatten() {
                    if zs_connect::providers::kicad::names_part(name, number) {
                        self.link(symbol, name, part, number, &mut ev);
                    }
                }
            }
        }
        self.report.candidates += ev.len();
        p.append(ev).map_err(err)?;
        p.append(vec![Event::State {
            ns: PLACE.0.into(),
            key: PLACE.1.into(),
            value: json!({ "head": p.head() }),
        }])
        .map_err(err)?;
        Ok(())
    }
    fn gone(&mut self, listed: &BTreeSet<String>) -> Result<()> {
        let mut ev = Vec::new();
        for (key, mut v) in self.store.facts().state_ns(&self.ns).map_err(err)? {
            if listed.contains(&key) || v["gone"] == true {
                continue;
            }
            v["gone"] = json!(true);
            ev.push(Event::State {
                ns: self.ns.clone(),
                key,
                value: v,
            });
            self.report.gone += 1;
        }
        if !ev.is_empty() {
            let keys: Vec<String> = ev
                .iter()
                .filter_map(|e| match e {
                    Event::State { key, .. } => Some(key.clone()),
                    _ => None,
                })
                .collect();
            ev.push(Event::Activity {
                connection: self.d.id.clone(),
                kind: "gone".into(),
                detail: json!({ "keys": keys }),
            });
        }
        self.store.append(ev).map_err(err)?;
        Ok(())
    }
}
