//! The cache: what rules computed, with every read each of them made. It has no history, belongs to one
//! installation and may be deleted at any time.
//!
//! An entry is never deleted to refresh it. Whoever uses it checks its reads against the store; the
//! generation counts every change of a result, so an entry verified at a [`Stamp`] needs no second look
//! until the facts, the cache or the rules move.

use crate::index::{self, IndexPage, IndexQuery, PartDoc, Stale};
use crate::sql::{Driver, Row, Val, vals};
use crate::sqlite::{Durability, Sqlite};
use crate::{Result, StoreError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use zs_model::{Artifact, ArtifactKind, Claim, EntityKind, Hash, Id, Key, TermsRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Fingerprint(pub u64);

impl Fingerprint {
    pub fn of<T: Serialize + ?Sized>(v: &T) -> Fingerprint {
        let bytes = serde_json::to_vec(v).expect("fingerprinted values serialize");
        let mut head = [0; 8];
        head.copy_from_slice(&Sha256::digest(&bytes)[..8]);
        Fingerprint(u64::from_be_bytes(head))
    }
}

/// One read a rule made. The value itself is not kept, only its [`Fingerprint`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadKey {
    Resolve(Id),
    Identity(Id),
    IdentityRaw(Id),
    Lookup(Key),
    Keys {
        namespace: String,
        prefix: String,
    },
    Identities(EntityKind),
    Children(Id),
    /// Claims of a subject; no properties means all of them. `facts` leaves derived claims out.
    Claims {
        subject: Id,
        properties: Vec<String>,
        facts: bool,
    },
    Candidates(Id),
    Artifact(Hash),
    Files {
        subject: Id,
        kind: Option<ArtifactKind>,
    },
    Observation {
        connection: String,
        locator: String,
    },
    Terms(String),
    /// The answer to a goal.
    Goal {
        subject: Id,
        kind: ArtifactKind,
    },
    /// The artifact of one route.
    Route {
        rule: String,
        subject: Id,
    },
    /// What an answer reads of a route: the artifact, or why there is none.
    Outcome {
        rule: String,
        subject: Id,
    },
    /// Which rules produce a kind, in order.
    Rules(ArtifactKind),
}

/// The state of the world an entry was verified against.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    pub head: u64,
    pub generation: u64,
    /// The rules and their versions.
    pub rules: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Computed {
    Output {
        artifact: Artifact,
        claims: Vec<Claim>,
        losses: Vec<String>,
    },
    /// The rule ran and has no artifact; what it read along the way still counts.
    Failed {
        reason: String,
        /// A stable code for `reason`; empty in entries written before there were codes.
        #[serde(default)]
        code: String,
        claims: Vec<Claim>,
    },
    /// The rule does not apply to the subject.
    Skipped {
        reason: String,
        #[serde(default)]
        code: String,
    },
    /// The answer to a goal, chosen from the outcomes of its routes.
    Answer { answer: serde_json::Value },
}

impl Computed {
    pub fn claims(&self) -> &[Claim] {
        match self {
            Computed::Output { claims, .. } | Computed::Failed { claims, .. } => claims,
            _ => &[],
        }
    }

    /// The terms everything in the result rests on.
    pub fn terms(&self) -> impl Iterator<Item = &TermsRef> {
        let of_file = self.artifact().into_iter().flat_map(|a| &a.terms);
        of_file.chain(self.claims().iter().map(|c| &c.terms))
    }
    pub fn artifact(&self) -> Option<&Artifact> {
        match self {
            Computed::Output { artifact, .. } => Some(artifact),
            _ => None,
        }
    }

    /// Equal for results nobody downstream can tell apart: neither the time nor the rule version counts.
    pub fn fingerprint(&self) -> Fingerprint {
        match self {
            Computed::Output {
                artifact: a,
                claims,
                losses,
            } => Fingerprint::of(&(
                "output",
                &a.hash,
                &a.terms,
                &a.labels,
                &a.inputs,
                losses,
                claim_fingerprints(claims),
            )),
            Computed::Failed { reason, code, claims } => {
                Fingerprint::of(&("failed", code, reason, claim_fingerprints(claims)))
            }
            Computed::Skipped { reason, code } => Fingerprint::of(&("skipped", code, reason)),
            Computed::Answer { answer } => Fingerprint::of(&("answer", answer)),
        }
    }
}

fn claim_fingerprints(claims: &[Claim]) -> Vec<Fingerprint> {
    claims.iter().map(claim_fingerprint).collect()
}

/// A recorded claim never changes, so its id says it all. A derived one keeps its id while its confidence or
/// anchor moves, so those count; the version of the rule that states it does not.
pub fn claim_fingerprint(c: &Claim) -> Fingerprint {
    if is_derived_id(c.id) {
        Fingerprint::of(&(c.id, &c.evidence, c.confidence, &c.terms, &c.scope, &c.upstream))
    } else {
        Fingerprint(c.id)
    }
}

/// Derived claims take their ids from the upper half of what a JSON number holds exactly, recorded ones
/// count up from 1, so the two never meet and a derived claim sorts after every recorded one.
const DERIVED: u64 = 1 << 52;

pub fn is_derived_id(id: u64) -> bool {
    id >= DERIVED
}

/// The id of a derived claim: what is stated about what, by which rule. The version, the anchor and the
/// confidence stay out, so a review of the claim holds when a better extractor states it again. `nth` tells
/// equal statements of one run apart.
pub fn derived_claim_id(c: &Claim, nth: usize) -> u64 {
    let rule: Vec<&str> = c
        .rule
        .as_deref()
        .unwrap_or_default()
        .split(':')
        .map(|part| part.split('@').next().unwrap_or(part))
        .collect();
    let f = Fingerprint::of(&(rule, &c.subject, &c.property, &c.value, &c.conditions, nth));
    DERIVED | (f.0 & (DERIVED - 1))
}

#[derive(Clone, Debug, PartialEq)]
pub struct CacheEntry {
    pub key: String,
    pub rule: String,
    pub version: u32,
    pub subject: Id,
    pub params: String,
    pub reads: Vec<(ReadKey, Fingerprint)>,
    pub result: Computed,
    pub verified: Stamp,
}

impl CacheEntry {
    pub fn key(rule: &str, version: u32, subject: &Id, params: &str) -> String {
        Hash::of(format!("{rule}@{version}\0{subject}\0{params}").as_bytes()).hex()[..32].to_owned()
    }
}

/// Work waiting for a worker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// The key of the entry the job will make.
    pub key: String,
    pub rule: String,
    pub version: u32,
    pub subject: Id,
    pub kind: ArtifactKind,
}

pub trait CacheStore: Send {
    fn generation(&self) -> Result<u64>;
    fn entry(&self, key: &str) -> Result<Option<CacheEntry>>;
    /// Stores an entry in place of the one its rule made for the subject before, in any version. When the
    /// result differs from that one the generation moves, and the new one is returned.
    fn put(&self, entry: &CacheEntry) -> Result<Option<u64>>;
    fn verified(&self, stamps: &[(String, Stamp)]) -> Result<()>;
    /// Keys and properties of the entries that state claims about a subject.
    fn claiming(&self, subject: &Id) -> Result<Vec<(String, String)>>;
    /// `(entry key, subject)` of every derived claim on a property. The entries may no longer hold.
    fn stating(&self, property: &str) -> Result<Vec<(String, Id)>>;
    /// The entry that states a derived claim.
    fn entry_of_claim(&self, claim: u64) -> Result<Option<String>>;
    /// Entries that produced these bytes, of one subject or any.
    fn producers(&self, hash: &Hash, subject: Option<&Id>) -> Result<Vec<String>>;
    /// `(rule, subject)` of every entry with an artifact.
    fn outputs(&self) -> Result<Vec<(String, Id)>>;
    /// The rules that made an artifact of this subject.
    fn outputs_of(&self, subject: &Id) -> Result<Vec<String>>;
    /// The number of derived claims and of the subjects they are about.
    fn claim_counts(&self) -> Result<(usize, usize)>;

    /// Derived files that no rule made: emissions a person asked for.
    fn put_file(&self, artifact: &Artifact) -> Result<()>;
    fn files(&self) -> Result<Vec<Artifact>>;
    fn files_of(&self, subject: &Id) -> Result<Vec<Artifact>>;

    fn enqueue(&self, job: &Job) -> Result<()>;
    fn job(&self, key: &str) -> Result<Option<Job>>;
    fn jobs(&self) -> Result<Vec<Job>>;
    /// The oldest waiting job, leased to the caller.
    fn take_job(&self) -> Result<Option<Job>>;
    /// The oldest waiting job about a subject, leased to the caller.
    fn take_job_of(&self, subject: &Id) -> Result<Option<Job>>;
    /// Removes a job and returns the generation, which moves: an answer that said "pending" must be looked
    /// at again even if the job made no entry.
    fn finish_job(&self, key: &str) -> Result<u64>;

    /// Which parts the search index has to take in again.
    fn stale(&self) -> Result<Stale>;
    /// Has a subject indexed again although no result of it changed, such as after new offers.
    fn touch(&self, subject: &Id) -> Result<()>;
    /// Replaces the index rows of these parts and deletes those of `gone`.
    fn index_put(&self, docs: &[PartDoc], gone: &[Id]) -> Result<()>;
    /// The log is indexed up to `head`, and the subjects up to this mark.
    fn index_done(&self, head: u64, mark: i64) -> Result<()>;
    /// Announces (or ends) work that will bring the index up to date itself, so that searches need not wait.
    fn indexing(&self, on: bool) -> Result<()>;
    /// Empties the index.
    fn index_clear(&self) -> Result<()>;
    fn search(&self, q: &IndexQuery) -> Result<IndexPage>;
    fn clear(&self) -> Result<()>;
}

/// A worker that died holds its job this long.
const LEASE_SECS: i64 = 3600;

const SCHEMA: &str = "8";

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS meta (k TEXT PRIMARY KEY, v);
CREATE TABLE IF NOT EXISTS entries (key TEXT PRIMARY KEY, rule TEXT NOT NULL, version INTEGER NOT NULL, subject TEXT NOT NULL, params TEXT NOT NULL,
  reads TEXT NOT NULL, result TEXT NOT NULL, fingerprint INTEGER NOT NULL, hash TEXT, head INTEGER NOT NULL, generation INTEGER NOT NULL, rules INTEGER NOT NULL);
CREATE UNIQUE INDEX IF NOT EXISTS entries_of ON entries (subject, rule, params);
CREATE INDEX IF NOT EXISTS entries_hash ON entries (hash);
CREATE TABLE IF NOT EXISTS claims (id INTEGER NOT NULL, key TEXT NOT NULL, subject TEXT NOT NULL, property TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS claims_id ON claims (id);
CREATE INDEX IF NOT EXISTS claims_key ON claims (key);
CREATE INDEX IF NOT EXISTS claims_subject ON claims (subject, property);
CREATE INDEX IF NOT EXISTS claims_property ON claims (property, subject);
CREATE TABLE IF NOT EXISTS files (hash TEXT NOT NULL, subject TEXT NOT NULL, body TEXT NOT NULL, PRIMARY KEY (hash, subject));CREATE INDEX IF NOT EXISTS files_subject ON files (subject);
CREATE TABLE IF NOT EXISTS jobs (n INTEGER PRIMARY KEY AUTOINCREMENT, key TEXT NOT NULL UNIQUE, body TEXT NOT NULL, leased INTEGER NOT NULL DEFAULT 0);
";

pub(crate) struct SqliteCache {
    db: Sqlite,
}

fn json<T: Serialize>(v: &T) -> Result<String> {
    serde_json::to_string(v).map_err(|e| StoreError::Invalid(e.to_string()))
}

fn text(v: &Val) -> &str {
    match v {
        Val::Text(s) => s,
        _ => "",
    }
}

fn int(v: &Val) -> i64 {
    match v {
        Val::Int(n) => *n,
        _ => 0,
    }
}

fn parse<T: serde::de::DeserializeOwned>(v: &Val) -> Result<T> {
    serde_json::from_str(text(v)).map_err(|e| StoreError::Corrupt(e.to_string()))
}

fn read_entry(r: &Row) -> Result<CacheEntry> {
    Ok(CacheEntry {
        key: text(&r[0]).to_owned(),
        rule: text(&r[1]).to_owned(),
        version: int(&r[2]) as u32,
        subject: Id(text(&r[3]).to_owned()),
        params: text(&r[4]).to_owned(),
        reads: parse(&r[5])?,
        result: parse(&r[6])?,
        verified: Stamp {
            head: int(&r[7]) as u64,
            generation: int(&r[8]) as u64,
            rules: int(&r[9]) as u64,
        },
    })
}

impl SqliteCache {
    pub fn open(path: &Path, durability: Durability) -> Result<SqliteCache> {
        SqliteCache::over(Sqlite::open(path, durability)?)
    }

    pub fn memory() -> Result<SqliteCache> {
        SqliteCache::over(Sqlite::memory()?)
    }

    fn over(db: Sqlite) -> Result<SqliteCache> {
        let c = SqliteCache { db };
        let known = c.db.query("SELECT v FROM meta WHERE k = 'schema'", &[]);
        if !matches!(known.as_deref(), Ok([row]) if text(&row[0]) == SCHEMA) {
            c.write(|| c.create())?;
        }
        Ok(c)
    }

    /// A cache of another schema is not converted, only started over.
    fn create(&self) -> Result<()> {
        for t in ["meta", "entries", "claims", "files", "jobs"] {
            self.db.batch(&format!("DROP TABLE IF EXISTS {t}"))?;
        }
        SqliteCache::drop_index(&self.db)?;
        self.db.batch(TABLES)?;
        self.db.batch(index::CREATE)?;
        self.db
            .execute("INSERT INTO meta (k, v) VALUES ('schema', ?1)", vals![SCHEMA])?;
        // Starts at a value no other cache of these facts had, so a process that still holds results of a
        // deleted cache does not take the new one for the same.
        let now = chrono::Utc::now().timestamp_micros() as u64;
        self.db
            .execute("INSERT INTO meta (k, v) VALUES ('generation', ?1)", vals![now])
    }

    fn write<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.db.begin_write()?;
        let r = f();
        self.db.batch(if r.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        r
    }

    fn advance(&self) -> Result<u64> {
        self.db
            .execute("UPDATE meta SET v = v + 1 WHERE k = 'generation'", &[])?;
        self.generation()
    }

    fn keys(&self, sql: &str, params: &[Val]) -> Result<Vec<String>> {
        Ok(self
            .db
            .query(sql, params)?
            .iter()
            .map(|r| text(&r[0]).to_owned())
            .collect())
    }
}

impl CacheStore for SqliteCache {
    fn generation(&self) -> Result<u64> {
        let rows = self.db.query("SELECT v FROM meta WHERE k = 'generation'", &[])?;
        Ok(rows.first().map_or(0, |r| int(&r[0]) as u64))
    }

    fn entry(&self, key: &str) -> Result<Option<CacheEntry>> {
        self.db
            .query(
                "SELECT key, rule, version, subject, params, reads, result, head, generation, rules FROM entries WHERE key = ?1",
                vals![key],
            )?
            .first()
            .map(read_entry)
            .transpose()
    }

    fn put(&self, e: &CacheEntry) -> Result<Option<u64>> {
        let fingerprint = e.result.fingerprint().0;
        self.write(|| {
            let old = self.db.query(
                "SELECT fingerprint, key FROM entries WHERE subject = ?1 AND rule = ?2 AND params = ?3",
                vals![&e.subject, e.rule.as_str(), e.params.as_str()],
            )?;
            let changed = old.first().is_none_or(|r| int(&r[0]) as u64 != fingerprint);
            for r in &old {
                self.db.execute("DELETE FROM claims WHERE key = ?1", vals![text(&r[1])])?;
                self.db.execute("DELETE FROM entries WHERE key = ?1", vals![text(&r[1])])?;
            }
            self.db.execute(
                "INSERT INTO entries (key, rule, version, subject, params, reads, result, fingerprint, hash, head, generation, rules) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                vals![
                    e.key.as_str(), e.rule.as_str(), u64::from(e.version), &e.subject, e.params.as_str(),
                    json(&e.reads)?, json(&e.result)?, fingerprint, e.result.artifact().map(|a| &a.hash),
                    e.verified.head, e.verified.generation, e.verified.rules
                ],
            )?;
            for c in e.result.claims() {
                self.db.execute(
                    "INSERT INTO claims (id, key, subject, property) VALUES (?1, ?2, ?3, ?4)",
                    vals![c.id, e.key.as_str(), &c.subject, c.property.as_str()],
                )?;
            }
            if changed {
                index::mark(&self.db, &e.subject)?;
            }
            changed.then(|| self.advance()).transpose()
        })
    }

    fn verified(&self, stamps: &[(String, Stamp)]) -> Result<()> {
        self.write(|| {
            for (key, s) in stamps {
                self.db.execute(
                    "UPDATE entries SET head = ?2, generation = ?3, rules = ?4 WHERE key = ?1",
                    vals![key.as_str(), s.head, s.generation, s.rules],
                )?;
            }
            Ok(())
        })
    }

    fn claiming(&self, subject: &Id) -> Result<Vec<(String, String)>> {
        let rows = self.db.query(
            "SELECT DISTINCT key, property FROM claims WHERE subject = ?1 ORDER BY key, property",
            vals![subject],
        )?;
        Ok(rows
            .iter()
            .map(|r| (text(&r[0]).to_owned(), text(&r[1]).to_owned()))
            .collect())
    }

    fn stating(&self, property: &str) -> Result<Vec<(String, Id)>> {
        let rows = self.db.query(
            "SELECT DISTINCT key, subject FROM claims WHERE property = ?1 ORDER BY subject, key",
            vals![property],
        )?;
        Ok(rows
            .iter()
            .map(|r| (text(&r[0]).to_owned(), Id(text(&r[1]).to_owned())))
            .collect())
    }
    fn entry_of_claim(&self, claim: u64) -> Result<Option<String>> {
        Ok(self
            .keys(
                "SELECT key FROM claims WHERE id = ?1 ORDER BY key LIMIT 1",
                vals![claim],
            )?
            .pop())
    }

    fn producers(&self, hash: &Hash, subject: Option<&Id>) -> Result<Vec<String>> {
        match subject {
            Some(s) => self.keys(
                "SELECT key FROM entries WHERE hash = ?1 AND subject = ?2 ORDER BY key",
                vals![hash, s],
            ),
            None => self.keys(
                "SELECT key FROM entries WHERE hash = ?1 ORDER BY key",
                vals![hash],
            ),
        }
    }

    fn outputs(&self) -> Result<Vec<(String, Id)>> {
        let rows = self.db.query(
            "SELECT rule, subject FROM entries WHERE hash IS NOT NULL ORDER BY subject, rule",
            &[],
        )?;
        Ok(rows
            .iter()
            .map(|r| (text(&r[0]).to_owned(), Id(text(&r[1]).to_owned())))
            .collect())
    }

    fn outputs_of(&self, subject: &Id) -> Result<Vec<String>> {
        self.keys(
            "SELECT rule FROM entries WHERE subject = ?1 AND hash IS NOT NULL ORDER BY rule",
            vals![subject],
        )
    }

    fn claim_counts(&self) -> Result<(usize, usize)> {
        let rows = self
            .db
            .query("SELECT COUNT(*), COUNT(DISTINCT subject) FROM claims", &[])?;
        Ok(rows
            .first()
            .map_or((0, 0), |r| (int(&r[0]) as usize, int(&r[1]) as usize)))
    }

    fn put_file(&self, a: &Artifact) -> Result<()> {
        let subject = a.subject.as_ref().map(|s| s.0.as_str()).unwrap_or_default();
        self.db.execute(
            "INSERT INTO files (hash, subject, body) VALUES (?1, ?2, ?3) ON CONFLICT (hash, subject) DO UPDATE SET body = excluded.body",
            vals![&a.hash, subject, json(a)?],
        )
    }

    fn files(&self) -> Result<Vec<Artifact>> {
        self.db
            .query("SELECT body FROM files ORDER BY hash, subject", &[])?
            .iter()
            .map(|r| parse(&r[0]))
            .collect()
    }

    fn files_of(&self, subject: &Id) -> Result<Vec<Artifact>> {
        self.db
            .query(
                "SELECT body FROM files WHERE subject = ?1 ORDER BY hash",
                vals![subject],
            )?
            .iter()
            .map(|r| parse(&r[0]))
            .collect()
    }

    /// Whoever records many changes says so, renews it while it works, and takes it back when they are
    /// indexed. Searches meanwhile use the index as it is.
    fn indexing(&self, on: bool) -> Result<()> {
        if on {
            let now = chrono::Utc::now().timestamp() as u64;
            self.db.execute(
                "INSERT INTO meta (k, v) VALUES ('indexing', ?1) ON CONFLICT (k) DO UPDATE SET v = excluded.v",
                vals![now],
            )
        } else {
            self.db.execute("DELETE FROM meta WHERE k = 'indexing'", &[])
        }
    }

    fn enqueue(&self, job: &Job) -> Result<()> {
        self.db.execute(
            "INSERT INTO jobs (key, body) VALUES (?1, ?2) ON CONFLICT (key) DO NOTHING",
            vals![job.key.as_str(), json(job)?],
        )
    }

    fn job(&self, key: &str) -> Result<Option<Job>> {
        self.db
            .query("SELECT body FROM jobs WHERE key = ?1", vals![key])?
            .first()
            .map(|r| parse(&r[0]))
            .transpose()
    }

    fn jobs(&self) -> Result<Vec<Job>> {
        self.db
            .query("SELECT body FROM jobs ORDER BY n", &[])?
            .iter()
            .map(|r| parse(&r[0]))
            .collect()
    }

    fn take_job(&self) -> Result<Option<Job>> {
        let now = chrono::Utc::now().timestamp();
        // Most calls find an empty queue; they need no write lock.
        let free = |sql: &str| self.db.query(sql, &[Val::Int(now - LEASE_SECS)]);
        const NEXT: &str = "SELECT body FROM jobs WHERE leased < ?1 ORDER BY n LIMIT 1";
        if free(NEXT)?.is_empty() {
            return Ok(None);
        }
        self.write(|| {
            let job: Option<Job> = free(NEXT)?.first().map(|r| parse(&r[0])).transpose()?;
            if let Some(j) = &job {
                self.db.execute(
                    "UPDATE jobs SET leased = ?2 WHERE key = ?1",
                    &[j.key.as_str().into(), Val::Int(now)],
                )?;
            }
            Ok(job)
        })
    }

    fn take_job_of(&self, subject: &Id) -> Result<Option<Job>> {
        let now = chrono::Utc::now().timestamp();
        self.write(|| {
            let waiting = self.db.query(
                "SELECT body FROM jobs WHERE leased < ?1 ORDER BY n",
                &[Val::Int(now - LEASE_SECS)],
            )?;
            for row in &waiting {
                let job: Job = parse(&row[0])?;
                if job.subject == *subject {
                    self.db.execute(
                        "UPDATE jobs SET leased = ?2 WHERE key = ?1",
                        &[job.key.as_str().into(), Val::Int(now)],
                    )?;
                    return Ok(Some(job));
                }
            }
            Ok(None)
        })
    }
    fn finish_job(&self, key: &str) -> Result<u64> {
        self.write(|| {
            self.db.execute("DELETE FROM jobs WHERE key = ?1", vals![key])?;
            self.advance()
        })
    }

    fn clear(&self) -> Result<()> {
        self.write(|| self.create())
    }

    fn stale(&self) -> Result<Stale> {
        index::stale(&self.db)
    }

    fn touch(&self, subject: &Id) -> Result<()> {
        index::mark(&self.db, subject)
    }

    fn index_put(&self, docs: &[PartDoc], gone: &[Id]) -> Result<()> {
        self.write(|| index::put(&self.db, docs, gone))
    }

    fn index_done(&self, head: u64, mark: i64) -> Result<()> {
        self.write(|| index::done(&self.db, head, mark))
    }

    fn index_clear(&self) -> Result<()> {
        self.write(|| {
            SqliteCache::drop_index(&self.db)?;
            self.db.batch(index::CREATE)?;
            self.db.execute("DELETE FROM meta WHERE k = 'indexed'", &[])
        })
    }

    fn search(&self, q: &IndexQuery) -> Result<IndexPage> {
        index::search(&self.db, q)
    }
}
