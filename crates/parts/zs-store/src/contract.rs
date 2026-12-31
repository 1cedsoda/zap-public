//! What every facts store guarantees, run against each adapter. A case gets a function that opens another
//! handle on one fresh store, as another process would.

use crate::{Candidate, ChangeSet, Event, FactStore, Observation, Seen};
use std::path::{Path, PathBuf};
use std::process::Command;
use zs_model::*;

type Open<'a> = &'a (dyn Fn() -> Box<dyn FactStore> + Sync);

type Case = (&'static str, fn(Open));

const CASES: [Case; 13] = [
    ("a_group_is_one_transaction", a_group_is_one_transaction),
    ("live_only_data_is_refused", live_only_data_is_refused),
    ("round_trip_and_rebuild", round_trip_and_rebuild),
    ("placeholders_reach_every_event", placeholders_reach_every_event),
    ("ids_follow_the_key", ids_follow_the_key),
    ("aliases_keep_resolving", aliases_keep_resolving),
    (
        "merge_redirects_and_unmerge_restores",
        merge_redirects_and_unmerge_restores,
    ),
    (
        "split_keeps_the_old_id_as_history",
        split_keeps_the_old_id_as_history,
    ),
    (
        "retractions_hold_for_ids_not_seen_yet",
        retractions_hold_for_ids_not_seen_yet,
    ),
    (
        "observations_are_files_with_a_locator",
        observations_are_files_with_a_locator,
    ),
    ("state_keeps_its_history", state_keeps_its_history),
    ("a_failed_batch_leaves_nothing", a_failed_batch_leaves_nothing),
    ("writers_take_turns", writers_take_turns),
];

#[test]
fn sqlite() {
    for (name, case) in CASES {
        eprintln!("sqlite: {name}");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("facts.db");
        case(&|| crate::open_sqlite(&path).unwrap());
    }
}

/// A server of this machine; where there is none the suite is skipped.
const PG_BIN: &str = "/usr/lib/postgresql/17/bin";

struct Cluster {
    dir: tempfile::TempDir,
}

impl Cluster {
    fn start() -> Cluster {
        let c = Cluster {
            dir: tempfile::tempdir().unwrap(),
        };
        let data = c.data();
        let data = data.to_str().unwrap();
        run(
            "initdb",
            &["-D", data, "-U", "zs", "-A", "trust", "-E", "UTF8", "--no-sync"],
        );
        // Only a socket in the test's own directory, so nothing collides with a running server.
        let options = format!(
            "-k {} -c listen_addresses='' -c fsync=off",
            c.dir.path().display()
        );
        let log = c.dir.path().join("log");
        run(
            "pg_ctl",
            &[
                "-D",
                data,
                "-o",
                &options,
                "-l",
                log.to_str().unwrap(),
                "-w",
                "start",
            ],
        );
        c
    }
    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }
    fn url(&self) -> String {
        format!("host={} user=zs dbname=postgres", self.dir.path().display())
    }
}

impl Drop for Cluster {
    fn drop(&mut self) {
        let _ = Command::new(format!("{PG_BIN}/pg_ctl"))
            .args([
                "-D",
                self.data().to_str().unwrap_or_default(),
                "-m",
                "immediate",
                "stop",
            ])
            .output();
    }
}

fn run(program: &str, args: &[&str]) {
    // `pg_ctl start` hands its output pipes to the server, so waiting for their end would never return.
    let status = Command::new(format!("{PG_BIN}/{program}"))
        .args(args)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "{program} {args:?}");
}

#[test]
fn postgres() {
    if !Path::new(PG_BIN).join("initdb").exists() {
        eprintln!("skipped: no Postgres server in {PG_BIN}");
        return;
    }
    let cluster = Cluster::start();
    for (n, (name, case)) in CASES.into_iter().enumerate() {
        eprintln!("postgres: {name}");
        let schema = format!("case_{n}");
        case(&|| crate::open_postgres(&cluster.url(), &schema).unwrap());
    }
}

fn append(s: &dyn FactStore, events: Vec<Event>) -> Vec<crate::Entry> {
    let now = now();
    s.append_at(events.into_iter().map(|e| (now, e)).collect())
        .unwrap()
}

fn terms() -> TermsRecord {
    TermsRecord {
        id: "jlcpcb".into(),
        connection: "jlcpcb".into(),
        version: 1,
        url: "https://jlcpcb.com".into(),
        fetched: None,
        text_hash: None,
        licence: Licence {
            spdx: None,
            class: LicenceClass::NoRedistribution,
            obligations: vec![],
        },
        verified: false,
        note: String::new(),
    }
}

fn change_set() -> Event {
    Event::ChangeSet(ChangeSet {
        id: 0,
        author: "test".into(),
        reason: "seed".into(),
        time: now(),
    })
}

fn identity(kind: EntityKind, label: &str, keys: Vec<Key>) -> Identity {
    Identity {
        id: Id(String::new()),
        kind,
        label: label.into(),
        keys,
        status: IdentityStatus::Active,
        parents: vec![],
    }
}

fn mpn(number: &str) -> Key {
    Key::new("mpn", format!("diodes/{number}"))
}

fn part(number: &str) -> Event {
    Event::IdentityCreated {
        identity: identity(EntityKind::Part, number, vec![mpn(number)]),
    }
}

fn part_id(number: &str) -> Id {
    Id::of_key(EntityKind::Part, &mpn(number))
}

fn claim(subject: &str, property: &str) -> Claim {
    Claim {
        id: 0,
        subject: Id(subject.into()),
        property: property.into(),
        value: Value::qty(6.0, Unit::Volt),
        source: SourceRef {
            connection: "jlcpcb".into(),
            record: "C51118".into(),
        },
        upstream: Some("manufacturer:diodes".into()),
        route: Route::Import,
        evidence: vec![Anchor {
            document: Hash::of(b"pdf"),
            page: 3,
            bbox: Some([1.0, 2.0, 3.0, 4.0]),
            text: "6V".into(),
        }],
        confidence: 0.9,
        conditions: vec![],
        valid_from: None,
        recorded: now(),
        change_set: 0,
        terms: terms().reference(),
        scope: Scope::Public,
        rule: None,
    }
}

fn file(bytes: &[u8], kind: ArtifactKind, subject: Option<&str>) -> Artifact {
    Artifact {
        hash: Hash::of(bytes),
        kind,
        media_type: "application/pdf".into(),
        subject: subject.map(|s| Id(s.into())),
        origin: "jlcpcb".into(),
        inputs: vec![],
        terms: vec![terms().reference()],
        scope: Scope::Public,
        created: now(),
        size: bytes.len() as u64,
        labels: vec!["ds1".into()],
    }
}

fn round_trip_and_rebuild(open: Open) {
    let s = open();
    let entries = append(
        &*s,
        vec![
            change_set(),
            Event::TermsRecorded { terms: terms() },
            part("AP2112"),
            Event::ClaimAdded {
                claim: claim("$0", "vin"),
            },
            Event::ArtifactAdded {
                artifact: file(b"source", ArtifactKind::SourceFile, Some("$0")),
            },
            Event::Activity {
                connection: "jlcpcb".into(),
                kind: "sync".into(),
                detail: serde_json::json!({ "new": 1 }),
            },
        ],
    );
    let id = s.lookup(&mpn("AP2112")).unwrap().unwrap();
    let Event::ClaimAdded { claim: stored } = &entries[3].event else {
        panic!()
    };
    assert_eq!((stored.id, stored.change_set, &stored.subject), (1, 1, &id));

    let check = |s: &dyn FactStore| {
        assert_eq!(s.claims(&id).unwrap(), vec![stored.clone()]);
        assert_eq!(s.claim(1).unwrap().as_ref(), Some(stored));
        assert_eq!(s.claims_by_route(Route::Import).unwrap().len(), 1);
        assert_eq!(s.identities(EntityKind::Part).unwrap().len(), 1);
        assert_eq!(s.identity_raw(&id).unwrap().unwrap().label, "AP2112");
        assert_eq!(
            s.artifacts_of(&id, Some(ArtifactKind::SourceFile)).unwrap().len(),
            1
        );
        assert_eq!(
            s.artifact(&Hash::of(b"source"))
                .unwrap()
                .unwrap()
                .subject
                .as_ref(),
            Some(&id)
        );
        assert_eq!(s.latest_terms("jlcpcb").unwrap(), Some(terms()));
        assert_eq!(s.terms(&terms().reference()).unwrap(), Some(terms()));
        assert_eq!(s.change_set(1).unwrap().unwrap().reason, "seed");
        assert_eq!(s.last_activity("jlcpcb", "sync").unwrap().unwrap()["new"], 1);
        assert_eq!(s.head().unwrap(), 6);
        assert_eq!(s.since(4).unwrap(), entries[4..]);
        let counts = s.counts().unwrap();
        assert_eq!(counts.claims, vec![("jlcpcb".to_owned(), 1, 1)]);
        assert_eq!(counts.artifacts, vec![("source_file".to_owned(), 1)]);
    };
    check(&*s);
    let other = open();
    check(&*other);
    other.rebuild().unwrap();
    check(&*other);
    // The counters come back too.
    let more = append(
        &*other,
        vec![
            change_set(),
            Event::ClaimAdded {
                claim: claim(id.as_str(), "vin"),
            },
        ],
    );
    let Event::ClaimAdded { claim } = &more[1].event else {
        panic!()
    };
    assert_eq!((claim.id, claim.change_set, more[1].seq), (2, 2, 8));
}

fn placeholders_reach_every_event(open: Open) {
    let s = open();
    append(
        &*s,
        vec![
            Event::IdentityCreated {
                identity: identity(
                    EntityKind::Manufacturer,
                    "Diodes",
                    vec![Key::new("manufacturer", "diodes")],
                ),
            },
            Event::IdentityCreated {
                identity: Identity {
                    parents: vec![Id("$0".into())],
                    ..identity(EntityKind::Part, "A", vec![mpn("A")])
                },
            },
            part("B"),
            Event::KeyAdded {
                id: Id("$1".into()),
                key: Key::new("lcsc", "C1"),
            },
            Event::ParentAdded {
                id: Id("$2".into()),
                parent: Id("$0".into()),
            },
            Event::CandidateFound {
                candidate: Candidate {
                    a: Id("$1".into()),
                    b: Id("$2".into()),
                    score: 0.5,
                    reason: "same".into(),
                    advice: "review".into(),
                    resolved: None,
                },
            },
        ],
    );
    let (a, b) = (part_id("A"), part_id("B"));
    let maker = s.lookup(&Key::new("manufacturer", "diodes")).unwrap().unwrap();
    assert_eq!(s.children(&maker).unwrap().len(), 2);
    assert_eq!(s.lookup(&Key::new("lcsc", "C1")).unwrap(), Some(a.clone()));
    let c = &s.candidates().unwrap()[0];
    assert_eq!((&c.a, &c.b), (&a, &b));

    // A pair is one candidate whichever way it is named, and a decision outlives finding it again.
    append(
        &*s,
        vec![
            Event::CandidateResolved {
                a: b.clone(),
                b: a.clone(),
                resolution: "distinct".into(),
            },
            Event::CandidateFound {
                candidate: Candidate {
                    a: b,
                    b: a,
                    ..c.clone()
                },
            },
        ],
    );
    let all = s.candidates().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].resolved.as_deref(), Some("distinct"));
}

/// Distributor terms that allow showing and forbid keeping: no write path takes such data.
fn live_only_data_is_refused(open: Open) {
    let s = open();
    let mut live = terms();
    live.id = "digikey".into();
    live.licence.obligations = vec![Obligation::NoStore];
    append(&*s, vec![Event::TermsRecorded { terms: live.clone() }]);
    let head = s.head().unwrap();
    let mut said = claim("part_x", "stock");
    said.terms = live.reference();
    let mut kept = file(b"x", ArtifactKind::Document, None);
    kept.terms = vec![live.reference()];
    let events = [
        Event::ClaimAdded { claim: said },
        Event::ArtifactAdded {
            artifact: kept.clone(),
        },
        Event::Observed {
            observation: Observation {
                connection: "digikey".into(),
                locator: "x".into(),
                time: now(),
                upstream: None,
                seen: Seen::Fetched { artifact: kept },
            },
        },
        Event::State {
            ns: "offers".into(),
            key: "digikey/1".into(),
            value: serde_json::json!({ "stock": 5, "terms": live.reference() }),
        },
    ];
    for event in events {
        // Together with something harmless: the whole batch is refused.
        let r = s.append_at(vec![(now(), part("X")), (now(), event)]);
        assert!(matches!(r, Err(crate::StoreError::LiveOnly(_))), "{r:?}");
    }
    assert_eq!(s.head().unwrap(), head);
    assert!(s.state("offers", "digikey/1").unwrap().is_none());
}

fn a_group_is_one_transaction(open: Open) {
    let (s, other) = (open(), open());
    s.group(true).unwrap();
    assert!(s.group(true).is_err(), "groups do not nest");
    append(&*s, vec![part("A")]);
    let mut live = terms();
    live.licence.obligations = vec![Obligation::NoStore];
    append(&*s, vec![Event::TermsRecorded { terms: live }]);
    let refused = Event::ClaimAdded {
        claim: claim("part_x", "vout"),
    };
    assert!(s.append_at(vec![(now(), part("B")), (now(), refused)]).is_err());
    append(&*s, vec![part("C")]);
    assert_eq!(other.head().unwrap(), 0, "nobody sees half of it");
    s.group(false).unwrap();
    assert_eq!(other.head().unwrap(), 3);
    let parts = other.identities(EntityKind::Part).unwrap();
    assert_eq!(parts.len(), 2, "only the append that failed is gone");
    append(&*other, vec![part("D")]);
    assert_eq!(s.head().unwrap(), 4);
}

fn ids_follow_the_key(open: Open) {
    let (one, two) = (open(), open());
    append(&*one, vec![part("AP2112")]);
    // The second process has not looked since; it creates the same part with a key of its own.
    let mut again = identity(
        EntityKind::Part,
        "ap2112",
        vec![Key::new("lcsc", "C1"), mpn("AP2112")],
    );
    again.parents = vec![Id("mfr_x".into())];
    let entries = append(
        &*two,
        vec![
            Event::IdentityCreated { identity: again },
            Event::ClaimAdded {
                claim: claim("$0", "vin"),
            },
        ],
    );
    let Event::ClaimAdded { claim } = &entries[1].event else {
        panic!()
    };
    assert_eq!(claim.subject, part_id("AP2112"));
    let parts = one.identities(EntityKind::Part).unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].label, "AP2112");
    assert_eq!(parts[0].keys.len(), 2);
    assert_eq!(one.children(&Id("mfr_x".into())).unwrap().len(), 1);

    append(
        &*one,
        vec![
            part("AP2113"),
            part("AP2200"),
            Event::IdentityCreated {
                identity: identity(EntityKind::Part, "no key", vec![]),
            },
        ],
    );
    let found: Vec<String> = one
        .keys("mpn", "diodes/AP211")
        .unwrap()
        .into_iter()
        .map(|(k, _)| k.value)
        .collect();
    assert_eq!(found, ["diodes/AP2112", "diodes/AP2113"]);
    assert_eq!(one.identities(EntityKind::Part).unwrap().len(), 4);
}

fn aliases_keep_resolving(open: Open) {
    let s = open();
    let old = Id("part-000660".into());
    append(
        &*s,
        vec![
            part("A"),
            part("B"),
            Event::AliasAdded {
                alias: old.clone(),
                id: Id("$0".into()),
            },
            Event::ClaimAdded {
                claim: claim("$0", "vin"),
            },
        ],
    );
    assert_eq!(s.resolve(&old).unwrap(), Some(part_id("A")));
    assert_eq!(s.claims(&old).unwrap().len(), 1);
    append(
        &*s,
        vec![Event::Merged {
            from: part_id("A"),
            into: part_id("B"),
            reason: "same".into(),
        }],
    );
    assert_eq!(s.resolve(&old).unwrap(), Some(part_id("B")));
    let unknown = Id("part-999999".into());
    assert_eq!(s.resolve(&unknown).unwrap(), Some(unknown));
}

fn merge_redirects_and_unmerge_restores(open: Open) {
    let s = open();
    let orderable = |code: &str| Identity {
        parents: vec![part_id("B")],
        ..identity(EntityKind::Orderable, code, vec![Key::new("lcsc", code)])
    };
    append(
        &*s,
        vec![
            part("A"),
            part("B"),
            Event::IdentityCreated {
                identity: orderable("C1"),
            },
            Event::ClaimAdded {
                claim: claim(part_id("A").as_str(), "vin"),
            },
            Event::ClaimAdded {
                claim: claim(part_id("B").as_str(), "vin"),
            },
        ],
    );
    let (a, b) = (part_id("A"), part_id("B"));
    append(
        &*s,
        vec![Event::Merged {
            from: b.clone(),
            into: a.clone(),
            reason: "same".into(),
        }],
    );
    assert_eq!(s.lookup(&mpn("B")).unwrap(), Some(a.clone()));
    assert_eq!(s.identities(EntityKind::Part).unwrap().len(), 1);
    assert_eq!(s.claims(&a).unwrap().len(), 2);
    assert_eq!(s.claims(&b).unwrap().len(), 2);
    assert_eq!(
        s.children(&a).unwrap().len(),
        1,
        "the loser's orderables come along"
    );
    append(&*s, vec![Event::Unmerged { from: b.clone() }]);
    assert_eq!(s.lookup(&mpn("B")).unwrap(), Some(b.clone()));
    assert_eq!(s.identities(EntityKind::Part).unwrap().len(), 2);
    assert_eq!(s.claims(&a).unwrap().len(), 1);
    assert_eq!(s.children(&a).unwrap().len(), 0);
}

fn split_keeps_the_old_id_as_history(open: Open) {
    let s = open();
    append(&*s, vec![part("AB")]);
    append(
        &*s,
        vec![
            part("A"),
            part("B"),
            Event::Split {
                from: part_id("AB"),
                into: vec![Id("$0".into()), Id("$1".into())],
                reason: "two parts".into(),
            },
        ],
    );
    let old = s.identity_raw(&part_id("AB")).unwrap().unwrap();
    assert_eq!(
        old.status,
        IdentityStatus::Split {
            into: vec![part_id("A"), part_id("B")]
        }
    );
    assert_eq!(s.resolve(&part_id("AB")).unwrap(), Some(part_id("AB")));
    assert_eq!(s.identities(EntityKind::Part).unwrap().len(), 2);
}

fn retractions_hold_for_ids_not_seen_yet(open: Open) {
    let s = open();
    append(
        &*s,
        vec![
            part("A"),
            Event::ClaimAdded {
                claim: claim("$0", "vin"),
            },
        ],
    );
    let derived = 1 << 52;
    append(
        &*s,
        vec![
            Event::ClaimRetracted {
                claim: 1,
                reason: "typo".into(),
            },
            Event::ClaimRetracted {
                claim: derived,
                reason: "misread".into(),
            },
        ],
    );
    assert!(s.claims(&part_id("A")).unwrap().is_empty());
    assert!(s.claim(1).unwrap().is_some(), "a retracted claim stays readable");
    assert!(s.is_retracted(1).unwrap() && s.is_retracted(derived).unwrap());
    let e = append(
        &*s,
        vec![Event::ClaimAdded {
            claim: claim(part_id("A").as_str(), "vin"),
        }],
    );
    let Event::ClaimAdded { claim } = &e[0].event else {
        panic!()
    };
    assert_eq!(claim.id, 2, "ids of derived claims do not move the counter");
}

fn observations_are_files_with_a_locator(open: Open) {
    let s = open();
    let seen = |seen: Seen| Event::Observed {
        observation: Observation {
            connection: "jlcpcb".into(),
            locator: "ds1".into(),
            time: now(),
            upstream: Some("manufacturer:diodes".into()),
            seen,
        },
    };
    assert!(s.observation("jlcpcb", "ds1").unwrap().is_none());
    append(&*s, vec![seen(Seen::Failed { reason: "404".into() })]);
    assert_eq!(s.failed_observations().unwrap().len(), 1);
    let doc = file(b"pdf", ArtifactKind::Document, None);
    append(
        &*s,
        vec![seen(Seen::Fetched {
            artifact: doc.clone(),
        })],
    );
    assert!(s.failed_observations().unwrap().is_empty());
    assert_eq!(
        s.observation("jlcpcb", "ds1").unwrap().unwrap().artifact(),
        Some(&doc)
    );
    assert_eq!(s.observed_as(&doc.hash).unwrap().unwrap().locator, "ds1");
    assert_eq!(s.artifact(&doc.hash).unwrap(), Some(doc));
}

fn state_keeps_its_history(open: Open) {
    let s = open();
    let set = |v: i64| Event::State {
        ns: "offers".into(),
        key: "jlcpcb/C1".into(),
        value: v.into(),
    };
    append(
        &*s,
        vec![
            set(1),
            Event::State {
                ns: "offers/jlcpcb".into(),
                key: "C1".into(),
                value: 9.into(),
            },
        ],
    );
    append(&*s, vec![set(2)]);
    assert_eq!(s.state("offers", "jlcpcb/C1").unwrap(), Some(2.into()));
    let values: Vec<_> = s
        .history("offers", "jlcpcb/C1")
        .unwrap()
        .into_iter()
        .map(|(_, v)| v)
        .collect();
    assert_eq!(values, [serde_json::json!(1), serde_json::json!(2)]);
    append(
        &*s,
        vec![Event::StateDeleted {
            ns: "offers".into(),
            key: "jlcpcb/C1".into(),
        }],
    );
    assert!(s.state_ns("offers").unwrap().is_empty());
}

fn a_failed_batch_leaves_nothing(open: Open) {
    let s = open();
    append(
        &*s,
        vec![
            part("A"),
            Event::ClaimAdded {
                claim: claim("$0", "vin"),
            },
        ],
    );
    let taken = Claim {
        id: 1,
        ..claim(part_id("A").as_str(), "vin")
    };
    let now = now();
    assert!(
        s.append_at(vec![(now, part("B")), (now, Event::ClaimAdded { claim: taken })])
            .is_err()
    );
    assert_eq!(s.head().unwrap(), 2);
    assert!(s.lookup(&mpn("B")).unwrap().is_none());
    append(&*s, vec![part("B")]);
    assert_eq!(s.head().unwrap(), 3);
}

fn writers_take_turns(open: Open) {
    const WRITERS: usize = 4;
    const BATCHES: usize = 25;
    std::thread::scope(|scope| {
        for w in 0..WRITERS {
            scope.spawn(move || {
                let s = open();
                for n in 0..BATCHES {
                    // Every other part is created by all writers.
                    let number = if n % 2 == 0 {
                        format!("S{n}")
                    } else {
                        format!("W{w}-{n}")
                    };
                    append(
                        &*s,
                        vec![
                            change_set(),
                            part(&number),
                            Event::ClaimAdded {
                                claim: claim("$0", "vin"),
                            },
                        ],
                    );
                    assert!(!s.claims(&part_id(&number)).unwrap().is_empty());
                }
            });
        }
    });
    let s = open();
    let total = WRITERS * BATCHES;
    assert_eq!(s.head().unwrap() as usize, 3 * total);
    let seqs: Vec<u64> = s.since(0).unwrap().iter().map(|e| e.seq).collect();
    assert_eq!(seqs, (1..=3 * total as u64).collect::<Vec<_>>());
    let claims = s.claims_by_route(Route::Import).unwrap();
    assert_eq!(claims.len(), total);
    let ids: std::collections::BTreeSet<u64> = claims.iter().map(|c| c.id).collect();
    assert_eq!(ids.len(), total);
    let sets: std::collections::BTreeSet<u64> = claims.iter().map(|c| c.change_set).collect();
    assert_eq!(sets.len(), total);
    let shared = BATCHES.div_ceil(2);
    assert_eq!(
        s.identities(EntityKind::Part).unwrap().len(),
        shared + WRITERS * (BATCHES - shared)
    );
}
