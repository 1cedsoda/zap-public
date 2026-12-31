//! The facts store in SQL, written once for every database: a log table and projection tables that change in
//! the same transaction. A [`Driver`] supplies the connection. Statements use `?1` placeholders and only
//! what SQLite and Postgres share.

use crate::{Candidate, ChangeSet, Entry, Event, FactCounts, FactStore, Observation, Result, StoreError};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::cell::Cell;
use std::collections::BTreeSet;
use zs_model::{
    Artifact, ArtifactKind, Claim, EntityKind, Hash, Id, Identity, IdentityStatus, Key, Route, Scope,
    TermsRecord, TermsRef, Time,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Null,
    Int(i64),
    Text(String),
}

impl Val {
    fn int(&self) -> i64 {
        match self {
            Val::Int(n) => *n,
            _ => 0,
        }
    }
    fn text(&self) -> &str {
        match self {
            Val::Text(s) => s,
            _ => "",
        }
    }
}

impl From<&str> for Val {
    fn from(s: &str) -> Val {
        Val::Text(s.to_owned())
    }
}
impl From<String> for Val {
    fn from(s: String) -> Val {
        Val::Text(s)
    }
}
impl From<&Id> for Val {
    fn from(id: &Id) -> Val {
        Val::Text(id.0.clone())
    }
}
impl From<&Hash> for Val {
    fn from(h: &Hash) -> Val {
        Val::Text(h.0.clone())
    }
}
impl From<u64> for Val {
    fn from(n: u64) -> Val {
        Val::Int(n as i64)
    }
}
impl<T: Into<Val>> From<Option<T>> for Val {
    fn from(v: Option<T>) -> Val {
        v.map_or(Val::Null, Into::into)
    }
}

macro_rules! vals {
    ($($v:expr),* $(,)?) => { &[$($crate::sql::Val::from($v)),*] };
}
pub(crate) use vals;

pub type Row = Vec<Val>;

/// One database connection.
pub trait Driver: Send {
    /// The text column type. It must compare bytewise, or a prefix range over keys would miss rows.
    const TEXT: &'static str;

    fn query(&self, sql: &str, params: &[Val]) -> Result<Vec<Row>>;
    fn execute(&self, sql: &str, params: &[Val]) -> Result<()>;
    fn batch(&self, sql: &str) -> Result<()>;
    /// Begin a transaction that only one process can hold while the tables may not exist yet.
    fn begin_setup(&self) -> Result<()>;
    /// Begin the transaction of a writer: the lock under which ids are assigned. Readers go on.
    fn begin_write(&self) -> Result<()>;
    /// Begins or commits the transaction of a group of appends.
    fn group(&self, on: bool) -> Result<()> {
        if on {
            self.begin_write()
        } else {
            self.batch("COMMIT")
        }
    }
}

/// 2: a claim points at its log entry instead of repeating it, keys have a name. The log is the same, so an
/// older store is brought up to date by filling the projections again.
const SCHEMA_VERSION: i64 = 2;

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS log (seq BIGINT PRIMARY KEY, time TEXT NOT NULL, topic TEXT, event TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS log_topic ON log (topic, seq);
CREATE TABLE IF NOT EXISTS meta (k TEXT PRIMARY KEY, v BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS identities (id TEXT PRIMARY KEY, kind TEXT NOT NULL, active BIGINT NOT NULL, redirect TEXT, body TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS identities_kind ON identities (kind, active, id);
CREATE INDEX IF NOT EXISTS identities_redirect ON identities (redirect);
CREATE TABLE IF NOT EXISTS aliases (alias TEXT PRIMARY KEY, id TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS aliases_id ON aliases (id);
CREATE TABLE IF NOT EXISTS parents (parent TEXT NOT NULL, child TEXT NOT NULL, PRIMARY KEY (parent, child));
CREATE TABLE IF NOT EXISTS keys (ns TEXT NOT NULL, value TEXT NOT NULL, name TEXT NOT NULL, id TEXT NOT NULL, PRIMARY KEY (ns, value));
CREATE INDEX IF NOT EXISTS keys_name ON keys (ns, name);
CREATE TABLE IF NOT EXISTS claims (id BIGINT PRIMARY KEY, subject TEXT NOT NULL, property TEXT NOT NULL, connection TEXT NOT NULL, route TEXT NOT NULL, live BIGINT NOT NULL, seq BIGINT NOT NULL);
CREATE INDEX IF NOT EXISTS claims_subject ON claims (subject, property);
CREATE INDEX IF NOT EXISTS claims_route ON claims (route, connection);
CREATE TABLE IF NOT EXISTS retractions (claim BIGINT PRIMARY KEY, reason TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS artifacts (seq BIGINT PRIMARY KEY, hash TEXT NOT NULL, subject TEXT, kind TEXT NOT NULL, body TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS artifacts_hash ON artifacts (hash);
CREATE INDEX IF NOT EXISTS artifacts_subject ON artifacts (subject, kind);
CREATE TABLE IF NOT EXISTS observations (connection TEXT NOT NULL, locator TEXT NOT NULL, hash TEXT, body TEXT NOT NULL, PRIMARY KEY (connection, locator));
CREATE INDEX IF NOT EXISTS observations_hash ON observations (hash);
CREATE TABLE IF NOT EXISTS terms (id TEXT NOT NULL, version BIGINT NOT NULL, body TEXT NOT NULL, PRIMARY KEY (id, version));
CREATE TABLE IF NOT EXISTS candidates (lo TEXT NOT NULL, hi TEXT NOT NULL, n BIGINT NOT NULL, body TEXT NOT NULL, PRIMARY KEY (lo, hi));
CREATE INDEX IF NOT EXISTS candidates_hi ON candidates (hi);
CREATE TABLE IF NOT EXISTS state (ns TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY (ns, key));
CREATE TABLE IF NOT EXISTS change_sets (id BIGINT PRIMARY KEY, body TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS activities (seq BIGINT PRIMARY KEY, connection TEXT NOT NULL, kind TEXT NOT NULL, detail TEXT NOT NULL);
";

/// Everything but `log` and `meta`: what [`FactStore::rebuild`] empties and refills.
const PROJECTIONS: [&str; 14] = [
    "identities",
    "aliases",
    "parents",
    "keys",
    "claims",
    "retractions",
    "artifacts",
    "observations",
    "terms",
    "candidates",
    "state",
    "change_sets",
    "activities",
    "meta",
];

fn json<T: Serialize>(v: &T) -> Result<String> {
    serde_json::to_string(v).map_err(|e| StoreError::Invalid(e.to_string()))
}

fn parse<T: DeserializeOwned>(v: &Val) -> Result<T> {
    serde_json::from_str(v.text()).map_err(|e| StoreError::Corrupt(e.to_string()))
}

fn route_name(r: Route) -> String {
    format!("{r:?}").to_lowercase()
}

/// The smallest string above every string that starts with `prefix`.
fn after_prefix(prefix: &str) -> String {
    format!("{prefix}\u{10FFFF}")
}

fn topic(ns: &str, key: &str) -> String {
    format!("{ns}/{key}")
}

pub struct SqlFacts<D> {
    db: D,
    grouped: Cell<bool>,
}

impl<D: Driver> SqlFacts<D> {
    pub fn new(db: D) -> Result<SqlFacts<D>> {
        let s = SqlFacts {
            db,
            grouped: Cell::new(false),
        };
        let known = s.db.query("SELECT v FROM meta WHERE k = 'schema'", &[]);
        match known.as_deref() {
            Ok([row]) if row[0].int() == SCHEMA_VERSION => return Ok(s),
            Ok([row]) if row[0].int() < SCHEMA_VERSION => {
                s.db.begin_setup()?;
                s.finish(s.upgrade())?;
                return Ok(s);
            }
            Ok([row]) => {
                return Err(StoreError::Invalid(format!(
                    "the facts have schema {}, this build reads {SCHEMA_VERSION}",
                    row[0].int()
                )));
            }
            _ => {}
        }
        s.db.begin_setup()?;
        s.finish(s.create())?;
        Ok(s)
    }

    fn create(&self) -> Result<()> {
        self.db.batch(&TABLES.replace("TEXT", D::TEXT))?;
        self.db.execute(
            "INSERT INTO meta (k, v) VALUES ('schema', ?1) ON CONFLICT (k) DO NOTHING",
            vals![SCHEMA_VERSION as u64],
        )
    }

    /// Another process may have done it while this one waited for the lock.
    fn upgrade(&self) -> Result<()> {
        if self.meta("schema")? == SCHEMA_VERSION as u64 {
            return Ok(());
        }
        for table in PROJECTIONS {
            self.db.batch(&format!("DROP TABLE IF EXISTS {table}"))?;
        }
        self.create()?;
        self.replay()
    }
    /// Commits what succeeded, rolls back what did not.
    fn finish<T>(&self, r: Result<T>) -> Result<T> {
        match r {
            Ok(v) => {
                self.db.batch("COMMIT")?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.db.batch("ROLLBACK");
                Err(e)
            }
        }
    }

    fn one<T: DeserializeOwned>(&self, sql: &str, params: &[Val]) -> Result<Option<T>> {
        self.db
            .query(sql, params)?
            .first()
            .map(|r| parse(&r[0]))
            .transpose()
    }

    fn many<T: DeserializeOwned>(&self, sql: &str, params: &[Val]) -> Result<Vec<T>> {
        self.db.query(sql, params)?.iter().map(|r| parse(&r[0])).collect()
    }

    /// Claims by a condition on their rows, oldest first.
    fn stated(&self, condition: &str, params: &[Val]) -> Result<Vec<Claim>> {
        let sql = format!(
            "SELECT l.event FROM claims c JOIN log l ON l.seq = c.seq WHERE {condition} ORDER BY c.id"
        );
        let events: Vec<Event> = self.many(&sql, params)?;
        Ok(events
            .into_iter()
            .filter_map(|e| match e {
                Event::ClaimAdded { claim } => Some(claim),
                _ => None,
            })
            .collect())
    }

    fn meta(&self, k: &str) -> Result<u64> {
        let rows = self.db.query("SELECT v FROM meta WHERE k = ?1", vals![k])?;
        Ok(rows.first().map_or(0, |r| r[0].int() as u64))
    }

    fn set_meta(&self, k: &str, v: u64) -> Result<()> {
        self.db.execute(
            "INSERT INTO meta (k, v) VALUES (?1, ?2) ON CONFLICT (k) DO UPDATE SET v = excluded.v",
            vals![k, v],
        )
    }

    /// The identity and everything merged into it, directly or through others.
    fn members(&self, target: &Id) -> Result<Vec<Id>> {
        let mut out = vec![target.clone()];
        let mut i = 0;
        while i < out.len() {
            for r in self.db.query(
                "SELECT id FROM identities WHERE redirect = ?1 ORDER BY id",
                vals![&out[i]],
            )? {
                let id = Id(r[0].text().to_owned());
                if !out.contains(&id) {
                    out.push(id);
                }
            }
            i += 1;
        }
        Ok(out)
    }

    fn members_of(&self, id: &Id) -> Result<Vec<Id>> {
        match self.resolve(id)? {
            Some(target) => self.members(&target),
            None => Ok(Vec::new()),
        }
    }

    fn put_identity(&self, i: &Identity) -> Result<()> {
        let redirect = match &i.status {
            IdentityStatus::Redirect { to } => Some(to),
            _ => None,
        };
        let active = u64::from(i.status == IdentityStatus::Active);
        self.db.execute(
            "INSERT INTO identities (id, kind, active, redirect, body) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT (id) DO UPDATE SET active = excluded.active, redirect = excluded.redirect, body = excluded.body",
            vals![&i.id, i.kind.prefix(), active, redirect, json(i)?],
        )
    }

    fn put_key(&self, id: &Id, key: &Key) -> Result<()> {
        // `diodes/AP2112K`: the number is the name, whoever made it.
        let name = key.value.split_once('/').map_or(key.value.as_str(), |(_, n)| n);
        self.db.execute(
            "INSERT INTO keys (ns, value, name, id) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (ns, value) DO UPDATE SET id = excluded.id",
            vals![key.namespace.as_str(), key.value.as_str(), name, id],
        )
    }

    fn put_parent(&self, parent: &Id, child: &Id) -> Result<()> {
        self.db.execute(
            "INSERT INTO parents (parent, child) VALUES (?1, ?2) ON CONFLICT (parent, child) DO NOTHING",
            vals![parent, child],
        )
    }

    fn put_candidate(&self, c: &Candidate, n: u64) -> Result<()> {
        let (lo, hi) = if c.a <= c.b { (&c.a, &c.b) } else { (&c.b, &c.a) };
        self.db.execute(
            "INSERT INTO candidates (lo, hi, n, body) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (lo, hi) DO UPDATE SET body = excluded.body",
            vals![lo, hi, n, json(c)?],
        )
    }

    fn candidate(&self, a: &Id, b: &Id) -> Result<Option<Candidate>> {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        self.one(
            "SELECT body FROM candidates WHERE lo = ?1 AND hi = ?2",
            vals![lo, hi],
        )
    }

    /// Replaces the placeholders of a batch with real ids. Runs under the write lock.
    fn assign(&self, events: Vec<(Time, Event)>) -> Result<Vec<(Time, Event)>> {
        let mut created: Vec<Id> = Vec::new();
        let mut change_set = None;
        let mut next_claim = self.meta("claim")?;
        let mut next_change_set = self.meta("change_set")?;
        let fix = |id: &mut Id, created: &[Id]| {
            if let Some(n) = id.0.strip_prefix('$').and_then(|n| n.parse::<usize>().ok())
                && let Some(real) = created.get(n)
            {
                *id = real.clone();
            }
        };
        let mut out = events;
        for (_, e) in &mut out {
            match e {
                Event::ChangeSet(cs) => {
                    if cs.id == 0 {
                        cs.id = next_change_set + 1;
                    }
                    next_change_set = next_change_set.max(cs.id);
                    change_set = Some(cs.id);
                }
                Event::IdentityCreated { identity } => {
                    if identity.id.0.is_empty() {
                        identity.id = Id::mint(identity.kind, &identity.keys);
                    }
                    identity.parents.iter_mut().for_each(|p| fix(p, &created));
                    created.push(identity.id.clone());
                }
                Event::KeyAdded { id, .. } | Event::AliasAdded { id, .. } | Event::Unmerged { from: id } => {
                    fix(id, &created);
                }
                Event::ParentAdded { id, parent } => {
                    fix(id, &created);
                    fix(parent, &created);
                }
                Event::Merged { from, into, .. } => {
                    fix(from, &created);
                    fix(into, &created);
                }
                Event::Split { from, into, .. } => {
                    fix(from, &created);
                    into.iter_mut().for_each(|i| fix(i, &created));
                }
                Event::ClaimAdded { claim } => {
                    fix(&mut claim.subject, &created);
                    if claim.id == 0 {
                        claim.id = next_claim + 1;
                    }
                    next_claim = next_claim.max(claim.id);
                    if claim.change_set == 0 {
                        claim.change_set = change_set.unwrap_or(0);
                    }
                }
                Event::ArtifactAdded { artifact } => {
                    if let Some(s) = &mut artifact.subject {
                        fix(s, &created);
                    }
                }
                Event::CandidateFound { candidate } => {
                    fix(&mut candidate.a, &created);
                    fix(&mut candidate.b, &created);
                }
                Event::CandidateResolved { a, b, .. } => {
                    fix(a, &created);
                    fix(b, &created);
                }
                _ => {}
            }
        }
        self.set_meta("claim", next_claim)?;
        self.set_meta("change_set", next_change_set)?;
        Ok(out)
    }

    fn write(&self, events: Vec<(Time, Event)>) -> Result<Vec<Entry>> {
        let mut seq = self.head()?;
        let mut out = Vec::with_capacity(events.len());
        for (time, event) in self.assign(events)? {
            seq += 1;
            let entry = Entry { seq, time, event };
            let topic = match &entry.event {
                Event::State { ns, key, .. } | Event::StateDeleted { ns, key } => Some(topic(ns, key)),
                _ => None,
            };
            self.db.execute(
                "INSERT INTO log (seq, time, topic, event) VALUES (?1, ?2, ?3, ?4)",
                vals![seq, time.to_rfc3339(), topic, json(&entry.event)?],
            )?;
            self.refuse_live_only(&entry.event)?;
            self.apply(&entry)?;
            out.push(entry);
        }
        self.set_meta("head", seq)?;
        Ok(out)
    }

    /// Some sources may be shown and not kept (`Obligation::NoStore`). The log never forgets, so it is the
    /// log that refuses them, whoever writes.
    fn refuse_live_only(&self, event: &Event) -> Result<()> {
        let offered: Option<TermsRef>;
        let terms: &[TermsRef] = match event {
            Event::ClaimAdded { claim } => std::slice::from_ref(&claim.terms),
            Event::ArtifactAdded { artifact } => &artifact.terms,
            Event::Observed { observation } => observation.artifact().map_or(&[], |a| &a.terms),
            Event::State { value, .. } => {
                offered = value
                    .get("terms")
                    .and_then(|t| serde_json::from_value(t.clone()).ok());
                offered.as_slice()
            }
            _ => &[],
        };
        for t in terms {
            if self.latest_terms(&t.id)?.is_some_and(|r| !r.licence.may_store()) {
                return Err(StoreError::LiveOnly(t.id.clone()));
            }
        }
        Ok(())
    }

    fn replay(&self) -> Result<()> {
        for table in PROJECTIONS {
            self.db.execute(&format!("DELETE FROM {table}"), &[])?;
        }
        self.create()?;
        let (mut seq, mut claim, mut change_set) = (0, 0, 0);
        loop {
            let entries = self.page(seq, 5000)?;
            let Some(last) = entries.last() else { break };
            seq = last.seq;
            for e in &entries {
                match &e.event {
                    Event::ClaimAdded { claim: c } => claim = claim.max(c.id),
                    Event::ChangeSet(c) => change_set = change_set.max(c.id),
                    _ => {}
                }
                self.apply(e)?;
            }
        }
        self.set_meta("claim", claim)?;
        self.set_meta("change_set", change_set)?;
        self.set_meta("head", seq)
    }

    fn page(&self, after: u64, limit: u64) -> Result<Vec<Entry>> {
        self.db
            .query(
                "SELECT seq, time, event FROM log WHERE seq > ?1 ORDER BY seq LIMIT ?2",
                vals![after, limit],
            )?
            .iter()
            .map(entry)
            .collect()
    }

    fn apply(&self, entry: &Entry) -> Result<()> {
        match &entry.event {
            Event::ChangeSet(cs) => self.db.execute(
                "INSERT INTO change_sets (id, body) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET body = excluded.body",
                vals![cs.id, json(cs)?],
            ),
            Event::IdentityCreated { identity } => {
                let known = self.identity_raw(&identity.id)?;
                let mut now = known.clone().unwrap_or_else(|| identity.clone());
                for k in &identity.keys {
                    if !now.keys.contains(k) {
                        now.keys.push(k.clone());
                    }
                    self.put_key(&now.id, k)?;
                }
                for p in &identity.parents {
                    if !now.parents.contains(p) {
                        now.parents.push(p.clone());
                    }
                    self.put_parent(p, &now.id)?;
                }
                if known.as_ref() == Some(&now) { Ok(()) } else { self.put_identity(&now) }
            }
            Event::AliasAdded { alias, id } => self.db.execute(
                "INSERT INTO aliases (alias, id) VALUES (?1, ?2) ON CONFLICT (alias) DO UPDATE SET id = excluded.id",
                vals![alias, id],
            ),
            Event::KeyAdded { id, key } => {
                self.put_key(id, key)?;
                self.change_identity(id, |i| {
                    if !i.keys.contains(key) {
                        i.keys.push(key.clone());
                    }
                })
            }
            Event::ParentAdded { id, parent } => {
                self.put_parent(parent, id)?;
                self.change_identity(id, |i| {
                    if !i.parents.contains(parent) {
                        i.parents.push(parent.clone());
                    }
                })
            }
            Event::Merged { from, into, .. } => {
                self.change_identity(from, |i| i.status = IdentityStatus::Redirect { to: into.clone() })
            }
            Event::Unmerged { from } => {
                self.change_identity(from, |i| i.status = IdentityStatus::Active)?;
                // A key may have been handed to the winner while the two were one.
                for k in self.identity_raw(from)?.map(|i| i.keys).unwrap_or_default() {
                    self.put_key(from, &k)?;
                }
                Ok(())
            }
            Event::Split { from, into, .. } => {
                self.change_identity(from, |i| i.status = IdentityStatus::Split { into: into.clone() })
            }
            Event::ClaimAdded { claim } => {
                let live = u64::from(!self.is_retracted(claim.id)?);
                self.db.execute(
                    "INSERT INTO claims (id, subject, property, connection, route, live, seq) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    vals![
                        claim.id, &claim.subject, claim.property.as_str(), claim.source.connection.as_str(),
                        route_name(claim.route), live, entry.seq
                    ],
                )
            }
            Event::ClaimRetracted { claim, reason } => {
                self.db.execute(
                    "INSERT INTO retractions (claim, reason) VALUES (?1, ?2) ON CONFLICT (claim) DO UPDATE SET reason = excluded.reason",
                    vals![*claim, reason.as_str()],
                )?;
                self.db.execute("UPDATE claims SET live = 0 WHERE id = ?1", vals![*claim])
            }
            Event::ArtifactAdded { artifact } => self.put_artifact(entry.seq, artifact),
            Event::Observed { observation } => {
                self.db.execute(
                    "INSERT INTO observations (connection, locator, hash, body) VALUES (?1, ?2, ?3, ?4) \
                     ON CONFLICT (connection, locator) DO UPDATE SET hash = excluded.hash, body = excluded.body",
                    vals![
                        observation.connection.as_str(), observation.locator.as_str(), observation.hash(), json(observation)?
                    ],
                )?;
                observation.artifact().map_or(Ok(()), |a| self.put_artifact(entry.seq, a))
            }
            Event::TermsRecorded { terms } => self.db.execute(
                "INSERT INTO terms (id, version, body) VALUES (?1, ?2, ?3) ON CONFLICT (id, version) DO UPDATE SET body = excluded.body",
                vals![terms.id.as_str(), u64::from(terms.version), json(terms)?],
            ),
            Event::CandidateFound { candidate } => {
                let mut c = candidate.clone();
                // Finding a pair again does not undo what a person decided about it.
                if let Some(old) = self.candidate(&c.a, &c.b)? {
                    c.resolved = c.resolved.or(old.resolved);
                }
                self.put_candidate(&c, entry.seq)
            }
            Event::CandidateResolved { a, b, resolution } => match self.candidate(a, b)? {
                Some(mut c) => {
                    c.resolved = Some(resolution.clone());
                    self.put_candidate(&c, entry.seq)
                }
                None => Ok(()),
            },
            Event::State { ns, key, value } => self.db.execute(
                "INSERT INTO state (ns, key, value) VALUES (?1, ?2, ?3) ON CONFLICT (ns, key) DO UPDATE SET value = excluded.value",
                vals![ns.as_str(), key.as_str(), json(value)?],
            ),
            Event::StateDeleted { ns, key } => {
                self.db.execute("DELETE FROM state WHERE ns = ?1 AND key = ?2", vals![ns.as_str(), key.as_str()])
            }
            Event::Activity { connection, kind, detail } => self.db.execute(
                "INSERT INTO activities (seq, connection, kind, detail) VALUES (?1, ?2, ?3, ?4)",
                vals![entry.seq, connection.as_str(), kind.as_str(), json(detail)?],
            ),
        }
    }

    fn put_artifact(&self, seq: u64, a: &Artifact) -> Result<()> {
        self.db.execute(
            "INSERT INTO artifacts (seq, hash, subject, kind, body) VALUES (?1, ?2, ?3, ?4, ?5)",
            vals![seq, &a.hash, a.subject.as_ref(), a.kind.name(), json(a)?],
        )
    }

    fn change_identity(&self, id: &Id, change: impl FnOnce(&mut Identity)) -> Result<()> {
        let Some(mut i) = self.identity_raw(id)? else {
            return Ok(());
        };
        change(&mut i);
        self.put_identity(&i)
    }
}

fn entry(r: &Row) -> Result<Entry> {
    let time = chrono::DateTime::parse_from_rfc3339(r[1].text())
        .map_err(|e| StoreError::Corrupt(format!("log entry {}: {e}", r[0].int())))?;
    Ok(Entry {
        seq: r[0].int() as u64,
        time: time.into(),
        event: parse(&r[2])?,
    })
}

impl<D: Driver> FactStore for SqlFacts<D> {
    fn append_at(&self, events: Vec<(Time, Event)>) -> Result<Vec<Entry>> {
        if events.is_empty() {
            return Ok(Vec::new());
        }
        if self.grouped.get() {
            self.db.batch("SAVEPOINT appended")?;
            let r = self.write(events);
            if r.is_err() {
                self.db.batch("ROLLBACK TO SAVEPOINT appended")?;
            }
            self.db.batch("RELEASE SAVEPOINT appended")?;
            return r;
        }
        self.db.begin_write()?;
        self.finish(self.write(events))
    }

    fn group(&self, on: bool) -> Result<()> {
        if self.grouped.replace(on) == on {
            return Err(StoreError::Invalid("groups of appends do not nest".into()));
        }
        let r = self.db.group(on);
        if on && r.is_err() {
            self.grouped.set(false);
        }
        r
    }

    fn head(&self) -> Result<u64> {
        self.meta("head")
    }

    fn since(&self, seq: u64) -> Result<Vec<Entry>> {
        self.page(seq, i64::MAX as u64)
    }

    fn rebuild(&self) -> Result<()> {
        self.db.begin_write()?;
        self.finish(self.replay())
    }

    fn resolve(&self, id: &Id) -> Result<Option<Id>> {
        let mut cur = id.clone();
        for step in 0..32 {
            let rows = self
                .db
                .query("SELECT redirect FROM identities WHERE id = ?1", vals![&cur])?;
            match rows.first().map(|r| &r[0]) {
                Some(Val::Text(to)) => cur = Id(to.clone()),
                Some(_) => return Ok(Some(cur)),
                None if step == 0 => {
                    let alias = self
                        .db
                        .query("SELECT id FROM aliases WHERE alias = ?1", vals![&cur])?;
                    match alias.first() {
                        Some(r) => cur = Id(r[0].text().to_owned()),
                        None => return Ok(Some(cur)),
                    }
                }
                None => return Ok(Some(cur)),
            }
        }
        Ok(None)
    }

    fn identity_raw(&self, id: &Id) -> Result<Option<Identity>> {
        self.one("SELECT body FROM identities WHERE id = ?1", vals![id])
    }

    fn lookup(&self, key: &Key) -> Result<Option<Id>> {
        let rows = self.db.query(
            "SELECT id FROM keys WHERE ns = ?1 AND value = ?2",
            vals![key.namespace.as_str(), key.value.as_str()],
        )?;
        match rows.first() {
            Some(r) => self.resolve(&Id(r[0].text().to_owned())),
            None => Ok(None),
        }
    }

    fn keys(&self, namespace: &str, prefix: &str) -> Result<Vec<(Key, Id)>> {
        let rows = self.db.query(
            "SELECT k.value, k.id FROM keys k JOIN identities i ON i.id = k.id \
             WHERE k.ns = ?1 AND k.value >= ?2 AND k.value < ?3 AND i.active = 1 ORDER BY k.value",
            vals![namespace, prefix, after_prefix(prefix)],
        )?;
        Ok(rows
            .iter()
            .map(|r| (Key::new(namespace, r[0].text()), Id(r[1].text().to_owned())))
            .collect())
    }

    fn identities(&self, kind: EntityKind) -> Result<Vec<Identity>> {
        self.many(
            "SELECT body FROM identities WHERE kind = ?1 AND active = 1 ORDER BY id",
            vals![kind.prefix()],
        )
    }

    fn names_of(&self, id: &Id) -> Result<Vec<Id>> {
        let mut out = Vec::new();
        for m in self.members_of(id)? {
            let aliases = self
                .db
                .query("SELECT alias FROM aliases WHERE id = ?1", vals![&m])?;
            out.extend(aliases.iter().map(|r| Id(r[0].text().to_owned())));
            out.push(m);
        }
        out.sort();
        Ok(out)
    }

    fn ids(&self, kind: EntityKind, after: &str, limit: usize) -> Result<Vec<Id>> {
        let rows = self.db.query(
            "SELECT id FROM identities WHERE kind = ?1 AND active = 1 AND id > ?2 ORDER BY id LIMIT ?3",
            vals![kind.prefix(), after, limit as u64],
        )?;
        Ok(rows.iter().map(|r| Id(r[0].text().to_owned())).collect())
    }

    fn named(&self, namespace: &str, prefix: &str) -> Result<Vec<(Key, Id)>> {
        let rows = self.db.query(
            "SELECT k.value, k.id FROM keys k JOIN identities i ON i.id = k.id \
             WHERE k.ns = ?1 AND k.name >= ?2 AND k.name < ?3 AND i.active = 1 ORDER BY k.value",
            vals![namespace, prefix, after_prefix(prefix)],
        )?;
        Ok(rows
            .iter()
            .map(|r| (Key::new(namespace, r[0].text()), Id(r[1].text().to_owned())))
            .collect())
    }

    fn children(&self, parent: &Id) -> Result<Vec<Identity>> {
        let mut out: Vec<Identity> = Vec::new();
        for m in self.members_of(parent)? {
            out.extend(self.many::<Identity>(
                "SELECT i.body FROM parents p JOIN identities i ON i.id = p.child \
                 WHERE p.parent = ?1 AND i.active = 1 ORDER BY i.id",
                vals![&m],
            )?);
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out.dedup_by(|a, b| a.id == b.id);
        Ok(out)
    }

    fn claims(&self, subject: &Id) -> Result<Vec<Claim>> {
        let mut out: Vec<Claim> = Vec::new();
        for m in self.members_of(subject)? {
            out.extend(self.stated("c.subject = ?1 AND c.live = 1", vals![&m])?);
        }
        out.sort_by_key(|c| c.id);
        Ok(out)
    }

    fn claim(&self, id: u64) -> Result<Option<Claim>> {
        Ok(self.stated("c.id = ?1", vals![id])?.pop())
    }

    fn claims_by_route(&self, route: Route) -> Result<Vec<Claim>> {
        self.stated("c.route = ?1 AND c.live = 1", vals![route_name(route)])
    }

    fn is_retracted(&self, claim: u64) -> Result<bool> {
        Ok(!self
            .db
            .query("SELECT claim FROM retractions WHERE claim = ?1", vals![claim])?
            .is_empty())
    }

    fn artifact(&self, hash: &Hash) -> Result<Option<Artifact>> {
        let mut all = self.records_of(hash)?;
        let public = all.iter().position(|a| a.scope == Scope::Public);
        Ok((!all.is_empty()).then(|| all.swap_remove(public.unwrap_or(0))))
    }

    fn records_of(&self, hash: &Hash) -> Result<Vec<Artifact>> {
        self.many(
            "SELECT body FROM artifacts WHERE hash = ?1 ORDER BY seq",
            vals![hash],
        )
    }

    fn artifacts_of(&self, subject: &Id, kind: Option<ArtifactKind>) -> Result<Vec<Artifact>> {
        let mut out: Vec<Artifact> = Vec::new();
        for m in self.members_of(subject)? {
            out.extend(self.many::<Artifact>(
                "SELECT body FROM artifacts WHERE subject = ?1 ORDER BY seq",
                vals![&m],
            )?);
        }
        out.retain(|a| kind.is_none_or(|k| a.kind == k));
        out.sort_by_key(|a| a.created);
        let mut seen = BTreeSet::new();
        // The newest statement about a file stands; an unchanged file listed again is not a second one.
        out.reverse();
        out.retain(|a| seen.insert(a.hash.clone()));
        out.reverse();
        Ok(out)
    }

    fn all_artifacts(&self) -> Result<Vec<Artifact>> {
        let all: Vec<Artifact> = self.many("SELECT body FROM artifacts ORDER BY hash, seq", &[])?;
        let mut seen = BTreeSet::new();
        Ok(all.into_iter().filter(|a| seen.insert(a.hash.clone())).collect())
    }

    fn observation(&self, connection: &str, locator: &str) -> Result<Option<Observation>> {
        self.one(
            "SELECT body FROM observations WHERE connection = ?1 AND locator = ?2",
            vals![connection, locator],
        )
    }

    fn observed_as(&self, hash: &Hash) -> Result<Option<Observation>> {
        self.one(
            "SELECT body FROM observations WHERE hash = ?1 ORDER BY connection, locator LIMIT 1",
            vals![hash],
        )
    }

    fn failed_observations(&self) -> Result<Vec<Observation>> {
        self.many(
            "SELECT body FROM observations WHERE hash IS NULL ORDER BY connection, locator",
            &[],
        )
    }

    fn terms(&self, r: &TermsRef) -> Result<Option<TermsRecord>> {
        self.one(
            "SELECT body FROM terms WHERE id = ?1 AND version = ?2",
            vals![r.id.as_str(), u64::from(r.version)],
        )
    }

    fn latest_terms(&self, id: &str) -> Result<Option<TermsRecord>> {
        self.one(
            "SELECT body FROM terms WHERE id = ?1 ORDER BY version DESC LIMIT 1",
            vals![id],
        )
    }

    fn candidates(&self) -> Result<Vec<Candidate>> {
        self.many("SELECT body FROM candidates ORDER BY n, lo, hi", &[])
    }

    fn candidates_of(&self, id: &Id) -> Result<Vec<Candidate>> {
        let mut found: Vec<(u64, String, Candidate)> = Vec::new();
        for m in self.members_of(id)? {
            // Two lookups: a condition with OR over both columns walks the table on some planners.
            for side in ["lo", "hi"] {
                let sql = format!("SELECT n, lo, hi, body FROM candidates WHERE {side} = ?1");
                for r in &self.db.query(&sql, vals![&m])? {
                    let pair = format!("{} {}", r[1].text(), r[2].text());
                    if !found.iter().any(|(_, p, _)| *p == pair) {
                        found.push((r[0].int() as u64, pair, parse(&r[3])?));
                    }
                }
            }
        }
        found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        Ok(found.into_iter().map(|(_, _, c)| c).collect())
    }

    fn state(&self, ns: &str, key: &str) -> Result<Option<serde_json::Value>> {
        self.one(
            "SELECT value FROM state WHERE ns = ?1 AND key = ?2",
            vals![ns, key],
        )
    }

    fn state_ns(&self, ns: &str) -> Result<Vec<(String, serde_json::Value)>> {
        self.db
            .query(
                "SELECT key, value FROM state WHERE ns = ?1 ORDER BY key",
                vals![ns],
            )?
            .iter()
            .map(|r| Ok((r[0].text().to_owned(), parse(&r[1])?)))
            .collect()
    }

    fn history(&self, ns: &str, key: &str) -> Result<Vec<(Time, serde_json::Value)>> {
        let rows = self.db.query(
            "SELECT seq, time, event FROM log WHERE topic = ?1 ORDER BY seq",
            vals![topic(ns, key)],
        )?;
        let mut out = Vec::new();
        for r in &rows {
            let e = entry(r)?;
            if let Event::State { ns: n, key: k, value } = e.event
                && n == ns
                && k == key
            {
                out.push((e.time, value));
            }
        }
        Ok(out)
    }

    fn change_set(&self, id: u64) -> Result<Option<ChangeSet>> {
        self.one("SELECT body FROM change_sets WHERE id = ?1", vals![id])
    }

    fn last_activity(&self, connection: &str, kind: &str) -> Result<Option<serde_json::Value>> {
        self.one(
            "SELECT detail FROM activities WHERE connection = ?1 AND kind = ?2 ORDER BY seq DESC LIMIT 1",
            vals![connection, kind],
        )
    }

    fn counts(&self) -> Result<FactCounts> {
        let claims = self.db.query(
            "SELECT connection, COUNT(*), COUNT(DISTINCT subject) FROM claims WHERE live = 1 GROUP BY connection ORDER BY connection",
            &[],
        )?;
        let artifacts = self.db.query(
            "SELECT kind, COUNT(DISTINCT hash) FROM artifacts GROUP BY kind ORDER BY kind",
            &[],
        )?;
        Ok(FactCounts {
            claims: claims
                .iter()
                .map(|r| (r[0].text().to_owned(), r[1].int() as usize, r[2].int() as usize))
                .collect(),
            artifacts: artifacts
                .iter()
                .map(|r| (r[0].text().to_owned(), r[1].int() as usize))
                .collect(),
        })
    }
}
