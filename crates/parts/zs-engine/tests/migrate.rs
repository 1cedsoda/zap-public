//! A home of the first store, written by hand, and what a migration makes of it.

use serde_json::json;
use std::path::Path;
use zs_engine::migrate;
use zs_model::*;
use zs_store::{Candidate, ChangeSet, Entry, Event, Reads, Seen, Store, derived_claim_id};

const DS: &str = "https://example.com/ds.pdf";

fn old(id: &str) -> Id {
    Id(id.into())
}

fn identity(id: &str, kind: EntityKind, key: Key, parents: &[&str]) -> Event {
    Event::IdentityCreated {
        identity: Identity {
            id: old(id),
            kind,
            label: key.value.clone(),
            keys: vec![key],
            status: IdentityStatus::Active,
            parents: parents.iter().map(|p| old(p)).collect(),
        },
    }
}

fn claim(id: u64, subject: &str, route: Route, property: &str, value: Value) -> Claim {
    let extracted = route == Route::Extract;
    Claim {
        id,
        subject: old(subject),
        property: property.into(),
        value,
        source: SourceRef {
            connection: if extracted { "zapsourcing" } else { "jlcpcb" }.into(),
            record: "r".into(),
        },
        upstream: None,
        route,
        evidence: vec![],
        confidence: 0.9,
        conditions: vec![],
        valid_from: None,
        recorded: now(),
        change_set: 1,
        terms: TermsRef {
            id: "jlcpcb".into(),
            version: 1,
        },
        scope: Scope::Public,
        rule: extracted.then(|| "extract.datasheet@3025:ordering@1".into()),
    }
}

fn file(bytes: &[u8], kind: ArtifactKind, origin: &str, inputs: Vec<Hash>, label: &str) -> Event {
    Event::ArtifactAdded {
        artifact: Artifact {
            hash: Hash::of(bytes),
            kind,
            media_type: "application/pdf".into(),
            subject: Some(old("part-000001")),
            origin: origin.into(),
            inputs,
            terms: vec![],
            scope: Scope::Public,
            created: now(),
            size: bytes.len() as u64,
            labels: vec![label.into()],
        },
    }
}

fn candidate(a: &str, b: &str, advice: &str) -> Event {
    Event::CandidateFound {
        candidate: Candidate {
            a: old(a),
            b: old(b),
            score: 0.6,
            reason: String::new(),
            advice: advice.into(),
            resolved: None,
        },
    }
}

fn state(ns: &str, key: &str, value: serde_json::Value) -> Event {
    Event::State {
        ns: ns.into(),
        key: key.into(),
        value,
    }
}

fn write(home: &Path, events: Vec<Event>, blobs: &[&[u8]]) {
    let store = home.join("store");
    std::fs::create_dir_all(&store).unwrap();
    let log: String = events
        .into_iter()
        .zip(1..)
        .map(|(event, seq)| {
            let e = Entry {
                seq,
                time: now(),
                event,
            };
            serde_json::to_string(&e).unwrap() + "\n"
        })
        .collect();
    std::fs::write(store.join("log.jsonl"), log + "{\"seq\":99,\"ti").unwrap();
    for b in blobs {
        let hex = Hash::of(b).hex().to_owned();
        let dir = store.join("blobs").join(&hex[..2]);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(&hex[2..]), b).unwrap();
    }
}

#[test]
fn facts_move_and_derivations_stay_behind() {
    let homes = tempfile::tempdir().unwrap();
    let (from, to) = (homes.path().join("old"), homes.path().join("new"));
    let mpn = Key::new("mpn", "diodes/AP2112K-3.3TRG1");
    let mut review = claim(
        3,
        "part-000001",
        Route::Review,
        "package_text",
        Value::text("SOT-23-5"),
    );
    review.evidence = vec![Anchor {
        document: Hash::of(b"pages"),
        page: 1,
        bbox: None,
        text: "SOT-23-5".into(),
    }];
    let misread = claim(4, "part-000001", Route::Extract, "package", Value::text("SOT-89"));
    let events = vec![
        Event::ChangeSet(ChangeSet {
            id: 1,
            author: "zs sync".into(),
            reason: "first".into(),
            time: now(),
        }),
        identity(
            "mfr-000001",
            EntityKind::Manufacturer,
            Key::new("manufacturer", "diodes"),
            &[],
        ),
        identity(
            "mfr-000002",
            EntityKind::Manufacturer,
            Key::new("manufacturer", "torex"),
            &[],
        ),
        identity("part-000001", EntityKind::Part, mpn.clone(), &[]),
        identity(
            "ord-000001",
            EntityKind::Orderable,
            Key::new("lcsc", "C51118"),
            &["part-000001"],
        ),
        identity(
            "part-000002",
            EntityKind::Part,
            Key::new("mpn", "diodes/AP2112K-1.8TRG1"),
            &["mfr-000001"],
        ),
        identity(
            "pkg-000001",
            EntityKind::Package,
            Key::new("package", "SOT-23-5"),
            &[],
        ),
        identity(
            "part-000003",
            EntityKind::Part,
            Key::new("mpn", "diodes/LISTED"),
            &["mfr-000002"],
        ),
        identity(
            "ord-000003",
            EntityKind::Orderable,
            Key::new("lcsc", "C3"),
            &["part-000003"],
        ),
        identity(
            "part-000004",
            EntityKind::Part,
            Key::new("mpn", "diodes/LINKED"),
            &[],
        ),
        identity(
            "sym-000001",
            EntityKind::Symbol,
            Key::new("kicad.symbol", "R:L"),
            &[],
        ),
        candidate("sym-000001", "part-000004", "link"),
        candidate("part-000002", "part-000001", "review"),
        Event::CandidateResolved {
            a: old("sym-000001"),
            b: old("part-000004"),
            resolution: "link".into(),
        },
        Event::ClaimAdded {
            claim: claim(
                1,
                "part-000001",
                Route::Import,
                "rel.package",
                Value::text("pkg-000001"),
            ),
        },
        Event::ClaimAdded {
            claim: claim(
                2,
                "part-000001",
                Route::Import,
                "locator.document",
                Value::text(format!("jlcpcb|{DS}")),
            ),
        },
        Event::ClaimAdded { claim: review },
        Event::ClaimAdded {
            claim: misread.clone(),
        },
        Event::ClaimRetracted {
            claim: 4,
            reason: "misread".into(),
        },
        Event::ClaimAdded {
            claim: claim(
                5,
                "part-000002",
                Route::Extract,
                "mpn",
                Value::text("AP2112K-1.8TRG1"),
            ),
        },
        file(b"%PDF", ArtifactKind::Document, "fetch.document@1", vec![], DS),
        file(
            b"pages",
            ArtifactKind::PageText,
            "extract.pages@4",
            vec![Hash::of(b"%PDF")],
            "pages:1",
        ),
        file(b"symbol", ArtifactKind::SourceFile, "kicad", vec![], "x"),
        state(
            "sync.jlcpcb",
            "C51118",
            json!({ "fingerprint": "f", "id": "ord-000001" }),
        ),
        state("offers", "jlcpcb/C51118", json!({ "stock": 1 })),
        state("offers", "jlcpcb/C51118", json!({ "stock": 2 })),
        state("answers", "part-000001/footprint", json!({})),
    ];
    write(&from, events, &[b"%PDF", b"pages", b"symbol"]);
    let before = std::fs::read(from.join("store/log.jsonl")).unwrap();

    let m = migrate(&from, &to).unwrap();
    assert_eq!(m.identities.values().sum::<usize>(), 8);
    assert_eq!(
        m.identities["mfr"], 1,
        "a manufacturer of ordering rows only goes with them"
    );
    assert_eq!(m.candidates, 1, "the one with the ordering row goes with it");
    assert_eq!((m.derived_claims, m.empty_claims), (2, 0));
    assert_eq!((m.source_files, m.fetched, m.offers), (1, 1, 1));
    assert!(m.missing_files.is_empty());
    assert_eq!(std::fs::read(from.join("store/log.jsonl")).unwrap(), before);
    assert!(migrate(&from, &to).is_err(), "never over a store");

    let s = Store::open(&to).unwrap();
    let part = Id::of_key(EntityKind::Part, &mpn);
    assert_eq!(s.resolve(&old("part-000001")), Some(part.clone()));
    assert_eq!(s.lookup(&mpn), Some(part.clone()));
    let package = s.lookup(&Key::new("package", "SOT-23-5")).unwrap();
    let claims = s.claims(&part);
    let value = |p: &str| {
        let c = claims.iter().find(|c| c.property == p);
        c.unwrap_or_else(|| panic!("{p}")).value.clone()
    };
    assert_eq!(value("rel.package"), Value::text(package.as_str()));
    let review = claims.iter().find(|c| c.route == Route::Review).unwrap();
    assert_eq!(review.evidence[0].document, Hash::of(b"%PDF"));
    assert_eq!(s.facts().change_set(1).unwrap().unwrap().author, "zs sync");
    let again = zs_schema::migrate_claim(&Claim {
        subject: part.clone(),
        ..misread
    })
    .unwrap();
    assert!(
        s.is_retracted(derived_claim_id(&again, 0)),
        "the rejection waits for the next extraction"
    );
    // Nothing but the table that named it speaks for this one, so it is no part any more.
    assert_eq!(m.mentions, 1);
    let named = Key::new("mpn", "diodes/AP2112K-1.8TRG1");
    assert_eq!(s.lookup(&named), None);
    assert!(s.identity(&old("part-000002")).is_none());
    // An offer or a reviewer's link keeps a part, whatever else is said about it.
    for kept in ["LISTED", "LINKED"] {
        let key = Key::new("mpn", format!("diodes/{kept}"));
        assert!(s.lookup(&key).is_some(), "{kept}");
    }

    let o = s.observation("jlcpcb", DS).unwrap();
    assert!(matches!(&o.seen, Seen::Fetched { artifact } if artifact.hash == Hash::of(b"%PDF")));
    assert_eq!(s.read_artifact(&Hash::of(b"%PDF")).unwrap(), b"%PDF");
    assert!(!s.has_blob(&Hash::of(b"pages")));
    let order = s.lookup(&Key::new("lcsc", "C51118")).unwrap();
    assert_eq!(s.state("sync.jlcpcb", "C51118").unwrap()["id"], json!(order));
    assert_eq!(s.facts().history("offers", "jlcpcb/C51118").unwrap().len(), 2);
    assert!(s.state("answers", "part-000001/footprint").is_none());
}
