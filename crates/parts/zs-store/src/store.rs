use crate::blob::Blobs;
use crate::cache::SqliteCache;
use crate::sql::SqlFacts;
use crate::sqlite::{Durability, Sqlite};
use crate::{
    CacheEntry, CacheStore, Candidate, Entry, Event, FactStore, Observation, Reads, Result, Stamp,
    StoreError, must,
};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::Hash as StdHash;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zs_model::{Artifact, ArtifactKind, Claim, EntityKind, Hash, Id, Identity, Key, TermsRecord, TermsRef};

/// Facts and cache of one home: `store/` (`facts.db`, `blobs/`) and `cache/` (`cache.db`, `blobs/`). Only
/// `store/` needs a backup.
///
/// Reads are remembered until the head or the cache's generation moves; [`Store::refresh`] looks whether
/// another process moved them. A handle belongs to one thread at a time.
enum Place {
    Home(Durability),
    Shared { url: String, schema: String },
}
pub struct Store {
    home: Option<PathBuf>,
    /// Where a second handle finds the facts; `None` if only this one has them.
    place: Option<Place>,
    facts: Box<dyn FactStore>,
    cache: Box<dyn CacheStore>,
    blobs: Blobs,
    derived: Blobs,
    memo: RefCell<Memo>,
    entries: RefCell<Entries>,
}

#[derive(Default)]
struct Memo {
    head: u64,
    resolved: HashMap<Id, Option<Id>>,
    identities: HashMap<Id, Option<Arc<Identity>>>,
    kinds: HashMap<EntityKind, Vec<Arc<Identity>>>,
    children: HashMap<Id, Vec<Arc<Identity>>>,
    keys: HashMap<Key, Option<Id>>,
    claims: HashMap<Id, Vec<Arc<Claim>>>,
    candidates: HashMap<Id, Vec<Arc<Candidate>>>,
    artifacts: HashMap<Hash, Option<Arc<Artifact>>>,
    files: HashMap<Id, Vec<Arc<Artifact>>>,
    terms: HashMap<String, Option<Arc<TermsRecord>>>,
    observations: HashMap<(String, String), Option<Arc<Observation>>>,
    retracted: HashMap<u64, bool>,
}

#[derive(Default)]
struct Entries {
    generation: u64,
    by_key: HashMap<String, Option<Arc<CacheEntry>>>,
    claiming: HashMap<Id, Arc<Vec<(String, String)>>>,
    stamps: HashMap<String, Stamp>,
    /// Stamps the database does not have yet.
    unsaved: HashMap<String, Stamp>,
}

/// What a stretch of the log is about.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Touched {
    pub ids: BTreeSet<Id>,
    /// Terms changed what may be done with their data, which can concern anything.
    pub licences: bool,
}
/// Subjects remembered at most, so a scan over a large store does not keep all of it.
const REMEMBERED: usize = 100_000;

impl Store {
    pub fn open(home: &Path) -> Result<Store> {
        Store::open_as(home, Durability::Full)
    }

    /// A home that is thrown away after the run: nothing waits for the disk.
    pub fn open_scratch(home: &Path) -> Result<Store> {
        Store::open_as(home, Durability::Scratch)
    }

    fn open_as(home: &Path, durability: Durability) -> Result<Store> {
        let dir = home.join("store");
        let path = dir.join("facts.db");
        if dir.join("log.jsonl").exists() && !path.exists() {
            return Err(StoreError::Invalid(format!(
                "{} holds a store of the first version; make a new home from it with `zs migrate --from {0} --to <new home>`",
                home.display()
            )));
        }
        std::fs::create_dir_all(&dir)?;
        let facts = Box::new(SqlFacts::new(Sqlite::open(&path, durability)?)?);
        let mut s = Store::beside(home, facts, durability)?;
        s.place = Some(Place::Home(durability));
        Ok(s)
    }

    /// Another handle on the same home, for another thread. `None` if the facts are not in the home.
    pub fn another(&self) -> Result<Option<Store>> {
        let (Some(home), Some(place)) = (&self.home, &self.place) else {
            return Ok(None);
        };
        match place {
            Place::Home(durability) => Store::open_as(home, *durability),
            Place::Shared { url, schema } => Store::open_shared(home, url, schema),
        }
        .map(Some)
    }

    /// A home whose facts are in a Postgres database. Files and cache stay in the home.
    pub fn open_shared(home: &Path, url: &str, schema: &str) -> Result<Store> {
        let mut s = Store::with_facts(home, crate::open_postgres(url, schema)?)?;
        s.place = Some(Place::Shared {
            url: url.to_owned(),
            schema: schema.to_owned(),
        });
        Ok(s)
    }

    /// A home whose facts live elsewhere, such as in the shared database. Files and cache stay in the home.
    pub fn with_facts(home: &Path, facts: Box<dyn FactStore>) -> Result<Store> {
        Store::beside(home, facts, Durability::Full)
    }

    fn beside(home: &Path, facts: Box<dyn FactStore>, durability: Durability) -> Result<Store> {
        let cache = home.join("cache");
        std::fs::create_dir_all(&cache)?;
        let relaxed = match durability {
            Durability::Full => Durability::Relaxed,
            other => other,
        };
        Store::over(
            Some(home.to_path_buf()),
            facts,
            Box::new(SqliteCache::open(&cache.join("cache.db"), relaxed)?),
            Blobs::dir(&home.join("store/blobs"), durability)?,
            Blobs::dir(&cache.join("blobs"), relaxed)?,
        )
    }

    pub fn memory() -> Store {
        let facts = must(crate::memory_facts());
        let cache = Box::new(must(SqliteCache::memory()));
        must(Store::over(None, facts, cache, Blobs::memory(), Blobs::memory()))
    }

    fn over(
        home: Option<PathBuf>,
        facts: Box<dyn FactStore>,
        cache: Box<dyn CacheStore>,
        blobs: Blobs,
        derived: Blobs,
    ) -> Result<Store> {
        let s = Store {
            home,
            place: None,
            facts,
            cache,
            blobs,
            derived,
            memo: RefCell::default(),
            entries: RefCell::default(),
        };
        s.refresh()?;
        Ok(s)
    }

    pub fn home(&self) -> Option<&Path> {
        self.home.as_deref()
    }

    /// The facts themselves, for what [`Reads`] does not offer.
    pub fn facts(&self) -> &dyn FactStore {
        &*self.facts
    }

    /// The queue, counts and files of the cache. Entries go through [`Store::entry`] and [`Store::put_entry`].
    pub fn cache(&self) -> &dyn CacheStore {
        &*self.cache
    }

    pub fn head(&self) -> u64 {
        self.memo.borrow().head
    }

    pub fn generation(&self) -> u64 {
        self.entries.borrow().generation
    }

    /// Picks up what other processes wrote.
    pub fn refresh(&self) -> Result<()> {
        let head = self.facts.head()?;
        let mut m = self.memo.borrow_mut();
        if m.head != head || m.claims.len() > REMEMBERED {
            *m = Memo {
                head,
                ..Memo::default()
            };
        }
        self.moved_to(self.cache.generation()?);
        Ok(())
    }

    /// Follows the generation. Entries stay in memory only if nobody else can have replaced one.
    fn moved_to(&self, generation: u64) {
        let mut e = self.entries.borrow_mut();
        if e.generation != generation {
            let unsaved = std::mem::take(&mut e.unsaved);
            *e = Entries {
                generation,
                unsaved,
                ..Entries::default()
            };
        }
    }

    pub fn append(&self, events: Vec<Event>) -> Result<Vec<Entry>> {
        let now = zs_model::now();
        self.append_at(events.into_iter().map(|e| (now, e)).collect())
    }

    pub fn append_at(&self, events: Vec<(zs_model::Time, Event)>) -> Result<Vec<Entry>> {
        let entries = self.facts.append_at(events)?;
        if let Some(last) = entries.last() {
            *self.memo.borrow_mut() = Memo {
                head: last.seq,
                ..Memo::default()
            };
        }
        // A search may use an index that is behind. Data that may not be kept any more leaves it at once.
        let forbids =
            |e: &Entry| matches!(&e.event, Event::TermsRecorded { terms } if !terms.licence.may_store());
        if entries.iter().any(forbids) {
            self.cache.index_clear()?;
        }
        Ok(entries)
    }

    /// Runs `f` with all its appends in one transaction: a commit waits for the disk, and a thousand records
    /// need not wait a thousand times. What was appended stays also when `f` fails. Other writers wait for the
    /// end, so keep it short.
    pub fn together<T>(&self, f: impl FnOnce() -> T) -> Result<T> {
        self.facts.group(true)?;
        self.refresh()?;
        // A server goes on after a panic, and must not go on inside this transaction.
        let out = catch_unwind(AssertUnwindSafe(f));
        self.facts.group(false)?;
        out.map_or_else(|panic| resume_unwind(panic), Ok)
    }

    // --- files -----------------------------------------------------------------------------------

    /// Whether data under these terms may be written down at all, as a fact or in the cache.
    pub fn may_keep<'t>(&self, terms: impl IntoIterator<Item = &'t TermsRef>) -> Result<()> {
        for t in terms {
            if self.latest_terms(&t.id).is_some_and(|r| !r.licence.may_store()) {
                return Err(StoreError::LiveOnly(t.id.clone()));
            }
        }
        Ok(())
    }

    /// Records a file a source gave or a person pinned; `hash` and `size` are filled in. The same bytes from
    /// the same origin about the same identity are recorded once.
    pub fn put_artifact(&self, bytes: &[u8], mut meta: Artifact) -> Result<Artifact> {
        self.may_keep(&meta.terms)?;
        meta.hash = Hash::of(bytes);
        meta.size = bytes.len() as u64;
        let known = match &meta.subject {
            Some(s) => self.files_of(s, Some(meta.kind)),
            None => self
                .facts
                .artifact(&meta.hash)?
                .map(Arc::new)
                .into_iter()
                .collect(),
        };
        if let Some(a) = known
            .iter()
            .find(|a| a.hash == meta.hash && a.origin == meta.origin && a.scope == meta.scope)
        {
            return Ok((**a).clone());
        }
        self.blobs.put(&meta.hash, bytes)?;
        self.append(vec![Event::ArtifactAdded {
            artifact: meta.clone(),
        }])?;
        Ok(meta)
    }

    /// Keeps the bytes of an observation; the caller appends the event that names them.
    pub fn put_observed(&self, bytes: &[u8]) -> Result<Hash> {
        let hash = Hash::of(bytes);
        self.blobs.put(&hash, bytes)?;
        Ok(hash)
    }

    /// Takes over the file of a recorded artifact from another store.
    pub fn adopt_file(&self, hash: &Hash, file: &Path) -> Result<()> {
        self.blobs.adopt(hash, file)
    }

    /// Bytes a rule computed. They go with the cache.
    pub fn put_derived(&self, bytes: &[u8]) -> Result<Hash> {
        let hash = Hash::of(bytes);
        if !self.blobs.has(&hash) {
            self.derived.put(&hash, bytes)?;
        }
        Ok(hash)
    }

    /// Records derived bytes that no rule made, such as an emission.
    pub fn put_derived_file(&self, bytes: &[u8], mut meta: Artifact) -> Result<Artifact> {
        self.may_keep(&meta.terms)?;
        meta.hash = self.put_derived(bytes)?;
        meta.size = bytes.len() as u64;
        self.cache.put_file(&meta)?;
        Ok(meta)
    }

    pub fn has_blob(&self, hash: &Hash) -> bool {
        self.blobs.has(hash) || self.derived.has(hash)
    }

    pub fn read_artifact(&self, hash: &Hash) -> Result<Vec<u8>> {
        self.blobs.read(hash).or_else(|_| self.derived.read(hash))
    }

    // --- cache -----------------------------------------------------------------------------------

    pub fn entry(&self, key: &str) -> Option<Arc<CacheEntry>> {
        if let Some(e) = self.entries.borrow().by_key.get(key) {
            return e.clone();
        }
        let e = must(self.cache.entry(key)).map(Arc::new);
        self.entries.borrow_mut().by_key.insert(key.to_owned(), e.clone());
        e
    }

    pub fn put_entry(&self, entry: CacheEntry) -> Result<Arc<CacheEntry>> {
        self.may_keep(entry.result.terms())?;
        let before = self.generation();
        let moved = self.cache.put(&entry)?;
        if let Some(now) = moved {
            if now == before + 1 {
                self.entries.borrow_mut().generation = now;
            } else {
                self.moved_to(now);
            }
        }
        let entry = Arc::new(entry);
        let mut e = self.entries.borrow_mut();
        e.claiming.remove(&entry.subject);
        // An entry may state claims about others than its subject: the numbers a datasheet names.
        for c in entry.result.claims() {
            e.claiming.remove(&c.subject);
        }
        e.stamps.insert(entry.key.clone(), entry.verified);
        e.unsaved.remove(&entry.key);
        e.by_key.insert(entry.key.clone(), Some(entry.clone()));
        Ok(entry)
    }

    /// When the entry was last found valid.
    pub fn verified(&self, entry: &CacheEntry) -> Stamp {
        self.entries
            .borrow()
            .stamps
            .get(&entry.key)
            .copied()
            .unwrap_or(entry.verified)
    }

    pub fn set_verified(&self, entry: &CacheEntry, stamp: Stamp) {
        let mut e = self.entries.borrow_mut();
        e.stamps.insert(entry.key.clone(), stamp);
        e.unsaved.insert(entry.key.clone(), stamp);
    }

    /// Writes the stamps down, so the next process need not verify the same entries. A lost stamp costs a
    /// verification, so a failure is not an error.
    pub fn save_verified(&self) {
        let stamps: Vec<_> = self.entries.borrow_mut().unsaved.drain().collect();
        if !stamps.is_empty() {
            let _ = self.cache.verified(&stamps);
        }
    }

    /// Keys and properties of the entries that state claims about a subject.
    pub fn claiming(&self, subject: &Id) -> Arc<Vec<(String, String)>> {
        if let Some(c) = self.entries.borrow().claiming.get(subject) {
            return c.clone();
        }
        let c = Arc::new(must(self.cache.claiming(subject)));
        self.entries
            .borrow_mut()
            .claiming
            .insert(subject.clone(), c.clone());
        c
    }

    pub fn finish_job(&self, key: &str) -> Result<()> {
        let now = self.cache.finish_job(key)?;
        self.moved_to(now);
        Ok(())
    }

    /// Deletes everything derived.
    pub fn clear_cache(&self) -> Result<()> {
        self.entries.borrow_mut().unsaved.clear();
        self.cache.clear()?;
        self.derived.clear()?;
        self.moved_to(self.cache.generation()?);
        Ok(())
    }

    /// Deletes the files of a source whose terms no longer allow keeping its data, and the cache, since
    /// anything in it may rest on them. Returns how many files went. The log keeps its claims, which nothing
    /// reads any more ([`Reads`]).
    pub fn purge(&self, terms_id: &str) -> Result<usize> {
        if self.latest_terms(terms_id).is_none_or(|t| t.licence.may_store()) {
            return Err(StoreError::Invalid(format!(
                "the terms of {terms_id} allow keeping its data; record the new terms first"
            )));
        }
        // The log and not the projection: the same bytes may have come from another source as well.
        let files: Vec<Artifact> = self
            .facts
            .since(0)?
            .into_iter()
            .filter_map(|e| match e.event {
                Event::ArtifactAdded { artifact } => Some(artifact),
                Event::Observed { observation } => observation.artifact().cloned(),
                _ => None,
            })
            .collect();
        let kept: HashSet<&Hash> = files
            .iter()
            .filter(|a| self.may_keep(&a.terms).is_ok())
            .map(|a| &a.hash)
            .collect();
        let mut gone = HashSet::new();
        for a in &files {
            let of_source = a.terms.iter().any(|t| t.id == terms_id);
            if of_source && !kept.contains(&a.hash) && gone.insert(&a.hash) {
                self.blobs.remove(&a.hash)?;
            }
        }
        self.clear_cache()?;
        Ok(gone.len())
    }
    // --- facts without a place in `Reads` --------------------------------------------------------

    pub fn observation(&self, connection: &str, locator: &str) -> Option<Arc<Observation>> {
        let key = (connection.to_owned(), locator.to_owned());
        self.remember(
            |m| &mut m.observations,
            &key,
            |f| Ok(f.observation(connection, locator)?.map(Arc::new)),
        )
    }

    pub fn state(&self, ns: &str, key: &str) -> Option<serde_json::Value> {
        must(self.facts.state(ns, key))
    }

    pub fn is_retracted(&self, claim: u64) -> bool {
        self.remember(|m| &mut m.retracted, &claim, |f| f.is_retracted(claim))
    }

    pub fn candidates(&self) -> Vec<Candidate> {
        must(self.facts.candidates())
    }

    /// Drops what was remembered of the facts, for a walk over more parts than fit in memory.
    pub fn forget(&self) {
        let mut m = self.memo.borrow_mut();
        *m = Memo {
            head: m.head,
            ..Memo::default()
        };
    }

    /// What log entries after `seq` are about.
    pub fn touched_since(&self, seq: u64) -> Result<Touched> {
        let mut licences = false;
        let mut out = BTreeSet::new();
        for e in self.facts.since(seq)? {
            match e.event {
                Event::IdentityCreated { identity } => {
                    out.insert(identity.id);
                }
                Event::KeyAdded { id, .. } | Event::ParentAdded { id, .. } => {
                    out.insert(id);
                }
                Event::AliasAdded { .. } => {}
                Event::Merged { from, into, .. } => {
                    out.extend([from, into]);
                }
                Event::Unmerged { from } | Event::Split { from, .. } => {
                    // The one it was merged into loses what is its own again.
                    out.extend(self.resolve(&from));
                    out.insert(from);
                }
                Event::ClaimAdded { claim } => {
                    out.insert(claim.subject);
                }
                Event::ClaimRetracted { claim, .. } => {
                    out.extend(self.facts.claim(claim)?.map(|c| c.subject));
                }
                Event::ArtifactAdded { artifact } => out.extend(artifact.subject),
                Event::CandidateFound { candidate } => {
                    out.extend([candidate.a, candidate.b]);
                }
                Event::CandidateResolved { a, b, .. } => {
                    out.extend([a, b]);
                }
                Event::TermsRecorded { terms } => {
                    let before = TermsRef {
                        id: terms.id,
                        version: terms.version.saturating_sub(1),
                    };
                    let before = self.facts.terms(&before)?;
                    licences |= before.is_some_and(|b| b.licence != terms.licence);
                }
                Event::State { ns, key, .. } => {
                    // An offer is filed under its connection and code, and so is the record of the sync.
                    if ns == "offers"
                        && let Some((connection, sku)) = key.split_once('/')
                        && let Some(v) = self.state(&format!("sync.{connection}"), sku)
                        && let Some(id) = v["id"].as_str()
                    {
                        out.insert(Id(id.to_owned()));
                    }
                }
                Event::ChangeSet(_)
                | Event::Observed { .. }
                | Event::StateDeleted { .. }
                | Event::Activity { .. } => {}
            }
        }
        Ok(Touched { ids: out, licences })
    }
    fn remember<K: Eq + StdHash + Clone, V: Clone>(
        &self,
        map: fn(&mut Memo) -> &mut HashMap<K, V>,
        key: &K,
        read: impl FnOnce(&dyn FactStore) -> Result<V>,
    ) -> V {
        if let Some(v) = map(&mut self.memo.borrow_mut()).get(key) {
            return v.clone();
        }
        let v = must(read(&*self.facts));
        map(&mut self.memo.borrow_mut()).insert(key.clone(), v.clone());
        v
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.save_verified();
    }
}

fn arcs<T>(v: Vec<T>) -> Vec<Arc<T>> {
    v.into_iter().map(Arc::new).collect()
}

/// The facts alone, without what rules derived from them.
///
/// Claims and files whose source has since forbidden keeping its data are in the log and are not read.
impl Reads for Store {
    fn resolve(&self, id: &Id) -> Option<Id> {
        self.remember(|m| &mut m.resolved, id, |f| f.resolve(id))
    }

    fn identity_raw(&self, id: &Id) -> Option<Arc<Identity>> {
        self.remember(
            |m| &mut m.identities,
            id,
            |f| Ok(f.identity_raw(id)?.map(Arc::new)),
        )
    }

    fn lookup(&self, key: &Key) -> Option<Id> {
        self.remember(|m| &mut m.keys, key, |f| f.lookup(key))
    }

    fn keys(&self, namespace: &str, prefix: &str) -> Vec<(Key, Id)> {
        must(self.facts.keys(namespace, prefix))
    }

    fn identities(&self, kind: EntityKind) -> Vec<Arc<Identity>> {
        self.remember(|m| &mut m.kinds, &kind, |f| Ok(arcs(f.identities(kind)?)))
    }

    fn children(&self, parent: &Id) -> Vec<Arc<Identity>> {
        self.remember(|m| &mut m.children, parent, |f| Ok(arcs(f.children(parent)?)))
    }

    fn claims(&self, subject: &Id) -> Vec<Arc<Claim>> {
        let mut v = self.remember(|m| &mut m.claims, subject, |f| Ok(arcs(f.claims(subject)?)));
        v.retain(|c| self.may_keep([&c.terms]).is_ok());
        v
    }

    fn claims_of(&self, subject: &Id, properties: &[&str]) -> Vec<Arc<Claim>> {
        let mut v = self.claims(subject);
        v.retain(|c| properties.contains(&c.property.as_str()));
        v
    }

    fn candidates_of(&self, id: &Id) -> Vec<Arc<Candidate>> {
        self.remember(|m| &mut m.candidates, id, |f| Ok(arcs(f.candidates_of(id)?)))
    }

    fn artifact(&self, hash: &Hash) -> Option<Arc<Artifact>> {
        self.remember(
            |m| &mut m.artifacts,
            hash,
            |f| Ok(f.artifact(hash)?.map(Arc::new)),
        )
    }

    fn files_of(&self, subject: &Id, kind: Option<ArtifactKind>) -> Vec<Arc<Artifact>> {
        let mut v = self.remember(
            |m| &mut m.files,
            subject,
            |f| Ok(arcs(f.artifacts_of(subject, None)?)),
        );
        v.retain(|a| kind.is_none_or(|k| a.kind == k) && self.may_keep(&a.terms).is_ok());
        v
    }

    fn latest_terms(&self, id: &str) -> Option<Arc<TermsRecord>> {
        self.remember(
            |m| &mut m.terms,
            &id.to_owned(),
            |f| Ok(f.latest_terms(id)?.map(Arc::new)),
        )
    }
}
