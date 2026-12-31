use crate::ctx::{Ctx, Mode, Outcome};
use crate::{Answer, Goal, Plan, Reader, Received, Request, Rule, View};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use zs_model::{Artifact, ArtifactKind, Hash, Id, Scope};
use zs_store::{CacheEntry, Computed, Event, Fingerprint, Job, Observation, Seen, Stamp, Store};

/// Jobs taken at once. They stay leased until they are finished, so not the whole queue.
const BATCH: usize = 128;

/// Gets the bytes behind a locator of a connection. Only [`Planner::work`] downloads.
pub trait Fetch {
    fn document(&mut self, connection: &str, locator: &str) -> Result<Vec<u8>, String>;
}

/// A job that ran, with its artifact or the reason why there is none.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub job: Job,
    pub result: Result<Hash, String>,
}

/// A job this process has taken, with its result if another thread could compute it already.
pub struct Taken {
    job: Job,
    entry: Option<CacheEntry>,
}

/// The rules in force. Cheap to clone, and without state of its own: everything lives in the [`Store`].
#[derive(Clone)]
pub struct Planner {
    inner: Arc<Rules>,
}

struct Rules {
    rules: Vec<Box<dyn Rule>>,
    digest: u64,
    checked: AtomicU64,
}

impl Planner {
    pub fn new(mut rules: Vec<Box<dyn Rule>>) -> Planner {
        rules.sort_by_key(|r| (r.degraded(), r.cost(), r.priority()));
        let names: Vec<(String, bool)> = rules.iter().map(|r| (r.name(), r.degraded())).collect();
        let digest = Fingerprint::of(&names).0;
        Planner {
            inner: Arc::new(Rules {
                rules,
                digest,
                checked: AtomicU64::new(0),
            }),
        }
    }

    /// The routes to a kind, preferred first.
    pub fn rules_for(&self, kind: ArtifactKind) -> impl Iterator<Item = &dyn Rule> {
        self.inner
            .rules
            .iter()
            .map(|r| r.as_ref())
            .filter(move |r| r.output() == kind)
    }

    pub fn rule(&self, id: &str) -> Option<&dyn Rule> {
        self.inner.rules.iter().map(|r| r.as_ref()).find(|r| r.id() == id)
    }

    pub(crate) fn digest(&self) -> u64 {
        self.inner.digest
    }

    pub(crate) fn count_check(&self) {
        self.inner.checked.fetch_add(1, Ordering::Relaxed);
    }

    /// How many entries had their reads compared so far. Asking twice about an unchanged store adds none.
    pub fn entries_checked(&self) -> u64 {
        self.inner.checked.load(Ordering::Relaxed)
    }

    fn ctx<'a>(&self, store: &'a Store, job: Option<String>) -> Rc<Ctx<'a>> {
        Rc::new(Ctx::new(self.clone(), store, job))
    }

    /// The part world as surfaces read it: facts and the claims of valid entries. Derives nothing.
    pub fn reader<'a>(&self, store: &'a Store) -> Reader<'a> {
        Reader::new(self.ctx(store, None))
    }

    /// Answers a goal, running cheap rules and queueing jobs.
    pub fn need(&self, store: &Store, goal: &Goal) -> Answer {
        self.ctx(store, None).settle(goal)
    }

    /// Every route to a goal on its own, preferred first.
    pub fn routes(&self, store: &Store, goal: &Goal) -> Vec<(String, Answer)> {
        let ctx = self.ctx(store, None);
        self.rules_for(goal.kind)
            .map(|r| (r.name(), ctx.outcome(r, &goal.subject, Mode::Need).answer(r)))
            .collect()
    }

    /// The answer to a goal if it is known and still holds. Lists and thumbnails use this.
    pub fn cached(&self, store: &Store, goal: &Goal) -> Option<Answer> {
        self.ctx(store, None).answer(goal, Mode::Peek)
    }

    /// Runs up to `limit` queued jobs, oldest first.
    pub fn work(&self, store: &Store, fetch: &mut dyn Fetch, limit: usize) -> Result<Vec<Done>, String> {
        let mut out = Vec::new();
        while out.len() < limit {
            let taken = self.take(store, limit - out.len())?;
            if taken.is_empty() {
                break;
            }
            for t in taken {
                out.push(self.finish(store, fetch, t)?);
            }
        }
        Ok(out)
    }

    /// Takes up to `limit` jobs and computes on all cores what can be computed without a download or another
    /// result. A rule only reads, so that is safe on a second handle; nothing is written before
    /// [`Planner::finish`], which checks the reads again.
    pub fn take(&self, store: &Store, limit: usize) -> Result<Vec<Taken>, String> {
        let mut jobs = Vec::new();
        while jobs.len() < limit.min(BATCH)
            && let Some(job) = store.cache().take_job().map_err(|e| e.to_string())?
        {
            jobs.push(job);
        }
        let entries = self.ahead(store, &jobs)?;
        Ok(jobs
            .into_iter()
            .zip(entries)
            .map(|(job, entry)| Taken { job, entry })
            .collect())
    }

    /// Takes the oldest job about one subject.
    pub fn take_for(&self, store: &Store, subject: &Id) -> Result<Option<Taken>, String> {
        let job = store.cache().take_job_of(subject).map_err(|e| e.to_string())?;
        Ok(job.map(|job| Taken { job, entry: None }))
    }
    fn ahead(&self, store: &Store, jobs: &[Job]) -> Result<Vec<Option<CacheEntry>>, String> {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let mut handles = Vec::new();
        for _ in 0..threads.min(jobs.len()) {
            // One job alone gains nothing from a second handle.
            if jobs.len() < 2 {
                break;
            }
            match store.another().map_err(|e| e.to_string())? {
                Some(s) => handles.push(s),
                None => break,
            }
        }
        let entries: Vec<Mutex<Option<CacheEntry>>> = jobs.iter().map(|_| Mutex::new(None)).collect();
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for s in handles {
                scope.spawn(|| {
                    let s = s;
                    while let Some(i) = Some(next.fetch_add(1, Ordering::Relaxed)).filter(|i| *i < jobs.len())
                    {
                        let e = Ctx::compute_ahead(self.clone(), &s, &jobs[i]);
                        *entries[i].lock().unwrap_or_else(|e| e.into_inner()) = e;
                    }
                });
            }
        });
        Ok(entries
            .into_iter()
            .map(|e| e.into_inner().unwrap_or_else(|e| e.into_inner()))
            .collect())
    }

    /// Runs a taken job to its end and stores the result.
    pub fn finish(&self, store: &Store, fetch: &mut dyn Fetch, taken: Taken) -> Result<Done, String> {
        let Taken { job, entry } = taken;
        if let Some(entry) = entry {
            store.refresh().map_err(|e| e.to_string())?;
            // Never verified, so its reads are compared with what the jobs before it wrote.
            let entry = CacheEntry {
                verified: Stamp::default(),
                ..entry
            };
            store.put_entry(entry).map_err(|e| e.to_string())?;
        }
        let result = self.run_job(store, fetch, &job);
        store.finish_job(&job.key).map_err(|e| e.to_string())?;
        Ok(Done { job, result })
    }

    fn run_job(&self, store: &Store, fetch: &mut dyn Fetch, job: &Job) -> Result<Hash, String> {
        let rule = self
            .rule(&job.rule)
            .filter(|r| r.version() == job.version)
            .ok_or("the rule no longer exists at that version")?;
        let ctx = self.ctx(store, Some(job.key.clone()));
        let plan = rule.plan(&View::for_rule(ctx, Mode::Need, rule), &job.subject);
        if let Plan::Fetch(request) = plan
            && store
                .observation(&request.connection, &request.locator)
                .is_none_or(|o| !o.is_settled())
        {
            self.observe(store, fetch, rule, &request)?;
        }
        // A fresh context: the observation moved the head.
        match self
            .ctx(store, Some(job.key.clone()))
            .outcome(rule, &job.subject, Mode::Need)
        {
            Outcome::Settled(e) => match &e.result {
                Computed::Output { artifact, .. } => Ok(artifact.hash.clone()),
                Computed::Failed { reason, .. } | Computed::Skipped { reason, .. } => Err(reason.clone()),
                Computed::Answer { .. } => Err("an answer is not a job".into()),
            },
            Outcome::Pending(w) => Err(format!("waits for {}", w.route)),
            Outcome::Unknown => Err("the rule needs its own output".into()),
        }
    }

    /// Asks the connection and records what it said. A refusal is recorded too, so nothing asks again until
    /// a person does.
    fn observe(
        &self,
        store: &Store,
        fetch: &mut dyn Fetch,
        rule: &dyn Rule,
        r: &Request,
    ) -> Result<(), String> {
        // Asked before the download: the bytes would be on the disk before the log could refuse them.
        let answer = match store.may_keep([&r.terms]) {
            Ok(()) => download(fetch, rule, r),
            Err(refused) => Err(refused.to_string()),
        };
        let seen = match answer {
            Ok((bytes, media_type)) => Seen::Fetched {
                artifact: Artifact {
                    hash: store.put_observed(&bytes).map_err(|e| e.to_string())?,
                    kind: rule.output(),
                    media_type,
                    subject: None,
                    origin: r.connection.clone(),
                    inputs: vec![],
                    terms: vec![r.terms.clone()],
                    scope: Scope::Public,
                    created: zs_model::now(),
                    size: bytes.len() as u64,
                    labels: vec![r.locator.clone()],
                },
            },
            Err(reason) => Seen::Failed { reason },
        };
        let observation = Observation {
            connection: r.connection.clone(),
            locator: r.locator.clone(),
            time: zs_model::now(),
            upstream: r.upstream.clone(),
            seen,
        };
        store
            .append(vec![Event::Observed { observation }])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The key under which the result of a rule about a subject is kept.
    pub fn entry_key(rule: &dyn Rule, subject: &Id) -> String {
        zs_store::CacheEntry::key(rule.id(), rule.version(), subject, "")
    }
}

fn download(fetch: &mut dyn Fetch, rule: &dyn Rule, r: &Request) -> Result<(Vec<u8>, String), String> {
    let bytes = fetch.document(&r.connection, &r.locator)?;
    match rule.receive(&r.locator, &bytes) {
        Received::Keep { media_type } => Ok((bytes, media_type)),
        Received::Reject { reason } => Err(reason),
        Received::Follow { locator } => {
            let bytes = fetch.document(&r.connection, &locator)?;
            match rule.receive(&locator, &bytes) {
                Received::Keep { media_type } => Ok((bytes, media_type)),
                Received::Reject { reason } => Err(format!("{reason} (linked from {})", r.locator)),
                Received::Follow { .. } => {
                    Err(format!("{locator}, linked from {}, is another page", r.locator))
                }
            }
        }
    }
}
