use crate::ctx::{Ctx, Mode, Outcome, goal_fingerprint};
use crate::{Answer, Goal, Plan, Rule};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;
use zs_model::{Artifact, ArtifactKind, Claim, EntityKind, Hash, Id, Identity, Key, TermsRecord, TermsRef};
use zs_store::{
    CacheEntry, Candidate, Fingerprint, Observation, ReadKey, Reads, Seen, claim_fingerprint, must,
};

/// All a rule sees of the part world. Every read is recorded with a fingerprint of what it returned, and
/// the rule's result counts for as long as the reads still return that.
///
/// There is no way from here to the store, so a rule cannot read past it.
pub struct View<'a> {
    ctx: Rc<Ctx<'a>>,
    mode: Mode,
    /// Leaves derived claims out ([`Rule::states_claims`]).
    facts: bool,
    reads: Option<RefCell<Vec<(ReadKey, Fingerprint)>>>,
}

fn of_all<T: serde::Serialize>(items: &[Arc<T>]) -> Fingerprint {
    Fingerprint::of(&items.iter().map(|i| &**i).collect::<Vec<&T>>())
}

impl<'a> View<'a> {
    pub(crate) fn for_rule(ctx: Rc<Ctx<'a>>, mode: Mode, rule: &dyn Rule) -> View<'a> {
        View {
            ctx,
            mode,
            facts: rule.states_claims(),
            reads: Some(RefCell::default()),
        }
    }

    /// Repeats a recorded read and returns its fingerprint today.
    pub(crate) fn fingerprint(ctx: Rc<Ctx<'a>>, mode: Mode, key: &ReadKey) -> Option<Fingerprint> {
        let mut v = View {
            ctx,
            mode,
            facts: false,
            reads: Some(RefCell::default()),
        };
        match key {
            ReadKey::Resolve(id) => drop(v.resolve(id)),
            ReadKey::Identity(id) => drop(v.identity(id)),
            ReadKey::IdentityRaw(id) => drop(v.identity_raw(id)),
            ReadKey::Lookup(k) => drop(v.lookup(k)),
            ReadKey::Keys { namespace, prefix } => drop(v.keys(namespace, prefix)),
            ReadKey::Identities(kind) => drop(v.identities(*kind)),
            ReadKey::Children(id) => drop(v.children(id)),
            ReadKey::Claims {
                subject,
                properties,
                facts,
            } => {
                v.facts = *facts;
                let names: Vec<&str> = properties.iter().map(String::as_str).collect();
                drop(v.claims_named(subject, &names));
            }
            ReadKey::Candidates(id) => drop(v.candidates_of(id)),
            ReadKey::Artifact(h) => drop(v.artifact(h)),
            ReadKey::Files { subject, kind } => drop(v.files_of(subject, *kind)),
            ReadKey::Observation { connection, locator } => drop(v.observation(connection, locator)),
            ReadKey::Terms(id) => drop(v.latest_terms(id)),
            ReadKey::Goal { .. } | ReadKey::Route { .. } | ReadKey::Outcome { .. } | ReadKey::Rules(_) => {}
        }
        v.into_reads().pop().map(|(_, f)| f)
    }

    pub(crate) fn into_reads(self) -> Vec<(ReadKey, Fingerprint)> {
        self.reads.map(RefCell::into_inner).unwrap_or_default()
    }

    fn note(&self, read: impl FnOnce() -> (ReadKey, Fingerprint)) {
        let Some(reads) = &self.reads else { return };
        let (key, fingerprint) = read();
        let mut reads = reads.borrow_mut();
        // If the same read returned something else later in the run, the first one makes the entry stale.
        if !reads.iter().any(|(k, _)| *k == key) {
            reads.push((key, fingerprint));
        }
    }

    /// The artifact that answers a goal, derived now if need be. `Err` is the plan to return: the goal waits
    /// for a job or cannot be reached.
    pub fn need(&self, goal: &Goal) -> Result<Hash, Plan> {
        let answer = self
            .ctx
            .answer(goal, self.mode)
            .unwrap_or(Answer::Impossible { reasons: vec![] });
        self.note(|| {
            let key = ReadKey::Goal {
                subject: goal.subject.clone(),
                kind: goal.kind,
            };
            (key, goal_fingerprint(&answer))
        });
        match answer {
            Answer::Ready { artifact, .. } | Answer::Degraded { artifact, .. } => Ok(artifact),
            // An answer that waits for a job nobody queued comes from a read that must not queue one.
            Answer::Pending { job, route } => Err(Plan::Waits(crate::Wait {
                job,
                route,
                queued: self.mode == Mode::Need,
            })),
            Answer::Impossible { reasons } => {
                let detail = format!("needs {}: {}", goal.key(), crate::joined(&reasons));
                let named = reasons.iter().find(|r| r.code != crate::OTHER);
                let code = named.map_or(crate::OTHER, |r| &r.code);
                Err(Plan::NotApplicable(crate::Why::new(code, detail)))
            }
        }
    }

    /// The artifact that answers a goal if having it takes no job, for rules that use it when it is there.
    /// Unlike [`View::need`] this queues nothing.
    pub fn known(&self, goal: &Goal) -> Option<Hash> {
        let answer = self.ctx.answer(goal, Mode::Quiet)?;
        self.note(|| {
            let key = ReadKey::Goal {
                subject: goal.subject.clone(),
                kind: goal.kind,
            };
            (key, goal_fingerprint(&answer))
        });
        answer.artifact().cloned()
    }

    /// The artifact of one route, whether or not it is the preferred one; for rules that compare routes.
    pub fn route(&self, rule: &str, subject: &Id) -> Option<Hash> {
        let planner = self.ctx.planner.clone();
        let outcome = self.ctx.outcome(planner.rule(rule)?, subject, self.mode);
        if let Some(f) = outcome.route_fingerprint() {
            self.note(|| {
                (
                    ReadKey::Route {
                        rule: rule.into(),
                        subject: subject.clone(),
                    },
                    f,
                )
            });
        }
        outcome.artifact().map(|a| a.hash.clone())
    }

    /// What a connection last answered for a locator.
    pub fn observation(&self, connection: &str, locator: &str) -> Option<Arc<Observation>> {
        let o = self.ctx.store.observation(connection, locator);
        self.note(|| {
            let key = ReadKey::Observation {
                connection: connection.into(),
                locator: locator.into(),
            };
            let seen = match o.as_deref().map(|o| &o.seen) {
                Some(Seen::Fetched { artifact }) => Fingerprint::of(&(&artifact.hash, &artifact.terms)),
                Some(Seen::Failed { reason }) => Fingerprint::of(reason),
                Some(Seen::Asked { .. }) | None => Fingerprint::of(&()),
            };
            (key, seen)
        });
        o
    }

    /// The bytes of an artifact. Not recorded: the hash says what they are, and it came from a recorded read.
    pub fn read(&self, hash: &Hash) -> Result<Vec<u8>, String> {
        self.ctx.store.read_artifact(hash).map_err(|e| e.to_string())
    }

    /// Claims of a subject in recording order, the derived ones last. No names means every property.
    fn claims_named(&self, subject: &Id, names: &[&str]) -> Vec<Arc<Claim>> {
        let store = self.ctx.store;
        let want = |p: &str| names.is_empty() || names.contains(&p);
        let mut out = store.claims(subject);
        out.retain(|c| want(&c.property));
        if !self.facts {
            let subject = store.resolve(subject).unwrap_or_else(|| subject.clone());
            // Only entries that state a wanted property are looked at: a document rule reads locators, and
            // the extraction that rests on it states other things about the same part.
            let claiming = store.claiming(&subject);
            let keys: BTreeSet<&str> = claiming
                .iter()
                .filter(|(_, p)| want(p))
                .map(|(k, _)| k.as_str())
                .collect();
            for e in keys.into_iter().filter_map(|k| self.stating(k)) {
                out.extend(self.ctx.claims_in(&e, &subject, want));
            }
            out.sort_by_key(|c| c.id);
        }
        self.note(|| {
            let mut properties: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
            properties.sort_unstable();
            properties.dedup();
            let key = ReadKey::Claims {
                subject: subject.clone(),
                properties,
                facts: self.facts,
            };
            (
                key,
                Fingerprint::of(&out.iter().map(|c| claim_fingerprint(c)).collect::<Vec<_>>()),
            )
        });
        out
    }

    /// An entry that states claims, if it is of the current rule version and holds.
    fn stating(&self, key: &str) -> Option<Arc<CacheEntry>> {
        let e = self.ctx.store.entry(key)?;
        let planner = self.ctx.planner.clone();
        let rule = planner
            .rule(&e.rule)
            .filter(|r| r.version() == e.version && r.states_claims())?;
        let mode = if self.mode == Mode::Need {
            Mode::Quiet
        } else {
            self.mode
        };
        match self.ctx.outcome(rule, &e.subject, mode) {
            Outcome::Settled(e) => Some(e),
            _ => None,
        }
    }

    /// What is known of derived bytes. Many subjects share a footprint; a rule gets what all of them agree
    /// on, so that another subject deriving the same bytes is no change.
    fn derived_artifact(&self, hash: &Hash) -> Option<Arc<Artifact>> {
        let cache = self.ctx.store.cache();
        let mut keys = must(cache.producers(hash, None)).into_iter();
        let first = self.ctx.store.entry(&keys.next()?)?;
        let mut a = first.result.artifact()?.clone();
        if self.reads.is_some() {
            let mut terms: BTreeSet<TermsRef> = a.terms.into_iter().collect();
            for e in keys.filter_map(|k| self.ctx.store.entry(&k)) {
                terms.extend(
                    e.result
                        .artifact()
                        .into_iter()
                        .flat_map(|a| a.terms.iter().cloned()),
                );
            }
            a = Artifact {
                terms: terms.into_iter().collect(),
                subject: None,
                origin: String::new(),
                inputs: vec![],
                labels: vec![],
                ..a
            };
        }
        Some(Arc::new(a))
    }
}

impl Reads for View<'_> {
    fn resolve(&self, id: &Id) -> Option<Id> {
        let v = self.ctx.store.resolve(id);
        self.note(|| (ReadKey::Resolve(id.clone()), Fingerprint::of(&v)));
        v
    }

    fn identity_raw(&self, id: &Id) -> Option<Arc<Identity>> {
        let v = self.ctx.store.identity_raw(id);
        self.note(|| (ReadKey::IdentityRaw(id.clone()), Fingerprint::of(&v.as_deref())));
        v
    }

    fn identity(&self, id: &Id) -> Option<Arc<Identity>> {
        let v = self.ctx.store.identity(id);
        self.note(|| (ReadKey::Identity(id.clone()), Fingerprint::of(&v.as_deref())));
        v
    }

    fn lookup(&self, key: &Key) -> Option<Id> {
        let v = self.ctx.store.lookup(key);
        self.note(|| (ReadKey::Lookup(key.clone()), Fingerprint::of(&v)));
        v
    }

    fn keys(&self, namespace: &str, prefix: &str) -> Vec<(Key, Id)> {
        let v = self.ctx.store.keys(namespace, prefix);
        self.note(|| {
            let key = ReadKey::Keys {
                namespace: namespace.into(),
                prefix: prefix.into(),
            };
            (key, Fingerprint::of(&v))
        });
        v
    }

    fn identities(&self, kind: EntityKind) -> Vec<Arc<Identity>> {
        let v = self.ctx.store.identities(kind);
        self.note(|| (ReadKey::Identities(kind), of_all(&v)));
        v
    }

    fn children(&self, parent: &Id) -> Vec<Arc<Identity>> {
        let v = self.ctx.store.children(parent);
        self.note(|| (ReadKey::Children(parent.clone()), of_all(&v)));
        v
    }

    fn claims(&self, subject: &Id) -> Vec<Arc<Claim>> {
        self.claims_named(subject, &[])
    }

    fn claims_of(&self, subject: &Id, properties: &[&str]) -> Vec<Arc<Claim>> {
        if properties.is_empty() {
            vec![]
        } else {
            self.claims_named(subject, properties)
        }
    }

    fn candidates_of(&self, id: &Id) -> Vec<Arc<Candidate>> {
        let v = self.ctx.store.candidates_of(id);
        self.note(|| (ReadKey::Candidates(id.clone()), of_all(&v)));
        v
    }

    fn artifact(&self, hash: &Hash) -> Option<Arc<Artifact>> {
        let v = self
            .ctx
            .store
            .artifact(hash)
            .or_else(|| self.derived_artifact(hash));
        self.note(|| {
            let known = v
                .as_deref()
                .map(|a| (a.kind, &a.media_type, &a.terms, &a.labels, &a.origin));
            (ReadKey::Artifact(hash.clone()), Fingerprint::of(&known))
        });
        v
    }

    fn files_of(&self, subject: &Id, kind: Option<ArtifactKind>) -> Vec<Arc<Artifact>> {
        let v = self.ctx.store.files_of(subject, kind);
        self.note(|| {
            (
                ReadKey::Files {
                    subject: subject.clone(),
                    kind,
                },
                of_all(&v),
            )
        });
        v
    }

    fn latest_terms(&self, id: &str) -> Option<Arc<TermsRecord>> {
        let v = self.ctx.store.latest_terms(id);
        self.note(|| (ReadKey::Terms(id.into()), Fingerprint::of(&v.as_deref())));
        v
    }
}

/// The part world as surfaces read it: the facts, and what valid entries add to them. It derives nothing;
/// an entry whose reads changed is not shown until somebody needs it again.
pub struct Reader<'a> {
    view: View<'a>,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(ctx: Rc<Ctx<'a>>) -> Reader<'a> {
        Reader {
            view: View {
                ctx,
                mode: Mode::Peek,
                facts: false,
                reads: None,
            },
        }
    }

    /// The answer to a goal if it is known and still holds.
    pub fn cached(&self, goal: &Goal) -> Option<Answer> {
        self.view.ctx.answer(goal, Mode::Peek)
    }

    /// The artifacts rules derived about a subject.
    pub fn derived(&self, subject: &Id, kind: ArtifactKind) -> Vec<Arc<Artifact>> {
        let planner = self.view.ctx.planner.clone();
        let subject = self.resolve(subject).unwrap_or_else(|| subject.clone());
        planner
            .rules_for(kind)
            .filter_map(|r| {
                self.view
                    .ctx
                    .outcome(r, &subject, Mode::Peek)
                    .artifact()
                    .cloned()
                    .map(Arc::new)
            })
            .collect()
    }

    /// A claim by id, recorded or derived.
    pub fn claim(&self, id: u64) -> Option<Arc<Claim>> {
        let store = self.view.ctx.store;
        if !zs_store::is_derived_id(id) {
            return must(store.facts().claim(id))
                .filter(|c| store.may_keep([&c.terms]).is_ok())
                .map(Arc::new);
        }
        let key = must(store.cache().entry_of_claim(id))?;
        let e = self.view.stating(&key)?;
        // Not always the subject of the entry: a datasheet also states what it names.
        let about = &e.result.claims().iter().find(|c| c.id == id)?.subject;
        self.view
            .ctx
            .claims_in(&e, about, |_| true)
            .into_iter()
            .find(|c| c.id == id)
    }

    /// Every artifact once: files of facts, outputs of valid entries, emissions.
    pub fn all_artifacts(&self) -> Vec<Arc<Artifact>> {
        let store = self.view.ctx.store;
        let mut out: Vec<Arc<Artifact>> = must(store.facts().all_artifacts())
            .into_iter()
            .map(Arc::new)
            .collect();
        let outputs = must(store.cache().outputs());
        out.extend(
            outputs
                .iter()
                .filter_map(|(rule, subject)| self.output(rule, subject)),
        );
        out.extend(must(store.cache().files()).into_iter().map(Arc::new));
        let mut seen = BTreeSet::new();
        out.retain(|a| seen.insert(a.hash.clone()));
        out.sort_by(|a, b| a.hash.cmp(&b.hash));
        out
    }

    /// The same for one subject; downloads belong to their locator and not to a subject.
    pub fn artifacts_of(&self, subject: &Id) -> Vec<Arc<Artifact>> {
        let store = self.view.ctx.store;
        // From the log and not through `Reads`: what may not be kept any more is listed, for the licence check
        // to refuse it by name.
        let mut out: Vec<Arc<Artifact>> = must(store.facts().artifacts_of(subject, None))
            .into_iter()
            .map(Arc::new)
            .collect();
        let rules = must(store.cache().outputs_of(subject));
        let made = rules.iter().filter_map(|rule| self.output(rule, subject));
        out.extend(made.filter(|a| must(store.facts().observed_as(&a.hash)).is_none()));
        out.extend(must(store.cache().files_of(subject)).into_iter().map(Arc::new));
        let mut seen = BTreeSet::new();
        out.retain(|a| seen.insert(a.hash.clone()));
        out
    }

    /// What a rule made of a subject, if it still holds. A stand-in counts while it is the answer: whether one
    /// was made on the way to a better artifact depends on the order of the work, not on the facts.
    fn output(&self, rule: &str, subject: &Id) -> Option<Arc<Artifact>> {
        let planner = self.view.ctx.planner.clone();
        let rule = planner.rule(rule)?;
        let outcome = self.view.ctx.outcome(rule, subject, Mode::Peek);
        let a = outcome.artifact()?;
        if rule.degraded() {
            let answer = self.cached(&Goal::new(subject.clone(), rule.output()))?;
            if answer.artifact() != Some(&a.hash) {
                return None;
            }
        }
        Some(Arc::new(a.clone()))
    }

    /// An emission by hash.
    fn file(&self, hash: &Hash) -> Option<Arc<Artifact>> {
        let files = must(self.view.ctx.store.cache().files());
        files.into_iter().find(|a| a.hash == *hash).map(Arc::new)
    }
}

impl Reads for Reader<'_> {
    fn resolve(&self, id: &Id) -> Option<Id> {
        self.view.resolve(id)
    }
    fn identity_raw(&self, id: &Id) -> Option<Arc<Identity>> {
        self.view.identity_raw(id)
    }
    fn lookup(&self, key: &Key) -> Option<Id> {
        self.view.lookup(key)
    }
    fn keys(&self, namespace: &str, prefix: &str) -> Vec<(Key, Id)> {
        self.view.keys(namespace, prefix)
    }
    fn identities(&self, kind: EntityKind) -> Vec<Arc<Identity>> {
        self.view.identities(kind)
    }
    fn children(&self, parent: &Id) -> Vec<Arc<Identity>> {
        self.view.children(parent)
    }
    fn claims(&self, subject: &Id) -> Vec<Arc<Claim>> {
        self.view.claims(subject)
    }
    fn claims_of(&self, subject: &Id, properties: &[&str]) -> Vec<Arc<Claim>> {
        self.view.claims_of(subject, properties)
    }
    fn candidates_of(&self, id: &Id) -> Vec<Arc<Candidate>> {
        self.view.candidates_of(id)
    }
    fn artifact(&self, hash: &Hash) -> Option<Arc<Artifact>> {
        self.view.artifact(hash).or_else(|| self.file(hash))
    }
    fn files_of(&self, subject: &Id, kind: Option<ArtifactKind>) -> Vec<Arc<Artifact>> {
        self.view.files_of(subject, kind)
    }
    fn latest_terms(&self, id: &str) -> Option<Arc<TermsRecord>> {
        self.view.latest_terms(id)
    }
}
