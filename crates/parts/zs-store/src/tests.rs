use crate::*;
use zs_model::*;

fn meta(kind: ArtifactKind, origin: &str) -> Artifact {
    Artifact {
        hash: Hash(String::new()),
        kind,
        media_type: "text/plain".into(),
        subject: None,
        origin: origin.into(),
        inputs: vec![],
        terms: vec![],
        scope: Scope::Public,
        created: now(),
        size: 0,
        labels: vec![],
    }
}

fn entry(version: u32, text: &str) -> CacheEntry {
    let subject = Id("part_x".into());
    CacheEntry {
        key: CacheEntry::key("r", version, &subject, ""),
        rule: "r".into(),
        version,
        subject,
        params: String::new(),
        reads: vec![(ReadKey::Terms("t".into()), Fingerprint::of("v"))],
        result: Computed::Skipped {
            reason: text.into(),
            code: String::new(),
        },
        verified: Stamp::default(),
    }
}

#[test]
fn a_file_is_recorded_once_per_origin() {
    let s = Store::memory();
    let a = s
        .put_artifact(b"hello", meta(ArtifactKind::SourceFile, "kicad"))
        .unwrap();
    let b = s
        .put_artifact(b"hello", meta(ArtifactKind::SourceFile, "kicad"))
        .unwrap();
    assert_eq!(a, b);
    assert_eq!(s.head(), 1);
    assert_eq!(s.read_artifact(&a.hash).unwrap(), b"hello");
}

#[test]
fn deleting_the_cache_keeps_the_files_of_facts() {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open(dir.path()).unwrap();
    let fact = s
        .put_artifact(b"fact", meta(ArtifactKind::SourceFile, "kicad"))
        .unwrap()
        .hash;
    let derived = s.put_derived(b"derived").unwrap();
    s.put_entry(entry(1, "a")).unwrap();
    s.clear_cache().unwrap();
    assert!(s.entry(&entry(1, "a").key).is_none());
    assert!(s.read_artifact(&derived).is_err());
    drop(s);
    std::fs::remove_dir_all(dir.path().join("cache")).unwrap();
    let s = Store::open(dir.path()).unwrap();
    assert_eq!(s.read_artifact(&fact).unwrap(), b"fact");
}

#[test]
fn the_generation_moves_only_with_a_result() {
    let s = Store::memory();
    let g = s.generation();
    s.put_entry(entry(1, "a")).unwrap();
    assert_eq!(s.generation(), g + 1);
    s.put_entry(entry(2, "a")).unwrap();
    assert_eq!(s.generation(), g + 1, "a new version with the same result");
    assert!(
        s.cache().entry(&entry(1, "a").key).unwrap().is_none(),
        "it replaces the old one"
    );
    s.put_entry(entry(2, "b")).unwrap();
    assert_eq!(s.generation(), g + 2);
}

#[test]
fn a_result_of_another_process_is_seen_after_a_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let (one, two) = (Store::open(dir.path()).unwrap(), Store::open(dir.path()).unwrap());
    let key = entry(1, "a").key;
    assert!(two.entry(&key).is_none());
    one.put_entry(entry(1, "a")).unwrap();
    two.refresh().unwrap();
    assert_eq!(two.entry(&key).unwrap().result, entry(1, "a").result);
}

#[test]
fn a_job_is_leased_to_one_worker() {
    let s = Store::memory();
    let job = |key: &str| Job {
        key: key.into(),
        rule: "r".into(),
        version: 1,
        subject: Id("part_x".into()),
        kind: ArtifactKind::PinTable,
    };
    for key in ["a", "b", "a"] {
        s.cache().enqueue(&job(key)).unwrap();
    }
    assert_eq!(s.cache().take_job().unwrap(), Some(job("a")));
    assert_eq!(s.cache().take_job().unwrap(), Some(job("b")));
    assert_eq!(s.cache().take_job().unwrap(), None);
    s.finish_job("a").unwrap();
    assert_eq!(s.cache().jobs().unwrap(), vec![job("b")]);
}

#[test]
fn derived_claims_keep_their_id_over_versions_and_stay_exact_in_json() {
    let claim = |rule: &str, confidence: f32| Claim {
        id: 0,
        subject: Id("part_x".into()),
        property: "pitch".into(),
        value: Value::qty(0.5e-3, Unit::Metre),
        source: SourceRef {
            connection: "zapsourcing".into(),
            record: String::new(),
        },
        upstream: None,
        route: Route::Extract,
        evidence: vec![],
        confidence,
        conditions: vec![],
        valid_from: None,
        recorded: now(),
        change_set: 0,
        terms: TermsRef {
            id: "manufacturer".into(),
            version: 1,
        },
        scope: Scope::Public,
        rule: Some(rule.into()),
    };
    let old = claim("extract.datasheet@1004:package@1", 0.8);
    let new = claim("extract.datasheet@2013:package@3", 0.9);
    let id = derived_claim_id(&old, 0);
    assert_eq!(id, derived_claim_id(&new, 0));
    assert!(is_derived_id(id) && id < 1 << 53);
    assert_ne!(id, derived_claim_id(&old, 1));
    assert_ne!(
        id,
        derived_claim_id(&claim("extract.datasheet@2013:ratings@3", 0.9), 0)
    );
    let (a, b) = (Claim { id, ..old }, Claim { id, ..new });
    assert_ne!(
        claim_fingerprint(&a),
        claim_fingerprint(&b),
        "the confidence moved"
    );
}

#[test]
fn a_store_of_the_first_version_is_not_touched() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("store")).unwrap();
    std::fs::write(dir.path().join("store/log.jsonl"), "").unwrap();
    let e = Store::open(dir.path()).err().unwrap();
    assert!(e.to_string().contains("zs migrate"), "{e}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    assert_eq!(std::fs::read_dir(dir.path().join("store")).unwrap().count(), 1);
}

#[test]
fn live_only_data_does_not_reach_the_cache_or_the_disk() {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open(dir.path()).unwrap();
    let live = TermsRecord {
        id: "digikey".into(),
        connection: "digikey".into(),
        version: 1,
        url: String::new(),
        fetched: None,
        text_hash: None,
        licence: Licence {
            spdx: None,
            class: LicenceClass::UserImportOnly,
            obligations: vec![Obligation::NoStore],
        },
        verified: true,
        note: String::new(),
    };
    s.append(vec![Event::TermsRecorded { terms: live.clone() }])
        .unwrap();
    let mut a = meta(ArtifactKind::Emission, "target.web@1");
    a.terms = vec![live.reference()];
    let refused = |r: Result<()>| assert!(matches!(r, Err(StoreError::LiveOnly(_))), "{r:?}");
    refused(s.put_artifact(b"stock 5", a.clone()).map(|_| ()));
    refused(s.put_derived_file(b"stock 5", a.clone()).map(|_| ()));
    let result = Computed::Output {
        artifact: a,
        claims: vec![],
        losses: vec![],
    };
    refused(
        s.put_entry(CacheEntry {
            result,
            ..entry(1, "a")
        })
        .map(|_| ()),
    );
    assert!(!s.has_blob(&Hash::of(b"stock 5")));
    assert!(s.entry(&entry(1, "a").key).is_none());
}
