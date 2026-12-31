//! One question to the planner: finds entries, checks their reads, computes what does not hold.

use crate::planner::Planner;
use crate::view::View;
use crate::{Answer, Content, Cost, Failure, Goal, Output, Plan, Reason, Rule, Wait, Why};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use zs_model::{Artifact, Claim, Hash, Id, Scope, TermsRef, Time};
use zs_store::{
    CacheEntry, Computed, Fingerprint, Job, ReadKey, Reads, Seen, Stamp, Store, StoreError, derived_claim_id,
    must,
};

/// What checking an entry may do when one of its reads rests on something out of date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Nothing: the entry does not hold.
    Peek,
    /// Run cheap rules, but queue nothing: reading a claim is no reason to start an extraction.
    Quiet,
    /// Run cheap rules and queue jobs.
    Need,
}

#[derive(Clone)]
pub(crate) enum Outcome {
    Settled(Arc<CacheEntry>),
    Pending(Wait),
    /// Not known without running something, or the rule is asked for while it runs.
    Unknown,
}

impl Outcome {
    pub fn answer(&self, rule: &dyn Rule) -> Answer {
        let impossible = |why: Why| Answer::Impossible {
            reasons: vec![Reason::new(rule.name(), why)],
        };
        match self {
            Outcome::Settled(e) => match &e.result {
                Computed::Output { artifact, losses, .. } if rule.degraded() => Answer::Degraded {
                    artifact: artifact.hash.clone(),
                    route: rule.name(),
                    losses: losses.clone(),
                },
                Computed::Output { artifact, .. } => Answer::Ready {
                    artifact: artifact.hash.clone(),
                    route: rule.name(),
                },
                Computed::Failed { reason, code, .. } | Computed::Skipped { reason, code } => {
                    impossible(Why::new(code, reason))
                }
                Computed::Answer { .. } => impossible("no route".into()),
            },
            Outcome::Pending(w) => Answer::Pending {
                job: w.job.clone(),
                route: w.route.clone(),
            },
            Outcome::Unknown => impossible(Why::new("cycle", "needs its own output")),
        }
    }

    pub fn artifact(&self) -> Option<&Artifact> {
        match self {
            Outcome::Settled(e) => e.result.artifact(),
            _ => None,
        }
    }

    /// What an answer reads of a route.
    fn fingerprint(&self, rule: &dyn Rule) -> Option<Fingerprint> {
        match self {
            Outcome::Unknown => None,
            o => Some(Fingerprint::of(&o.answer(rule))),
        }
    }

    /// What a rule reads of a route.
    pub fn route_fingerprint(&self) -> Option<Fingerprint> {
        match self {
            Outcome::Unknown => None,
            o => Some(Fingerprint::of(&o.artifact().map(|a| &a.hash))),
        }
    }
}

const ANSWER: &str = "answer";
const ANSWER_VERSION: u32 = 2;

pub(crate) fn goal_fingerprint(a: &Answer) -> Fingerprint {
    match a.artifact() {
        // The route is left out: a new rule version with the same bytes changes nothing for the reader.
        Some(h) => Fingerprint::of(h),
        None => Fingerprint::of(a),
    }
}

pub(crate) struct Ctx<'a> {
    pub planner: Planner,
    pub store: &'a Store,
    /// The key of the job being worked on, the one expensive rule that may run.
    job: Option<String>,
    /// Another thread computes ahead: nothing is stored, and a result that would need another one first is
    /// given up (`missed`).
    ahead: bool,
    missed: Cell<bool>,
    /// Entries being checked or computed. Meeting one again is a cycle.
    stack: RefCell<Vec<String>>,
    /// A cycle was cut below: nothing on the stack may be kept, it saw half a world.
    cut: Cell<bool>,
    /// Rules found waiting for a job at a stamp, so reading claims plans them once.
    waiting: RefCell<HashMap<String, (Stamp, Wait)>>,
}

impl Drop for Ctx<'_> {
    fn drop(&mut self) {
        self.store.save_verified();
    }
}

impl<'a> Ctx<'a> {
    pub fn new(planner: Planner, store: &'a Store, job: Option<String>) -> Ctx<'a> {
        must(store.refresh());
        Ctx {
            planner,
            store,
            job,
            ahead: false,
            missed: Cell::new(false),
            stack: RefCell::default(),
            cut: Cell::new(false),
            waiting: RefCell::default(),
        }
    }

    /// The entry a job would make, without writing it, if everything it rests on is there.
    pub fn compute_ahead(planner: Planner, store: &'a Store, job: &Job) -> Option<CacheEntry> {
        let rules = planner.clone();
        let rule = rules.rule(&job.rule).filter(|r| r.version() == job.version)?;
        let mut ctx = Ctx::new(planner, store, Some(job.key.clone()));
        ctx.ahead = true;
        let ctx = Rc::new(ctx);
        if ctx.valid(&job.key, Mode::Need).is_some() {
            return None;
        }
        let entry = ctx
            .enter(&job.key, || ctx.compute(rule, &job.subject, &job.key, Mode::Need))?
            .ok()?;
        (ctx.whole() && !ctx.missed.get()).then_some(entry)
    }

    fn stamp(&self) -> Stamp {
        Stamp {
            head: self.store.head(),
            generation: self.store.generation(),
            rules: self.planner.digest(),
        }
    }

    /// Runs `f` with `key` on the stack; `None` if it is there already.
    fn enter<T>(&self, key: &str, f: impl FnOnce() -> T) -> Option<T> {
        if self.stack.borrow().iter().any(|k| k == key) {
            self.cut.set(true);
            return None;
        }
        self.stack.borrow_mut().push(key.to_owned());
        let r = f();
        self.stack.borrow_mut().pop();
        Some(r)
    }

    /// Forgets a cut once nothing on the stack was part of it.
    fn whole(&self) -> bool {
        let whole = !self.cut.get();
        if self.stack.borrow().is_empty() {
            self.cut.set(false);
        }
        whole
    }

    /// The entry under a key if every read it made still has its fingerprint.
    fn valid(self: &Rc<Self>, key: &str, mode: Mode) -> Option<Arc<CacheEntry>> {
        let e = self.store.entry(key)?;
        let now = self.stamp();
        if self.store.verified(&e) == now {
            return Some(e);
        }
        self.planner.count_check();
        let holds = self.enter(key, || {
            // In the order they were made: a later read may only have been made because of an earlier one.
            e.reads
                .iter()
                .all(|(k, f)| self.fingerprint(k, mode) == Some(*f))
                && e.result
                    .artifact()
                    .is_none_or(|a| self.store.has_blob(&a.hash))
                // A source may forbid keeping its data after it was kept.
                && self.store.may_keep(e.result.terms()).is_ok()
        })?;
        // Checking may have computed something; then the early reads were compared with an older cache.
        if self.whole() && holds && self.stamp() == now {
            self.store.set_verified(&e, now);
        }
        holds.then_some(e)
    }

    fn fingerprint(self: &Rc<Self>, key: &ReadKey, mode: Mode) -> Option<Fingerprint> {
        match key {
            ReadKey::Goal { subject, kind } => self
                .answer(&Goal::new(subject.clone(), *kind), mode)
                .map(|a| goal_fingerprint(&a)),
            ReadKey::Route { rule, subject } => {
                let planner = self.planner.clone();
                self.outcome(planner.rule(rule)?, subject, mode)
                    .route_fingerprint()
            }
            ReadKey::Outcome { rule, subject } => {
                let planner = self.planner.clone();
                let rule = planner.rule(rule)?;
                self.outcome(rule, subject, mode).fingerprint(rule)
            }
            ReadKey::Rules(kind) => Some(self.order(*kind)),
            other => View::fingerprint(self.clone(), mode, other),
        }
    }

    fn order(&self, kind: zs_model::ArtifactKind) -> Fingerprint {
        Fingerprint::of(&self.planner.rules_for(kind).map(|r| r.id()).collect::<Vec<_>>())
    }

    /// What a rule makes of a subject.
    pub fn outcome(self: &Rc<Self>, rule: &dyn Rule, subject: &Id, mode: Mode) -> Outcome {
        let key = Planner::entry_key(rule, subject);
        if let Some(e) = self.valid(&key, mode) {
            return Outcome::Settled(e);
        }
        if self.ahead {
            self.missed.set(true);
            return Outcome::Unknown;
        }
        if mode == Mode::Peek {
            return match must(self.store.cache().job(&key)) {
                Some(_) => Outcome::Pending(Wait {
                    job: key,
                    route: rule.name(),
                    queued: true,
                }),
                None => Outcome::Unknown,
            };
        }
        if mode == Mode::Quiet
            && let Some((at, wait)) = self.waiting.borrow().get(&key)
            && *at == self.stamp()
        {
            return Outcome::Pending(wait.clone());
        }
        let computed = self.enter(&key, || self.compute(rule, subject, &key, mode));
        let whole = self.whole();
        match computed {
            None => Outcome::Unknown,
            Some(Err(wait)) => {
                if whole {
                    self.waiting
                        .borrow_mut()
                        .insert(key, (self.stamp(), wait.clone()));
                }
                Outcome::Pending(wait)
            }
            Some(Ok(entry)) => Outcome::Settled(self.keep(entry, whole)),
        }
    }

    /// Stores a computed entry. `entry.verified` is the stamp before it was computed.
    fn keep(&self, mut entry: CacheEntry, whole: bool) -> Arc<CacheEntry> {
        if !whole {
            return Arc::new(entry);
        }
        let undisturbed = entry.verified == self.stamp();
        if !undisturbed {
            entry.verified = Stamp::default();
        }
        let entry = must(self.store.put_entry(entry));
        // Its own result cannot be among its reads, so the generation it just moved does not count.
        if undisturbed {
            self.store.set_verified(&entry, self.stamp());
        }
        entry
    }

    fn compute(
        self: &Rc<Self>,
        rule: &dyn Rule,
        subject: &Id,
        key: &str,
        mode: Mode,
    ) -> Result<CacheEntry, Wait> {
        let started = self.stamp();
        let view = View::for_rule(self.clone(), mode, rule);
        let result = match rule.plan(&view, subject) {
            Plan::NotApplicable(Why { code, detail }) => Computed::Skipped { reason: detail, code },
            Plan::Waits(w) => return Err(w),
            Plan::Fetch(r) => match view
                .observation(&r.connection, &r.locator)
                .map(|o| o.seen.clone())
            {
                Some(Seen::Fetched { artifact }) => self.run(rule, &view, subject, &[artifact.hash]),
                Some(Seen::Failed { reason }) => failed(Why::new("download_failed", reason)),
                Some(Seen::Asked { .. }) | None => return Err(self.defer(rule, subject, key, mode)),
            },
            Plan::Inputs(inputs) => {
                if rule.cost() == Cost::Job && self.job.as_deref() != Some(key) {
                    return Err(self.defer(rule, subject, key, mode));
                }
                self.run(rule, &view, subject, &inputs)
            }
        };
        Ok(CacheEntry {
            key: key.to_owned(),
            rule: rule.id().to_owned(),
            version: rule.version(),
            subject: subject.clone(),
            params: String::new(),
            reads: view.into_reads(),
            result,
            verified: started,
        })
    }

    fn defer(&self, rule: &dyn Rule, subject: &Id, key: &str, mode: Mode) -> Wait {
        if mode == Mode::Need && !self.ahead {
            must(self.store.cache().enqueue(&Job {
                key: key.to_owned(),
                rule: rule.id().to_owned(),
                version: rule.version(),
                subject: subject.clone(),
                kind: rule.output(),
            }));
        }
        let queued = mode == Mode::Need || must(self.store.cache().job(key)).is_some();
        Wait {
            job: key.to_owned(),
            route: rule.name(),
            queued,
        }
    }

    /// The result instead of one that may not be written down. Reads the terms only then, so that new terms
    /// are no reason to run everything again.
    fn live_only<'t>(&self, view: &View, terms: impl Iterator<Item = &'t TermsRef>) -> Option<Computed> {
        let refused = self.store.may_keep(terms).err()?;
        if let StoreError::LiveOnly(id) = &refused {
            view.latest_terms(id);
        }
        Some(failed(Why::new("licence", refused.to_string())))
    }

    fn run(&self, rule: &dyn Rule, view: &View, subject: &Id, inputs: &[Hash]) -> Computed {
        if self.missed.get() {
            return failed("computed ahead of its inputs".into());
        }
        let read: Vec<Arc<Artifact>> = inputs.iter().filter_map(|h| view.artifact(h)).collect();
        let out = match rule.run(view, subject, inputs) {
            Ok(out) => out,
            Err(Failure { why, mut claims }) => {
                match one_scope(
                    read.iter()
                        .map(|a| &a.scope)
                        .chain(claims.iter().map(|c| &c.scope)),
                ) {
                    Ok(scope) => claims.iter_mut().for_each(|c| c.scope = scope.clone()),
                    Err(why) => return failed(why),
                }
                return self
                    .live_only(view, claims.iter().map(|c| &c.terms))
                    .unwrap_or_else(|| Computed::Failed {
                        reason: why.detail,
                        code: why.code,
                        claims: stated(rule, claims, None),
                    });
            }
        };
        let Output {
            content,
            media_type,
            mut labels,
            terms,
            losses,
            mut claims,
            scope,
        } = out;
        if !claims.is_empty() && !rule.states_claims() {
            return failed("returns claims without declaring it (`Rule::states_claims`)".into());
        }
        let scopes = read.iter().map(|a| &a.scope).chain([&scope]);
        let scope = match one_scope(scopes.chain(claims.iter().map(|c| &c.scope))) {
            Ok(scope) => scope,
            Err(why) => return failed(why),
        };
        for c in &mut claims {
            c.scope = scope.clone();
        }
        let terms = zs_terms::merge_refs(read.iter().map(|a| a.terms.as_slice()).chain([terms.as_slice()]));
        let all = terms.iter().chain(claims.iter().map(|c| &c.terms));
        if let Some(refused) = self.live_only(view, all) {
            return refused;
        }
        let artifact = match content {
            Content::Recorded(h) => match view.artifact(&h) {
                Some(a) => Artifact {
                    subject: Some(subject.clone()),
                    scope,
                    ..(*a).clone()
                },
                None => {
                    return failed(format!("{h} is not recorded").into());
                }
            },
            Content::Bytes(bytes) => {
                if rule.degraded() {
                    labels.push("degraded".into());
                }
                Artifact {
                    hash: must(self.store.put_derived(&bytes)),
                    kind: rule.output(),
                    media_type,
                    subject: Some(subject.clone()),
                    origin: rule.name(),
                    inputs: inputs.to_vec(),
                    terms,
                    scope,
                    created: zs_model::now(),
                    size: bytes.len() as u64,
                    labels,
                }
            }
        };
        let claims = stated(rule, claims, Some(&artifact.hash));
        Computed::Output {
            artifact,
            claims,
            losses,
        }
    }

    /// The answer to a goal; `None` when peeking finds none that holds.
    pub fn answer(self: &Rc<Self>, goal: &Goal, mode: Mode) -> Option<Answer> {
        let key = answer_key(goal);
        if let Some(e) = self.valid(&key, mode)
            && let Computed::Answer { answer } = &e.result
            && let Ok(a) = serde_json::from_value(answer.clone())
        {
            return Some(a);
        }
        if mode == Mode::Peek {
            return None;
        }
        if self.ahead {
            self.missed.set(true);
            return Some(Answer::Impossible { reasons: vec![] });
        }
        let started = self.stamp();
        let chosen = self.enter(&key, || self.choose(goal, mode));
        let whole = self.whole();
        let Some((answer, reads, queued)) = chosen else {
            return Some(Answer::Impossible {
                reasons: vec![Reason::new(
                    "",
                    Why::new("cycle", format!("cycle at {}", goal.key())),
                )],
            });
        };
        // "Pending" on a job nobody queued is not worth keeping.
        self.keep(
            CacheEntry {
                key,
                rule: ANSWER.into(),
                version: ANSWER_VERSION,
                subject: goal.subject.clone(),
                params: goal.kind.name().into(),
                reads,
                result: Computed::Answer {
                    answer: serde_json::to_value(&answer).expect("answers serialize"),
                },
                verified: started,
            },
            whole && queued,
        );
        Some(answer)
    }

    /// Tries the routes in order. Also returns what was read and whether everything it waits for is queued.
    fn choose(self: &Rc<Self>, goal: &Goal, mode: Mode) -> (Answer, Vec<(ReadKey, Fingerprint)>, bool) {
        let planner = self.planner.clone();
        let mut reads = vec![(ReadKey::Rules(goal.kind), self.order(goal.kind))];
        let mut reasons = Vec::new();
        let mut pending = None;
        let mut queued = true;
        for rule in planner.rules_for(goal.kind) {
            let outcome = self.outcome(rule, &goal.subject, mode);
            if let Some(f) = outcome.fingerprint(rule) {
                reads.push((
                    ReadKey::Outcome {
                        rule: rule.id().into(),
                        subject: goal.subject.clone(),
                    },
                    f,
                ));
            }
            if let Outcome::Pending(w) = &outcome {
                queued &= w.queued;
            }
            match outcome.answer(rule) {
                Answer::Impossible { reasons: why } => reasons.extend(why),
                p @ Answer::Pending { .. } => {
                    pending.get_or_insert(p);
                }
                found => return (found, reads, queued),
            }
        }
        if reasons.is_empty() {
            let why = format!("no rule produces {}", goal.kind.name());
            reasons.push(Reason::new("", Why::new("no_rule", why)));
        }
        (pending.unwrap_or(Answer::Impossible { reasons }), reads, queued)
    }

    /// Answers a goal and asks again while answering still moved the cache, so the answer returned is one
    /// that holds.
    pub fn settle(self: &Rc<Self>, goal: &Goal) -> Answer {
        let key = answer_key(goal);
        let mut answer = None;
        for _ in 0..4 {
            answer = self.answer(goal, Mode::Need);
            let holds = self
                .store
                .entry(&key)
                .is_some_and(|e| self.store.verified(&e) == self.stamp());
            if holds {
                break;
            }
        }
        answer.unwrap_or(Answer::Impossible { reasons: vec![] })
    }

    /// The claims a valid entry states, as readers see them: without the retracted ones, anchored in the
    /// recorded document instead of the text derived from it, and as old as that document.
    pub fn claims_in(&self, e: &CacheEntry, subject: &Id, want: impl Fn(&str) -> bool) -> Vec<Arc<Claim>> {
        let mut roots: HashMap<Hash, Option<(Hash, Time)>> = HashMap::new();
        let mut root = |h: &Hash| {
            roots
                .entry(h.clone())
                .or_insert_with(|| self.recorded_behind(h, &e.subject))
                .clone()
        };
        e.result
            .claims()
            .iter()
            .filter(|c| c.subject == *subject && want(&c.property) && !self.store.is_retracted(c.id))
            .map(|c| {
                let mut c = c.clone();
                for a in &mut c.evidence {
                    if let Some((h, _)) = root(&a.document) {
                        a.document = h;
                    }
                }
                if let Some((h, time)) = root(&Hash(c.source.record.clone())) {
                    c.source.record = h.0;
                    c.recorded = time;
                }
                Arc::new(c)
            })
            .collect()
    }

    /// Follows the first input of derived files down to a recorded one.
    fn recorded_behind(&self, hash: &Hash, subject: &Id) -> Option<(Hash, Time)> {
        let mut hash = hash.clone();
        let mut seen = HashSet::new();
        while seen.insert(hash.clone()) {
            if let Some(a) = self.store.artifact(&hash) {
                return Some((hash, a.created));
            }
            let key = must(self.store.cache().producers(&hash, Some(subject))).pop()?;
            hash = self.store.entry(&key)?.result.artifact()?.inputs.first()?.clone();
        }
        None
    }
}

fn answer_key(goal: &Goal) -> String {
    CacheEntry::key(ANSWER, ANSWER_VERSION, &goal.subject, goal.kind.name())
}

fn failed(why: Why) -> Computed {
    Computed::Failed {
        reason: why.detail,
        code: why.code,
        claims: vec![],
    }
}

/// Whose a result is that rests on these: the tenant's as soon as one input is. Nobody may read what two
/// tenants own together, so such a result is not made.
fn one_scope<'a>(scopes: impl Iterator<Item = &'a Scope>) -> Result<Scope, Why> {
    let mut whose = &Scope::Public;
    for s in scopes.filter(|s| **s != Scope::Public) {
        if *whose != Scope::Public && whose != s {
            return Err("rests on files of two tenants".into());
        }
        whose = s;
    }
    Ok(whose.clone())
}
/// Gives the claims of a run their rule, record and ids.
fn stated(rule: &dyn Rule, claims: Vec<Claim>, artifact: Option<&Hash>) -> Vec<Claim> {
    let mut seen: HashMap<u64, usize> = HashMap::new();
    claims
        .into_iter()
        .map(|mut c| {
            c.rule.get_or_insert_with(|| rule.name());
            if c.source.record.is_empty()
                && let Some(h) = artifact
            {
                c.source.record = h.0.clone();
            }
            let first = derived_claim_id(&c, 0);
            let nth = seen.entry(first).or_default();
            c.id = derived_claim_id(&c, *nth);
            *nth += 1;
            c
        })
        .collect()
}
