use crate::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use zs_model::{ArtifactKind as K, *};
use zs_store::{Event, Reads, Store};

/// Says which reads a test rule makes besides its input.
type Look = fn(&View, &Id) -> String;

struct Simple {
    id: &'static str,
    version: u32,
    out: K,
    needs: Option<K>,
    cost: Cost,
    degraded: bool,
    fails: bool,
    states: Vec<(&'static str, &'static str)>,
    look: Look,
    runs: Arc<AtomicU32>,
}

impl Simple {
    fn new(id: &'static str, out: K) -> Simple {
        Simple {
            id,
            version: 1,
            out,
            needs: None,
            cost: Cost::Cheap,
            degraded: false,
            fails: false,
            states: vec![],
            look: |_, _| "same".into(),
            runs: Arc::default(),
        }
    }
    fn needs(self, k: K) -> Simple {
        Simple {
            needs: Some(k),
            ..self
        }
    }
    fn job(self) -> Simple {
        Simple {
            cost: Cost::Job,
            ..self
        }
    }
    fn version(self, version: u32) -> Simple {
        Simple { version, ..self }
    }
    fn look(self, look: Look) -> Simple {
        Simple { look, ..self }
    }
    fn states(self, property: &'static str, text: &'static str) -> Simple {
        Simple {
            states: vec![(property, text)],
            ..self
        }
    }
    /// The rule and its run counter.
    fn counted(self) -> (Box<dyn Rule>, Arc<AtomicU32>) {
        let runs = self.runs.clone();
        (Box::new(self), runs)
    }
}

fn count(runs: &Arc<AtomicU32>) -> u32 {
    runs.load(Ordering::SeqCst)
}

fn claim(subject: &Id, property: &str, text: &str) -> Claim {
    Claim {
        id: 0,
        subject: subject.clone(),
        property: property.into(),
        value: Value::text(text),
        source: SourceRef {
            connection: "test".into(),
            record: "r".into(),
        },
        upstream: None,
        route: Route::Import,
        evidence: vec![],
        confidence: 0.9,
        conditions: vec![],
        valid_from: None,
        recorded: now(),
        change_set: 0,
        terms: TermsRef {
            id: "test".into(),
            version: 1,
        },
        scope: Scope::Public,
        rule: None,
    }
}

impl Rule for Simple {
    fn id(&self) -> &str {
        self.id
    }
    fn version(&self) -> u32 {
        self.version
    }
    fn output(&self) -> K {
        self.out
    }
    fn cost(&self) -> Cost {
        self.cost
    }
    fn degraded(&self) -> bool {
        self.degraded
    }
    fn states_claims(&self) -> bool {
        !self.states.is_empty()
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        match self.needs.map(|k| view.need(&Goal::new(subject.clone(), k))) {
            None => Plan::Inputs(vec![]),
            Some(Ok(h)) => Plan::Inputs(vec![h]),
            Some(Err(plan)) => plan,
        }
    }
    fn run(&self, view: &View, subject: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        let claims = self.states.iter().map(|(p, t)| claim(subject, p, t)).collect();
        if self.fails {
            return Err(Failure {
                why: Why::new("broken", "broken"),
                claims,
            });
        }
        let seen = (self.look)(view, subject);
        let mut o = Output::new(
            format!("{}:{seen}:{inputs:?}", self.id).into_bytes(),
            "text/plain",
        );
        if self.degraded {
            o.losses.push("a box".into());
        }
        o.claims = claims;
        Ok(o)
    }
}

/// A document behind the locator claim of its subject.
struct Download;

impl Rule for Download {
    fn id(&self) -> &str {
        "fetch"
    }
    fn version(&self) -> u32 {
        1
    }
    fn output(&self) -> K {
        K::Document
    }
    fn cost(&self) -> Cost {
        Cost::Job
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        match view
            .claims_of(subject, &["locator"])
            .last()
            .and_then(|c| c.value.as_text().map(str::to_owned))
        {
            Some(locator) => Plan::Fetch(Request {
                connection: "test".into(),
                locator,
                terms: TermsRef {
                    id: "test".into(),
                    version: 1,
                },
                upstream: None,
            }),
            None => Plan::NotApplicable("no locator".into()),
        }
    }
    fn run(&self, _: &View, _: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        Ok(Output::recorded(inputs[0].clone()))
    }
    fn receive(&self, _: &str, bytes: &[u8]) -> Received {
        match bytes.strip_prefix(b"link:") {
            Some(l) => Received::Follow {
                locator: String::from_utf8_lossy(l).into_owned(),
            },
            None => Received::Keep {
                media_type: "application/pdf".into(),
            },
        }
    }
}

#[derive(Default)]
struct Net {
    asked: Vec<String>,
}

impl Fetch for Net {
    fn document(&mut self, _: &str, locator: &str) -> Result<Vec<u8>, String> {
        self.asked.push(locator.into());
        match locator {
            "gone" => Err("404".into()),
            "viewer" => Ok(b"link:ds1".to_vec()),
            l => Ok(l.as_bytes().to_vec()),
        }
    }
}

fn subject() -> Id {
    Id("part_x".into())
}

fn goal(k: K) -> Goal {
    Goal::new(subject(), k)
}

fn say(store: &Store, property: &str, text: &str) {
    store
        .append(vec![Event::ClaimAdded {
            claim: claim(&subject(), property, text),
        }])
        .unwrap();
}

fn text_of(property: &'static str, view: &View, id: &Id) -> String {
    view.claims_of(id, &[property])
        .iter()
        .map(|c| c.value.to_string())
        .collect()
}

fn work(p: &Planner, s: &Store) -> Vec<Done> {
    p.work(s, &mut Net::default(), 10).unwrap()
}

#[test]
fn four_answers() {
    let s = Store::memory();
    let p = Planner::new(vec![
        Box::new(Simple::new("extract", K::PinTable).job()),
        Box::new(Simple {
            degraded: true,
            ..Simple::new("box", K::Body)
        }),
        Box::new(Simple::new("gen", K::Footprint)),
        Box::new(Download),
    ]);
    assert_eq!(p.need(&s, &goal(K::Footprint)).name(), "ready");
    assert_eq!(p.need(&s, &goal(K::PinTable)).name(), "pending");
    assert_eq!(p.need(&s, &goal(K::Body)).name(), "degraded");
    match p.need(&s, &goal(K::Document)) {
        Answer::Impossible { reasons } => assert_eq!(joined(&reasons), "fetch@1: no locator"),
        other => panic!("{other:?}"),
    }
    match p.need(&s, &goal(K::Model3d)) {
        Answer::Impossible { reasons } => assert_eq!(joined(&reasons), "no rule produces model3d"),
        other => panic!("{other:?}"),
    }
    assert_eq!(s.cache().jobs().unwrap().len(), 1);
    assert_eq!(p.cached(&s, &goal(K::PinTable)).unwrap().name(), "pending");
    assert!(work(&p, &s)[0].result.is_ok());
    assert_eq!(p.need(&s, &goal(K::PinTable)).name(), "ready");
    assert_eq!(p.cached(&s, &goal(K::PinTable)).unwrap().name(), "ready");
}

#[test]
fn an_unchanged_store_is_not_verified_again() {
    let s = Store::memory();
    let (base, _) = Simple::new("pages", K::PageText).counted();
    let (top, runs) = Simple::new("pins", K::PinTable).needs(K::PageText).counted();
    let p = Planner::new(vec![base, top]);
    let first = p.need(&s, &goal(K::PinTable));
    let checked = p.entries_checked();
    assert_eq!(p.need(&s, &goal(K::PinTable)), first);
    assert_eq!(p.entries_checked(), checked);
    // Something unrelated is said: looked at again, not run again.
    say(&s, "other", "x");
    assert_eq!(p.need(&s, &goal(K::PinTable)), first);
    assert!(p.entries_checked() > checked);
    assert_eq!(count(&runs), 1);
}

#[test]
fn a_rule_bump_with_the_same_output_stops_there() {
    let s = Store::memory();
    let rules = |version: u32, look: Look| {
        let (base, a) = Simple::new("pages", K::PageText)
            .version(version)
            .look(look)
            .counted();
        let (top, b) = Simple::new("pins", K::PinTable).needs(K::PageText).counted();
        let (side, c) = Simple::new("gen", K::Footprint).counted();
        (Planner::new(vec![base, top, side]), a, b, c)
    };
    let ask = |p: &Planner| {
        p.need(&s, &goal(K::Footprint));
        p.need(&s, &goal(K::PinTable))
    };
    let (p1, ..) = rules(1, |_, _| "same".into());
    let first = ask(&p1);
    let (p2, a, b, c) = rules(2, |_, _| "same".into());
    assert_eq!(ask(&p2), first);
    assert_eq!((count(&a), count(&b), count(&c)), (1, 0, 0));
    let (p3, a, b, c) = rules(3, |_, _| "new".into());
    assert_ne!(ask(&p3), first);
    assert_eq!((count(&a), count(&b), count(&c)), (1, 1, 0));
}

#[test]
fn a_changed_claim_re_runs_exactly_the_rules_that_read_it() {
    let s = Store::memory();
    let (a, reads_a) = Simple::new("a", K::Symbol)
        .look(|v, id| text_of("a", v, id))
        .counted();
    let (b, reads_b) = Simple::new("b", K::Footprint)
        .look(|v, id| text_of("b", v, id))
        .counted();
    let (top, above) = Simple::new("map", K::PinMap).needs(K::Symbol).counted();
    let p = Planner::new(vec![a, b, top]);
    let ask = || {
        for k in [K::PinMap, K::Footprint] {
            p.need(&s, &goal(k));
        }
        (count(&reads_a), count(&reads_b), count(&above))
    };
    say(&s, "a", "1");
    assert_eq!(ask(), (1, 1, 1));
    say(&s, "b", "1");
    assert_eq!(ask(), (1, 2, 1));
    say(&s, "a", "2");
    assert_eq!(ask(), (2, 2, 2));
    let last = s.claims(&subject()).last().unwrap().id;
    s.append(vec![Event::ClaimRetracted {
        claim: last,
        reason: "typo".into(),
    }])
    .unwrap();
    assert_eq!(ask(), (3, 2, 3));
}

#[test]
fn derived_claims_live_and_die_with_their_entry() {
    let s = Store::memory();
    let planner = |version: u32, text: &'static str| {
        let (x, _) = Simple::new("extract", K::PinTable)
            .job()
            .version(version)
            .states("package", text)
            .counted();
        let (gen_, runs) = Simple::new("gen", K::Footprint)
            .look(|v, id| text_of("package", v, id))
            .counted();
        (Planner::new(vec![x, gen_]), runs)
    };
    let (p, runs) = planner(1, "SOT-23");
    p.need(&s, &goal(K::Footprint));
    p.need(&s, &goal(K::PinTable));
    work(&p, &s);
    let seen = |p: &Planner| -> Vec<(u64, String)> {
        p.reader(&s)
            .claims(&subject())
            .iter()
            .map(|c| (c.id, c.value.to_string()))
            .collect()
    };
    let old = seen(&p);
    assert_eq!(old.len(), 1);
    p.need(&s, &goal(K::Footprint));
    assert_eq!(
        count(&runs),
        2,
        "the footprint rests on the extracted package now"
    );

    // The next version is not run yet: what the old one said is gone, and nothing had to delete it.
    let (p2, runs) = planner(2, "SOT-23");
    assert!(seen(&p2).is_empty());
    p2.need(&s, &goal(K::Footprint));
    assert_eq!(count(&runs), 1);
    p2.need(&s, &goal(K::PinTable));
    work(&p2, &s);
    assert_eq!(seen(&p2), old, "the same statement has the same id");
    let claim = p2.reader(&s).claim(old[0].0).unwrap();
    assert_eq!(claim.rule.as_deref(), Some("extract@2"));

    // A rejection holds for the statement, whichever version makes it.
    s.append(vec![Event::ClaimRetracted {
        claim: old[0].0,
        reason: "misread".into(),
    }])
    .unwrap();
    assert!(seen(&p2).is_empty());
    let (p3, _) = planner(3, "SOT-23");
    p3.need(&s, &goal(K::PinTable));
    work(&p3, &s);
    assert!(seen(&p3).is_empty());
}

#[test]
fn a_rule_that_states_claims_sees_recorded_ones_only_and_must_say_so() {
    let s = Store::memory();
    say(&s, "package", "SOT-23");
    let (x, runs) = Simple::new("extract", K::PinTable)
        .states("package", "SOT-89")
        .look(|v, id| v.claims(id).len().to_string())
        .counted();
    let p = Planner::new(vec![x]);
    let first = p.need(&s, &goal(K::PinTable));
    assert_eq!(p.need(&s, &goal(K::PinTable)), first);
    assert_eq!(count(&runs), 1, "its own claim does not make it run again");
    assert_eq!(p.reader(&s).claims(&subject()).len(), 2);

    struct Silent(Simple);
    impl Rule for Silent {
        fn id(&self) -> &str {
            "silent"
        }
        fn version(&self) -> u32 {
            1
        }
        fn output(&self) -> K {
            K::Symbol
        }
        fn plan(&self, view: &View, subject: &Id) -> Plan {
            self.0.plan(view, subject)
        }
        fn run(&self, view: &View, subject: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
            self.0.run(view, subject, inputs)
        }
    }
    let silent = Silent(Simple::new("silent", K::Symbol).states("package", "SOT-89"));
    match Planner::new(vec![Box::new(silent)]).need(&s, &goal(K::Symbol)) {
        Answer::Impossible { reasons } => {
            assert!(reasons[0].detail.contains("states_claims"), "{reasons:?}")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn failures_are_entries_and_keep_their_claims() {
    let s = Store::memory();
    let (bad, runs) = Simple {
        fails: true,
        ..Simple::new("bad", K::Report).states("pitch", "0.5")
    }
    .counted();
    let p = Planner::new(vec![bad]);
    let first = p.need(&s, &goal(K::Report));
    assert_eq!(
        first,
        Answer::Impossible {
            reasons: vec![Reason::new("bad@1", Why::new("broken", "broken"))]
        }
    );
    assert_eq!(p.need(&s, &goal(K::Report)), first);
    assert_eq!(count(&runs), 1);
    assert_eq!(p.reader(&s).claims_of(&subject(), &["pitch"]).len(), 1);
}

#[test]
fn deleting_the_cache_downloads_nothing() {
    let s = Store::memory();
    say(&s, "locator", "viewer");
    let rules = || -> Vec<Box<dyn Rule>> {
        vec![
            Box::new(Download),
            Box::new(Simple::new("pages", K::PageText).needs(K::Document)),
        ]
    };
    let p = Planner::new(rules());
    let mut net = Net::default();
    assert_eq!(p.need(&s, &goal(K::PageText)).name(), "pending");
    let done = p.work(&s, &mut net, 10).unwrap();
    assert!(done.iter().all(|d| d.result.is_ok()), "{done:?}");
    assert_eq!(net.asked, ["viewer", "ds1"]);
    let first = p.need(&s, &goal(K::PageText));
    assert_eq!(first.name(), "ready");
    s.clear_cache().unwrap();
    assert!(p.cached(&s, &goal(K::PageText)).is_none());
    assert_eq!(p.need(&s, &goal(K::PageText)), first);
    assert!(s.cache().jobs().unwrap().is_empty());

    // A failure is an answer of the connection too, until a person asks again.
    say(&s, "locator", "gone");
    p.need(&s, &goal(K::Document));
    p.work(&s, &mut net, 10).unwrap();
    s.clear_cache().unwrap();
    match p.need(&s, &goal(K::Document)) {
        Answer::Impossible { reasons } => assert_eq!(
            reasons,
            [Reason::new("fetch@1", Why::new("download_failed", "404"))]
        ),
        other => panic!("{other:?}"),
    }
    assert_eq!(net.asked.iter().filter(|l| *l == "gone").count(), 1);
    let failed = s.facts().failed_observations().unwrap().remove(0);
    let seen = zs_store::Seen::Asked { by: "tester".into() };
    s.append(vec![Event::Observed {
        observation: zs_store::Observation { seen, ..failed },
    }])
    .unwrap();
    assert_eq!(p.need(&s, &goal(K::Document)).name(), "pending");
}

#[test]
fn a_cycle_ends_and_is_not_remembered() {
    let s = Store::memory();
    let p = Planner::new(vec![
        Box::new(Simple::new("a", K::Symbol).needs(K::Footprint)),
        Box::new(Simple::new("b", K::Footprint).needs(K::Symbol)),
    ]);
    match p.need(&s, &goal(K::Symbol)) {
        Answer::Impossible { reasons } => {
            assert!(reasons[0].detail.contains("cycle"), "{reasons:?}")
        }
        other => panic!("{other:?}"),
    }
    assert!(p.cached(&s, &goal(K::Footprint)).is_none());
}

#[test]
fn routes_are_answered_one_by_one() {
    let s = Store::memory();
    let p = Planner::new(vec![
        Box::new(Simple {
            degraded: true,
            ..Simple::new("box", K::Body)
        }),
        Box::new(Simple {
            fails: true,
            ..Simple::new("model", K::Body)
        }),
    ]);
    let names: Vec<(String, &str)> = p
        .routes(&s, &goal(K::Body))
        .into_iter()
        .map(|(r, a)| (r, a.name()))
        .collect();
    assert_eq!(
        names,
        [
            ("model@1".to_owned(), "impossible"),
            ("box@1".to_owned(), "degraded")
        ]
    );
}

#[test]
fn a_document_that_may_not_be_kept_is_not_even_fetched() {
    let s = Store::memory();
    say(&s, "locator", "ds1");
    let p = Planner::new(vec![Box::new(Download)]);
    p.need(&s, &goal(K::Document));
    s.append(vec![Event::TermsRecorded {
        terms: zs_model::TermsRecord {
            id: "test".into(),
            connection: "test".into(),
            version: 1,
            url: String::new(),
            fetched: None,
            text_hash: None,
            licence: zs_model::Licence {
                spdx: None,
                class: zs_model::LicenceClass::UserImportOnly,
                obligations: vec![zs_model::Obligation::NoStore],
            },
            verified: true,
            note: String::new(),
        },
    }])
    .unwrap();
    let mut net = Net::default();
    let done = p.work(&s, &mut net, 10).unwrap();
    assert!(done[0].result.is_err());
    assert!(net.asked.is_empty());
    assert_eq!(p.need(&s, &goal(K::Document)).name(), "impossible");
}

#[test]
fn jobs_computed_side_by_side_give_what_one_after_the_other_gives() {
    let dir = tempfile::tempdir().unwrap();
    let ids: Vec<Id> = (0..40).map(|n| Id(format!("part_{n}"))).collect();
    let answers = |s: &Store| -> (Vec<Answer>, u32) {
        let (base, runs) = Simple::new("pages", K::PageText)
            .job()
            .look(|v, id| text_of("a", v, id))
            .counted();
        let p = Planner::new(vec![
            base,
            Box::new(Simple::new("pins", K::PinTable).needs(K::PageText).job()),
        ]);
        let ask = |k| -> Vec<Answer> { ids.iter().map(|i| p.need(s, &Goal::new(i.clone(), k))).collect() };
        for id in &ids {
            let claim = claim(id, "a", id.as_str());
            s.append(vec![Event::ClaimAdded { claim }]).unwrap();
        }
        ask(K::PageText);
        assert_eq!(p.work(s, &mut Net::default(), 1000).unwrap().len(), ids.len());
        ask(K::PinTable);
        assert_eq!(p.work(s, &mut Net::default(), 1000).unwrap().len(), ids.len());
        assert!(s.cache().jobs().unwrap().is_empty());
        (ask(K::PinTable), count(&runs))
    };
    // A store in memory has no second handle, so its jobs run one by one.
    let serial = answers(&Store::memory());
    assert!(serial.0.iter().all(|a| a.name() == "ready"));
    assert_eq!(serial.1, 40);
    assert_eq!(
        answers(&Store::open(dir.path()).unwrap()),
        serial,
        "and nothing ran twice"
    );
}
