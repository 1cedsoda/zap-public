//! End-to-end tests of the engine on fake connections and a fake extractor: no network, no PDFs.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use zs_connect::packages::text_parent;
use zs_connect::providers::{fake::Fake, terms};
use zs_connect::record::Parent;
use zs_connect::{Fact, FileRef, Link, Record, Target};
use zs_derive::Answer;
use zs_engine::view::ReviewDecision;
use zs_engine::{BoxedProvider, Engine};
use zs_extract::confidence::{Judged, PINS};
use zs_extract::{Extracted, Extraction, Extractor, Hint, Page, PageText, PinRow};
use zs_identity::mpn_key;
use zs_model::*;
use zs_store::{Reads, Store};
use zs_terms::Audience;

const DIODES: &str = "Diodes Incorporated";
const AP2112: &str = "AP2112K-3.3TRG1";

/// A pin table that needs no review.
fn sure() -> BTreeMap<String, Judged> {
    [(PINS.to_owned(), Judged::certain())].into()
}
fn fake_pages(_: &[u8]) -> Result<PageText, String> {
    Ok(PageText {
        ocr: Vec::new(),
        pages: vec![Page {
            number: 1,
            width: 612.0,
            height: 792.0,
            lines: vec![],
        }],
    })
}

struct Counting(Arc<AtomicUsize>);

impl Extractor for Counting {
    fn name(&self) -> &str {
        "counting"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extract(&self, _: &PageText, _: &Hint) -> Result<Extraction, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let pins = [
            ("1", "VIN"),
            ("2", "GND"),
            ("3", "EN"),
            ("4", "NC"),
            ("5", "VOUT"),
        ]
        .into_iter()
        .map(|(n, s)| PinRow {
            number: n.into(),
            name: s.into(),
            pin_type: None,
            description: String::new(),
            page: 3,
            bbox: None,
        })
        .collect();
        Ok(Extraction {
            values: vec![Extracted {
                property: "supply_voltage.abs_max".into(),
                value: Value::qty(6.0, Unit::Volt),
                conditions: vec![],
                page: 4,
                bbox: Some([10.0, 10.0, 50.0, 20.0]),
                text: "6 V".into(),
                confidence: 0.95,
            }],
            pins,
            judged: sure(),
            ..Extraction::default()
        })
    }
}

/// Pins of the AP2112K, and a package statement if given, at an extractor version.
struct Versioned {
    version: u32,
    package: Option<&'static str>,
}

impl Extractor for Versioned {
    fn name(&self) -> &str {
        "versioned"
    }
    fn version(&self) -> u32 {
        self.version
    }
    fn extract(&self, doc: &PageText, hint: &Hint) -> Result<Extraction, String> {
        let mut x = Counting(Arc::new(AtomicUsize::new(0))).extract(doc, hint)?;
        x.values.extend(self.package.map(|p| Extracted {
            property: "package".into(),
            value: Value::text(p),
            conditions: vec![],
            page: 1,
            bbox: None,
            text: p.into(),
            confidence: 0.95,
        }));
        Ok(x)
    }
}

fn order(code: &str, maker: &str, mpn: &str, package: &str, datasheet: Option<&str>) -> Record {
    let mut links = Vec::new();
    if let Some(p) = text_parent(package) {
        links.push(Link {
            relation: "package".into(),
            entity: p.entity,
            keys: p.keys,
            label: p.label,
        });
    }
    let files = datasheet
        .map(|d| FileRef {
            kind: ArtifactKind::Document,
            name: format!("{code}.pdf"),
            media_type: "application/pdf".into(),
            target: Target::Parent,
            bytes: None,
            locator: Some(d.into()),
            upstream: Some("manufacturer:diodes".into()),
        })
        .into_iter()
        .collect();
    Record {
        key: code.into(),
        entity: EntityKind::Orderable,
        label: code.into(),
        keys: vec![Key::new("lcsc", code)],
        parent: Some(Parent {
            entity: EntityKind::Part,
            keys: vec![mpn_key(maker, mpn)],
            label: mpn.into(),
        }),
        facts: vec![
            Fact::own("library", Value::text("extended")),
            Fact::parent("mpn", Value::text(mpn)),
            Fact::parent("manufacturer", Value::text(maker)),
            Fact::parent("package_text", Value::text(package)),
            Fact::parent(
                "category",
                Value::text("Voltage Regulators - Linear, Low Drop Out (LDO) Regulators"),
            ),
            Fact::parent("output_voltage.nominal", Value::qty(3.3, Unit::Volt)),
            Fact::parent("output_current.recommended", Value::qty(0.6, Unit::Ampere)),
        ],
        files,
        links,
    }
}

fn source(id: &str, terms: TermsRecord, records: Vec<Record>) -> Fake {
    let mut f = Fake::new(id, terms);
    f.records = records;
    f.documents
        .insert("ds1".into(), b"%PDF-1.7 first revision".to_vec());
    f.documents
        .insert("ds2".into(), b"%PDF-1.7 second revision".to_vec());
    f
}

fn jlc(records: Vec<Record>) -> Fake {
    source("jlcpcb", terms("jlcpcb"), records)
}
fn connected(source: Fake) -> zs_engine::Connection {
    let source: BoxedProvider = Box::new(source);
    source.into()
}

fn engine(providers: Vec<BoxedProvider>) -> Engine {
    let mut e = Engine::with_providers(Store::memory(), providers).unwrap();
    e.config.pages = fake_pages;
    e.config.document_facts = |_| Ok(Default::default());
    e.config.extractors = Arc::new(Vec::<Box<dyn Extractor>>::new);
    e
}

fn part(e: &Engine, maker: &str, mpn: &str) -> Id {
    e.store.lookup(&mpn_key(maker, mpn)).expect("part synced")
}

fn custom_terms(id: &str, class: LicenceClass) -> TermsRecord {
    TermsRecord {
        id: id.into(),
        connection: id.into(),
        version: 1,
        url: format!("https://{id}.example/terms"),
        fetched: None,
        text_hash: None,
        licence: Licence {
            spdx: None,
            class,
            obligations: vec![Obligation::Attribute {
                text: format!("data by {id}"),
            }],
        },
        verified: true,
        note: String::new(),
    }
}

#[test]
fn a_second_sync_of_unchanged_data_writes_only_its_activity() {
    let mut e = engine(vec![Box::new(jlc(vec![order(
        "C51118",
        DIODES,
        AP2112,
        "SOT-25-5",
        Some("ds1"),
    )]))]);
    let first = e.sync("jlcpcb").unwrap();
    assert_eq!(first.new, 1);
    assert_eq!(first.identities_created, 3, "orderable, part and package");
    assert!(first.claims_written > 0);
    let head = e.store.head();
    let second = e.sync("jlcpcb").unwrap();
    assert_eq!(
        (
            second.new,
            second.changed,
            second.unchanged,
            second.claims_written
        ),
        (0, 0, 1, 0)
    );
    assert_eq!(e.store.head(), head + 1);
}

#[test]
fn the_clone_of_another_maker_is_a_candidate_not_a_merge() {
    let mut e = engine(vec![Box::new(jlc(vec![
        order("C51118", DIODES, AP2112, "SOT-25-5", None),
        order("C2845288", "TECH PUBLIC", AP2112, "SOT-23-5", None),
    ]))]);
    let r = e.sync("jlcpcb").unwrap();
    assert!(r.candidates >= 1);
    let a = part(&e, DIODES, AP2112);
    let b = part(&e, "TECH PUBLIC", AP2112);
    assert_ne!(a, b);
    let c = e.candidates();
    assert!(
        c.iter()
            .any(|(x, y, v)| ((x == &a && y == &b) || (x == &b && y == &a))
                && v.advice == "review"
                && v.resolved.is_none())
    );
    assert!(e.review_queue().iter().any(|i| i.property == "identity"));
    e.resolve_candidate(&c[0].0, &c[0].1, "distinct", "tester", "different makers")
        .unwrap();
    assert!(
        e.candidates()
            .iter()
            .all(|(_, _, v)| v.resolved.as_deref() == Some("distinct"))
    );
}

#[test]
fn a_mirror_is_one_root_with_its_upstream() {
    let mut mirror = source("jlcparts", terms("jlcparts"), vec![]);
    mirror.upstream_of_all = Some("jlcpcb".into());
    let mut rec = order("C51118", DIODES, AP2112, "SOT-25-5", None);
    rec.files.push(FileRef {
        kind: ArtifactKind::SourceFile,
        name: "row.json".into(),
        media_type: "application/json".into(),
        target: Target::Own,
        bytes: Some(b"{\"lcsc\":\"C51118\"}".to_vec()),
        locator: None,
        upstream: None,
    });
    mirror.records.push(rec);
    let mut e = engine(vec![
        Box::new(jlc(vec![order("C51118", DIODES, AP2112, "SOT-25-5", None)])),
        Box::new(mirror),
    ]);
    e.sync("jlcpcb").unwrap();
    let r = e.sync("jlcparts").unwrap();
    assert_eq!(r.identities_created, 0, "the mirror names known identities");
    let id = part(&e, DIODES, AP2112);
    let view = e.part(&id).unwrap();
    let vout = view
        .properties
        .iter()
        .find(|p| p.property == "output_voltage.nominal")
        .unwrap();
    assert_eq!(vout.claims.len(), 2);
    assert_eq!(vout.reduced.confirmations, vec!["jlcpcb".to_owned()]);
    let ord = e.store.lookup(&Key::new("lcsc", "C51118")).unwrap();
    let art = e.store.files_of(&ord, Some(ArtifactKind::SourceFile))[0]
        .hash
        .clone();
    assert_eq!(e.lineage(&art).roots, vec!["jlcpcb".to_owned()]);
}

#[test]
fn a_fourth_source_needs_only_a_provider_and_terms() {
    let acme_record = Record {
        key: "A-1".into(),
        entity: EntityKind::Part,
        label: AP2112.into(),
        keys: vec![mpn_key(DIODES, AP2112)],
        parent: None,
        facts: vec![
            Fact::own("output_voltage.nominal", Value::qty(3.0, Unit::Volt)),
            Fact::own("output_current.recommended", Value::qty(0.6, Unit::Ampere)),
        ],
        files: vec![],
        links: vec![],
    };
    let acme = source(
        "acme",
        custom_terms("acme", LicenceClass::Attribution),
        vec![acme_record],
    );
    let mut e = engine(vec![
        Box::new(jlc(vec![order("C51118", DIODES, AP2112, "SOT-25-5", None)])),
        Box::new(acme),
    ]);
    e.sync("jlcpcb").unwrap();
    e.sync("acme").unwrap();
    let id = part(&e, DIODES, AP2112);
    let view = e.part(&id).unwrap();
    assert!(view.sources.contains(&"acme".to_owned()));
    let iout = view
        .properties
        .iter()
        .find(|p| p.property == "output_current.recommended")
        .unwrap();
    assert_eq!(
        iout.reduced.confirmations.len(),
        2,
        "two independent roots corroborate"
    );
    let conflicts = e.conflicts();
    assert!(
        conflicts
            .iter()
            .any(|c| c.subject == id && c.property == "output_voltage.nominal")
    );
    let src = e.sources();
    assert!(
        src.iter()
            .any(|s| s.id == "acme" && s.terms.id == "acme" && s.last_sync.is_some())
    );

    let jlc_vout = view
        .properties
        .iter()
        .find(|p| p.property == "output_voltage.nominal")
        .unwrap()
        .claims
        .iter()
        .find(|c| c.claim.source.connection == "jlcpcb")
        .unwrap()
        .claim
        .id;
    e.review(ReviewDecision {
        subject: id.clone(),
        property: "output_voltage.nominal".into(),
        action: "accept".into(),
        claim: Some(jlc_vout),
        value: None,
        author: "tester".into(),
        reason: "datasheet says 3.3 V".into(),
    })
    .unwrap();
    assert!(
        !e.conflicts()
            .iter()
            .any(|c| c.subject == id && c.property == "output_voltage.nominal")
    );
    assert_eq!(e.part(&id).unwrap().verification, "verified");
}

#[test]
fn need_answers_four_ways_on_the_real_rules() {
    let mut e = engine(vec![Box::new(jlc(vec![
        order("C51118", DIODES, AP2112, "SOT-25-5", Some("ds1")),
        order("C999", "Acme", "ODD-1", "FOOBAR", None),
    ]))]);
    e.sync("jlcpcb").unwrap();
    let ldo = part(&e, DIODES, AP2112);
    match e.need(&ldo, ArtifactKind::Footprint) {
        Answer::Ready { route, .. } => assert!(route.starts_with("generate.footprint@")),
        other => panic!("{other:?}"),
    }
    assert_eq!(e.need(&ldo, ArtifactKind::Document).name(), "pending");
    assert_eq!(e.need(&ldo, ArtifactKind::Body).name(), "degraded");
    let odd = part(&e, "Acme", "ODD-1");
    assert_eq!(e.need(&odd, ArtifactKind::Footprint).name(), "impossible");
    assert_eq!(e.cached(&ldo, ArtifactKind::Footprint).unwrap().name(), "ready");
    let bundle = e.bundle(&ldo, &Audience::Anyone).unwrap();
    assert_eq!(bundle.footprints.len(), 1);
    assert_eq!(bundle.bodies.len(), 1);
    assert!(
        e.search(&zs_engine::view::SearchQuery {
            text: "ap2112".into(),
            ..Default::default()
        })
        .iter()
        .any(|h| h.id == ldo && h.footprint.is_some())
    );
    let fp = e.report_footprints();
    assert!(
        fp.missing
            .iter()
            .any(|m| m.package_text == "FOOBAR" && m.normalized.is_none() && m.mpns == ["ODD-1"]),
        "{:?}",
        fp.missing
    );
    assert!(fp.to_markdown().contains("| FOOBAR | – | 1 |"));
}

#[test]
fn a_new_document_revision_with_the_same_text_reuses_the_extraction() {
    let runs = Arc::new(AtomicUsize::new(0));
    let mut e = engine(vec![Box::new(jlc(vec![order(
        "C51118",
        DIODES,
        AP2112,
        "SOT-25-5",
        Some("ds1"),
    )]))]);
    let counter = runs.clone();
    e.config.extractors = Arc::new(move || vec![Box::new(Counting(counter.clone())) as Box<dyn Extractor>]);
    e.sync("jlcpcb").unwrap();
    let id = part(&e, DIODES, AP2112);
    assert_eq!(e.need(&id, ArtifactKind::PinTable).name(), "pending");
    let jobs = e.work(10);
    assert!(jobs.iter().all(|j| j.status == "done"), "{jobs:?}");
    let first = e.need(&id, ArtifactKind::PinTable);
    assert_eq!(first.name(), "ready");
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    assert!(e.view().claims(&id).iter().any(|c| c.route == Route::Extract
        && c.property == "supply_voltage.abs_max"
        && !c.evidence.is_empty()));

    e.providers[0] = connected(jlc(vec![order(
        "C51118",
        DIODES,
        AP2112,
        "SOT-25-5",
        Some("ds2"),
    )]));
    assert_eq!(e.sync("jlcpcb").unwrap().changed, 1);
    assert_eq!(
        e.need(&id, ArtifactKind::PinTable).name(),
        "pending",
        "the new revision is fetched"
    );
    e.work(10);
    assert_eq!(e.need(&id, ArtifactKind::PinTable), first);
    assert_eq!(
        runs.load(Ordering::SeqCst),
        1,
        "same page text: extraction not run again"
    );
}

#[test]
fn publish_refuses_what_may_not_be_redistributed() {
    let mut rec = order("C51118", DIODES, AP2112, "SOT-25-5", None);
    rec.files.push(FileRef {
        kind: ArtifactKind::SourceFile,
        name: "listing.json".into(),
        media_type: "application/json".into(),
        target: Target::Own,
        bytes: Some(b"{\"jlc\":true}".to_vec()),
        locator: None,
        upstream: None,
    });
    let mut e = engine(vec![Box::new(jlc(vec![rec]))]);
    e.sync("jlcpcb").unwrap();
    let id = part(&e, DIODES, AP2112);
    assert_eq!(e.need(&id, ArtifactKind::Footprint).name(), "ready");
    let dir = tempfile::tempdir().unwrap();
    let r = e.publish(dir.path(), "poc-test").unwrap();
    let jlc_file = Hash::of(b"{\"jlc\":true}");
    assert!(r.refused.iter().any(|(h, _)| *h == jlc_file));
    assert!(r.artifacts >= 2, "generated package and footprint pass");
    assert!(dir.path().join("NOTICES.txt").exists());
    assert!(dir.path().join("manifest.json").exists());
    assert!(!dir.path().join("artifacts").join(jlc_file.hex()).exists());
    assert!(r.notices.contains("zapsourcing"));
}

#[test]
fn a_terms_change_narrows_what_is_served() {
    let rec = Record {
        key: "A-1".into(),
        entity: EntityKind::Part,
        label: "X1".into(),
        keys: vec![mpn_key("Acme", "X1")],
        parent: None,
        facts: vec![],
        files: vec![FileRef {
            kind: ArtifactKind::SourceFile,
            name: "x1.txt".into(),
            media_type: "text/plain".into(),
            target: Target::Own,
            bytes: Some(b"x1 data".to_vec()),
            locator: None,
            upstream: None,
        }],
        links: vec![],
    };
    let mut e = engine(vec![Box::new(source(
        "acme",
        custom_terms("acme", LicenceClass::Open),
        vec![rec],
    ))]);
    e.sync("acme").unwrap();
    let h = Hash::of(b"x1 data");
    assert!(e.artifact_bytes(&h, &Audience::Anyone).is_ok());
    let affected = e
        .record_terms(
            custom_terms("acme", LicenceClass::UserImportOnly),
            "tester",
            "acme restricted its terms",
        )
        .unwrap();
    assert!(affected.iter().any(|a| a.hash == h && !a.viewable));
    assert!(e.artifact_bytes(&h, &Audience::Anyone).is_err());
}

#[test]
fn a_tenant_claim_stays_in_its_tenant() {
    let mut e = engine(vec![Box::new(jlc(vec![order(
        "C51118", DIODES, AP2112, "SOT-25-5", None,
    )]))]);
    e.sync("jlcpcb").unwrap();
    let id = part(&e, DIODES, AP2112);
    let claim = Claim {
        id: 0,
        subject: id.clone(),
        property: "approved".into(),
        value: Value::Bool { value: true },
        source: SourceRef {
            connection: "upload".into(),
            record: "bom-1".into(),
        },
        upstream: None,
        route: Route::Import,
        evidence: vec![],
        confidence: 1.0,
        conditions: vec![],
        valid_from: None,
        recorded: now(),
        change_set: 0,
        terms: TermsRef {
            id: "upload".into(),
            version: 1,
        },
        scope: Scope::Tenant("acme".into()),
        rule: None,
    };
    e.push_claim(claim, "acme-user", "company approval").unwrap();
    let public = e.part_for(&id, &Audience::Anyone).unwrap();
    assert!(!public.properties.iter().any(|p| p.property == "approved"));
    let other = e.part_for(&id, &Audience::Tenant("other".into())).unwrap();
    assert!(!other.properties.iter().any(|p| p.property == "approved"));
    let own = e.part_for(&id, &Audience::Tenant("acme".into())).unwrap();
    assert!(own.properties.iter().any(|p| p.property == "approved"));
}

/// The pins of [`Counting`], unsure.
struct Doubtful;

impl Extractor for Doubtful {
    fn name(&self) -> &str {
        "doubtful"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extract(&self, doc: &PageText, hint: &Hint) -> Result<Extraction, String> {
        let mut x = Counting(Arc::new(AtomicUsize::new(0))).extract(doc, hint)?;
        x.judged.insert(
            PINS.into(),
            Judged {
                confidence: 0.4,
                facts: [("complete".to_owned(), 0.0)].into(),
            },
        );
        Ok(x)
    }
}

#[test]
fn an_uncertain_pin_table_waits_for_a_person() {
    let mut e = engine(vec![Box::new(jlc(vec![order(
        "C51118",
        DIODES,
        AP2112,
        "SOT-25-5",
        Some("ds1"),
    )]))]);
    e.config.extractors = Arc::new(|| vec![Box::new(Doubtful) as Box<dyn Extractor>]);
    e.sync("jlcpcb").unwrap();
    let id = part(&e, DIODES, AP2112);
    e.need(&id, ArtifactKind::Symbol);
    e.work(10);
    // No pin table and no symbol from it, and the answer says why.
    for kind in [ArtifactKind::PinTable, ArtifactKind::Symbol] {
        match e.need(&id, kind) {
            Answer::Impossible { reasons } => assert!(
                kind == ArtifactKind::Symbol
                    || reasons
                        .iter()
                        .any(|r| r.code == "pin_table_proposed" && r.detail.contains("40 %")),
                "{reasons:?}"
            ),
            other => panic!("{kind:?}: {other:?}"),
        }
    }
    let item = e
        .review_queue()
        .into_iter()
        .find(|i| i.property == "pin_table.proposal")
        .expect("the proposal is in the review queue");
    let claim = item.claims[0].claim.clone();
    let Value::Json { json } = &claim.value else {
        panic!("{:?}", claim.value)
    };
    assert_eq!(json["rows"].as_array().map(Vec::len), Some(5));
    assert_eq!(json["doubts"][0], "the numbering has gaps");
    assert!(!claim.evidence.is_empty());

    let shown = e.part(&id).unwrap().pin_proposal.expect("the part shows it");
    assert_eq!((shown.claim, shown.rows.len()), (claim.id, 5));
    assert_eq!(shown.doubts[0], "the numbering has gaps");
    let mut twice = json.clone();
    twice["rows"][1]["number"] = twice["rows"][0]["number"].clone();
    let slip = e.review(ReviewDecision {
        subject: id.clone(),
        property: "pin_table.proposal".into(),
        action: "correct".into(),
        claim: Some(claim.id),
        value: Some(Value::Json { json: twice }),
        author: "charlie".into(),
        reason: "typed".into(),
    });
    assert!(slip.unwrap_err().contains("listed twice"));

    e.review(ReviewDecision {
        subject: id.clone(),
        property: String::new(),
        action: "accept".into(),
        claim: Some(claim.id),
        value: None,
        author: "charlie".into(),
        reason: "compared with page 3".into(),
    })
    .unwrap();
    for kind in [ArtifactKind::PinTable, ArtifactKind::Symbol] {
        assert_eq!(e.need(&id, kind).name(), "ready", "{kind:?}");
    }
    assert!(e.part(&id).unwrap().pin_proposal.is_none());
    assert!(
        !e.review_queue()
            .iter()
            .any(|i| i.property == "pin_table.proposal")
    );
}
struct OrderingTable;

impl Extractor for OrderingTable {
    fn name(&self) -> &str {
        "ordering"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extract(&self, _: &PageText, _: &Hint) -> Result<Extraction, String> {
        Ok(Extraction {
            values: vec![],
            pins: vec![],
            ordering: [
                (AP2112, "SOT-25"),
                ("AP2112K-1.8TRG1", "SOT-25"),
                ("AP2112R5-3.3TRG1", "SOT-89-5"),
            ]
            .map(|(number, package)| zs_extract::OrderRow {
                mpn: number.into(),
                package: package.into(),
                ..Default::default()
            })
            .into(),
            ..Extraction::default()
        })
    }
}

#[test]
fn a_pending_model_leaves_a_box_and_the_job_turns_it_into_the_model() {
    let mut rec = order("C51118", DIODES, AP2112, "SOT-25-5", None);
    rec.files.push(FileRef {
        kind: ArtifactKind::Model3d,
        name: "SOT-23-5.step".into(),
        media_type: "model/step".into(),
        target: Target::Parent,
        bytes: None,
        locator: Some("models/SOT-23-5.step".into()),
        upstream: None,
    });
    let mut fake = jlc(vec![rec]);
    fake.documents.insert(
        "models/SOT-23-5.step".into(),
        b"ISO-10303-21; a step file".to_vec(),
    );
    let mut e = engine(vec![Box::new(fake)]);
    e.sync("jlcpcb").unwrap();
    let id = part(&e, DIODES, AP2112);
    match e.need(&id, ArtifactKind::Body) {
        Answer::Degraded { route, .. } => assert!(route.starts_with("body.box@")),
        other => panic!("{other:?}"),
    }
    assert_eq!(e.stats().jobs_queued, 1, "the model download stays queued");
    let jobs = e.work(10);
    assert!(
        jobs.iter()
            .any(|j| j.rule == "fetch.model3d" && j.status == "done"),
        "{jobs:?}"
    );
    match e.need(&id, ArtifactKind::Body) {
        Answer::Ready { route, .. } => assert!(route.starts_with("body.model@")),
        other => panic!("{other:?}"),
    }
}

/// KiCad names a model for some footprints that its model repository does not hold (TP4056-42-ESOP8).
#[test]
fn a_missing_model_file_leads_to_the_next_one() {
    let mut rec = order("C51118", DIODES, AP2112, "SOT-25-5", None);
    for name in ["missing", "SOT-23-5"] {
        rec.files.push(FileRef {
            kind: ArtifactKind::Model3d,
            name: format!("{name}.step"),
            media_type: "model/step".into(),
            target: Target::Parent,
            bytes: None,
            locator: Some(format!("models/{name}.step")),
            upstream: None,
        });
    }
    let mut fake = jlc(vec![rec]);
    fake.documents.insert(
        "models/SOT-23-5.step".into(),
        b"ISO-10303-21; a step file".to_vec(),
    );
    let mut e = engine(vec![Box::new(fake)]);
    e.sync("jlcpcb").unwrap();
    let id = part(&e, DIODES, AP2112);
    e.need(&id, ArtifactKind::Body);
    e.work(10);
    match e.need(&id, ArtifactKind::Body) {
        Answer::Ready { route, .. } => assert!(route.starts_with("body.model@")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn reports_render() {
    let mut e = engine(vec![Box::new(jlc(vec![
        order("C51118", DIODES, AP2112, "SOT-25-5", None),
        order("C2845288", "TECH PUBLIC", AP2112, "SOT-23-5", None),
    ]))]);
    e.sync("jlcpcb").unwrap();
    let all = e.need_all(&[ArtifactKind::Footprint, ArtifactKind::Body], true, |_, _, _| {});
    assert_eq!(all.parts, 2);
    assert!(
        all.counts
            .iter()
            .any(|(k, a, n)| k == "footprint" && a == "ready" && *n == 2)
    );
    let fp = e.report_footprints();
    assert_eq!(fp.by_package.len(), 1);
    assert!(fp.to_markdown().contains("SOT-23-5"));
    assert!(e.report_conflicts().to_markdown().starts_with("# Conflicts"));
    let cov = e.report_coverage();
    assert_eq!(cov.parts, 2);
    assert!(cov.candidates.iter().any(|(a, o, _)| a == "review" && *o >= 1));
    let lic = e.report_licences();
    assert!(lic.by_class.iter().any(|(c, _)| c == "open"));
    assert!(lic.to_markdown().contains("Refused by publish"));
}

#[test]
fn fetching_a_part_pulls_the_library_sources_for_it() {
    let library_record = Record {
        key: "A-1".into(),
        entity: EntityKind::Part,
        label: AP2112.into(),
        keys: vec![mpn_key(DIODES, AP2112)],
        parent: None,
        facts: vec![Fact::own("output_voltage.nominal", Value::qty(3.3, Unit::Volt))],
        files: vec![],
        links: vec![],
    };
    let library = source(
        "acme",
        custom_terms("acme", LicenceClass::Attribution),
        vec![library_record],
    );
    let mut e = engine(vec![
        Box::new(jlc(vec![order("C51118", DIODES, AP2112, "SOT-25-5", None)])),
        Box::new(library),
    ]);
    let report = e.fetch_part("jlcpcb", "C51118").unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.listed, 2);
    let id = part(&e, DIODES, AP2112);
    assert!(e.part(&id).unwrap().sources.contains(&"acme".to_owned()));
}

#[test]
fn an_extraction_without_pins_is_impossible_and_not_run_again() {
    let mut e = engine(vec![Box::new(jlc(vec![order(
        "C51118",
        DIODES,
        AP2112,
        "SOT-25-5",
        Some("ds1"),
    )]))]);
    e.config.extractors = Arc::new(|| vec![Box::new(OrderingTable) as Box<dyn Extractor>]);
    e.sync("jlcpcb").unwrap();
    let id = part(&e, DIODES, AP2112);
    assert_eq!(e.need(&id, ArtifactKind::PinTable).name(), "pending");
    let jobs = e.work(10);
    assert!(
        jobs.iter()
            .any(|j| j.rule == "extract.datasheet" && j.status == "failed"),
        "{jobs:?}"
    );
    assert_eq!(
        e.find_mentions("AP2112K-1.8TRG1").len(),
        1,
        "ordering rows survive the failure"
    );
    match e.need(&id, ArtifactKind::PinTable) {
        Answer::Impossible { reasons } => {
            assert!(reasons.iter().any(|r| r.code == "no_pin_table"), "{reasons:?}")
        }
        other => panic!("{other:?}"),
    }
    match e.need(&id, ArtifactKind::Symbol) {
        Answer::Impossible { reasons } => {
            assert!(reasons.iter().any(|r| r.code == "no_pin_table"), "{reasons:?}")
        }
        other => panic!("{other:?}"),
    }
    assert!(e.work(10).is_empty(), "negative-cached, nothing queued again");
}

#[test]
fn checked_needs_a_passing_terminal_count() {
    let mut e = engine(vec![Box::new(jlc(vec![order(
        "C51118", DIODES, AP2112, "SOT-25-5", None,
    )]))]);
    e.sync("jlcpcb").unwrap();
    let id = part(&e, DIODES, AP2112);
    assert_eq!(e.need(&id, ArtifactKind::Report).name(), "ready");
    assert_eq!(
        e.part(&id).unwrap().verification,
        "unchecked",
        "a footprint without a symbol is not checked"
    );
}

/// LCSC C6203 and friends: an old extractor version read a sibling's package from the datasheet.
#[test]
fn an_extracted_package_loses_to_the_distributor_and_goes_with_its_extractor_version() {
    // The extraction's package has an identity too, so only the ranking keeps it out.
    let mut e = engine(vec![Box::new(jlc(vec![
        order("C51118", DIODES, AP2112, "SOT-25-5", Some("ds1")),
        order("C1", "Other", "OTHER-1", "SOT-23-3", None),
    ]))]);
    e.config.extractors = Arc::new(|| {
        vec![Box::new(Versioned {
            version: 1,
            package: Some("SOT-23-3"),
        }) as Box<dyn Extractor>]
    });
    e.sync("jlcpcb").unwrap();
    let id = part(&e, DIODES, AP2112);
    assert_eq!(e.need(&id, ArtifactKind::PinTable).name(), "pending");
    e.work(10);
    let extracted = |e: &Engine| {
        e.view()
            .claims(&id)
            .iter()
            .filter(|c| c.route == Route::Extract && c.property == "package")
            .count()
    };
    assert_eq!(extracted(&e), 1);
    assert_eq!(
        e.part_record(&id, &Audience::Anyone).package.as_deref(),
        Some("SOT-23-5")
    );
    let package = e
        .part(&id)
        .unwrap()
        .properties
        .into_iter()
        .find(|p| p.property == "package")
        .expect("package property");
    assert_eq!(package.display, "SOT-25-5", "{package:?}");

    // A new extractor version re-derives, and what the old one said no longer counts.
    e.config.extractors = Arc::new(|| {
        vec![Box::new(Versioned {
            version: 2,
            package: None,
        }) as Box<dyn Extractor>]
    });
    assert_eq!(e.need(&id, ArtifactKind::PinTable).name(), "pending");
    let jobs = e.work(10);
    assert!(jobs.iter().all(|j| j.status == "done"), "{jobs:?}");
    assert_eq!(extracted(&e), 0);
}

/// A LibrePCB package record as the connection lists it, under the package of its outline.
fn librepcb_package(uuid: &str, label: &str, text: &'static [u8]) -> Record {
    let text_of = String::from_utf8_lossy(text);
    let arg = |k: &str| {
        let start = text_of.find(&format!("({k} \"")).unwrap() + k.len() + 3;
        let len = text_of[start..].find('"').unwrap();
        text_of[start..start + len].to_owned()
    };
    Record {
        key: format!("pkg/{uuid}"),
        entity: EntityKind::Package,
        label: label.into(),
        keys: vec![Key::new("librepcb.package", uuid)],
        parent: zs_connect::providers::librepcb::LibrePcb::package_parent(&text_of),
        facts: vec![
            Fact::own("description", Value::text(arg("description"))),
            Fact::own("keywords", Value::text(arg("keywords"))),
        ],
        files: vec![FileRef {
            kind: ArtifactKind::SourceFile,
            name: "package.lp".into(),
            media_type: "application/x-librepcb-package".into(),
            target: Target::Own,
            bytes: Some(text.to_vec()),
            locator: None,
            upstream: None,
        }],
        links: vec![],
    }
}

/// The live store: LibrePCB's TO-236 `SOT23` (labelled by its UUID, created from a device link) and its
/// MO-178 `SOT23-3` once sat under one `SOT-23-3`, and the shorter label won.
#[test]
fn a_sot23_part_meets_the_library_outline_of_its_own_lead_span() {
    let to236 = librepcb_package(
        "5dee62bd-8765-43c3-bd15-3cdaa2af69f7",
        "5dee62bd-8765-43c3-bd15-3cdaa2af69f7",
        include_bytes!("fixtures/librepcb-sot23-to236.lp"),
    );
    let mo178 = librepcb_package(
        "6e2a0f74-1a9c-4a98-a709-6be15e35e042",
        "SOT23-3P95_280X145L60X40",
        include_bytes!("fixtures/librepcb-sot23-mo178.lp"),
    );
    let mut e = engine(vec![
        Box::new(jlc(vec![order("C20526", "Maker", "MMBT3904", "SOT-23", None)])),
        Box::new(source("librepcb", terms("librepcb"), vec![mo178, to236])),
    ]);
    e.sync("jlcpcb").unwrap();
    e.sync("librepcb").unwrap();
    let id = part(&e, "Maker", "MMBT3904");
    let routes = e.routes(&id, ArtifactKind::Footprint);
    let (_, answer) = routes
        .iter()
        .find(|(r, _)| r.starts_with("import.librepcb.footprint"))
        .expect("a LibrePCB route");
    let h = answer.artifact().expect("a LibrePCB footprint");
    let fp: zs_ir::Footprint = serde_json::from_slice(&e.store.read_artifact(h).unwrap()).unwrap();
    assert_eq!(fp.name, "SOT23-3P95_230X110L50X40");
    // `SOT-23` alone could be the MO-178 outline as well: the part says so.
    let package = e.part(&id).unwrap().package.expect("a package");
    assert_eq!(package.label, "SOT-23-3");
    assert!(package.outline.is_some());
    assert!(
        package.assumed.is_some_and(|why| why.contains("MO-178")),
        "the assumption is visible"
    );
}

#[test]
fn passives_diodes_and_crystals_get_pins_by_convention_after_the_extraction() {
    let with = |code: &str, mpn: &str, package: &str, category: &str| {
        let mut r = order(code, "Maker", mpn, package, Some("ds1"));
        for f in &mut r.facts {
            if f.property == "category" {
                f.value = Value::text(category);
            }
        }
        r
    };
    let mut e = engine(vec![Box::new(jlc(vec![
        with("C1", "RC0603FR-0710KL", "0603", "Chip Resistor - Surface Mount"),
        with("C2", "1N4148W", "SOD-123", "Switching Diodes"),
        with("C3", "X322516MLB4SI", "SMD3225-4P", "Crystals"),
        with("C4", "LTST-C191KGKT", "0603", "LED Indication - Discrete"),
    ]))]);
    e.config.extractors = Arc::new(|| vec![Box::new(OrderingTable) as Box<dyn Extractor>]);
    e.sync("jlcpcb").unwrap();
    let ids: Vec<Id> = ["RC0603FR-0710KL", "1N4148W", "X322516MLB4SI", "LTST-C191KGKT"]
        .iter()
        .map(|m| part(&e, "Maker", m))
        .collect();
    for id in &ids {
        assert_eq!(e.need(id, ArtifactKind::PinTable).name(), "pending");
    }
    e.work(20);
    let mut pins = |id: &Id| -> Vec<(String, String)> {
        match e.need(id, ArtifactKind::PinTable) {
            Answer::Ready { artifact, route } => {
                assert!(route.starts_with("standard.pin_table"), "{route}");
                let rows: Vec<PinRow> =
                    serde_json::from_slice(&e.store.read_artifact(&artifact).unwrap()).unwrap();
                rows.into_iter().map(|r| (r.number, r.name)).collect()
            }
            other => panic!("{other:?}"),
        }
    };
    let s = |v: &[(&str, &str)]| -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    };
    assert_eq!(pins(&ids[0]), s(&[("1", "1"), ("2", "2")]));
    assert_eq!(pins(&ids[1]), s(&[("1", "K"), ("2", "A")]));
    assert_eq!(
        pins(&ids[2]),
        s(&[("1", "XTAL"), ("2", "GND"), ("3", "XTAL"), ("4", "GND")])
    );
    match e.need(&ids[3], ArtifactKind::PinTable) {
        Answer::Impossible { reasons } => {
            assert!(reasons.iter().any(|r| r.code == "no_convention"), "{reasons:?}")
        }
        other => panic!("an LED's polarity is not guessed: {other:?}"),
    }
}

/// Counts what is asked of the connection behind it.
struct Metered(Fake, Arc<AtomicUsize>);

impl zs_connect::Provider for Metered {
    fn descriptor(&self) -> zs_connect::Descriptor {
        self.0.descriptor()
    }
    fn list(&mut self, scope: &zs_connect::ListScope) -> zs_connect::Result<Vec<Record>> {
        self.1.fetch_add(1, Ordering::SeqCst);
        self.0.list(scope)
    }
    fn fetch(&mut self, key: &str) -> zs_connect::Result<Option<Record>> {
        self.1.fetch_add(1, Ordering::SeqCst);
        self.0.fetch(key)
    }
    fn offers(&mut self, key: &str) -> zs_connect::Result<Vec<zs_connect::record::Offer>> {
        self.1.fetch_add(1, Ordering::SeqCst);
        self.0.offers(key)
    }
    fn document(&mut self, locator: &str) -> zs_connect::Result<Vec<u8>> {
        self.1.fetch_add(1, Ordering::SeqCst);
        self.0.document(locator)
    }
}

const ASKED: [ArtifactKind; 5] = [
    ArtifactKind::PinTable,
    ArtifactKind::Symbol,
    ArtifactKind::Footprint,
    ArtifactKind::Body,
    ArtifactKind::Report,
];

/// Every answer about a part once nothing is queued any more.
fn settled(e: &mut Engine, id: &Id) -> Vec<Answer> {
    for _ in 0..5 {
        for k in ASKED {
            e.need(id, k);
        }
        e.work(20);
    }
    ASKED.into_iter().map(|k| e.need(id, k)).collect()
}

#[test]
fn deleting_the_cache_gives_the_same_answers_without_asking_a_source() {
    let calls = Arc::new(AtomicUsize::new(0));
    let fake = jlc(vec![order("C51118", DIODES, AP2112, "SOT-25-5", Some("ds1"))]);
    let mut e = engine(vec![Box::new(Metered(fake, calls.clone()))]);
    e.config.extractors = Arc::new(|| {
        vec![
            Box::new(Counting(Arc::new(AtomicUsize::new(0)))) as Box<dyn Extractor>,
            Box::new(OrderingTable),
        ]
    });
    e.sync("jlcpcb").unwrap();
    let id = part(&e, DIODES, AP2112);
    let before = settled(&mut e, &id);
    assert_eq!(before[0].name(), "ready", "{before:?}");
    let claims = |e: &Engine| -> Vec<(u64, String)> {
        e.view()
            .claims(&id)
            .iter()
            .map(|c| (c.id, c.value.to_string()))
            .collect()
    };
    let (asked, head, said) = (calls.load(Ordering::SeqCst), e.store.head(), claims(&e));

    e.store.clear_cache().unwrap();
    assert!(
        claims(&e).len() < said.len(),
        "extracted claims go with the cache"
    );
    assert_eq!(settled(&mut e, &id), before);
    assert_eq!(claims(&e), said);
    assert_eq!(calls.load(Ordering::SeqCst), asked, "documents are facts");
    assert_eq!(e.store.head(), head, "deriving again records nothing");
}

#[test]
fn a_new_extractor_that_reads_the_same_changes_nothing_after_it() {
    let mut e = engine(vec![Box::new(jlc(vec![order(
        "C51118",
        DIODES,
        AP2112,
        "SOT-25-5",
        Some("ds1"),
    )]))]);
    let read_by = |version| -> zs_engine::ExtractorFactory {
        Arc::new(move || {
            vec![Box::new(Versioned {
                version,
                package: None,
            }) as Box<dyn Extractor>]
        })
    };
    e.config.extractors = read_by(1);
    e.sync("jlcpcb").unwrap();
    let id = part(&e, DIODES, AP2112);
    let before = settled(&mut e, &id);
    let entries = |e: &Engine| -> Vec<String> {
        [
            ("generate.footprint", ArtifactKind::Footprint),
            ("generate.symbol", ArtifactKind::Symbol),
            ("extract.datasheet", ArtifactKind::PinTable),
        ]
        .into_iter()
        .flat_map(|(rule, kind)| {
            e.view()
                .derived(&id, kind)
                .into_iter()
                .filter(move |a| a.origin.starts_with(rule))
                .map(|a| format!("{} {}", a.origin, a.created))
        })
        .collect()
    };
    let made = entries(&e);
    assert_eq!(made.len(), 3, "{made:?}");
    e.config.extractors = read_by(2);
    let after = settled(&mut e, &id);
    assert_eq!(after[0].artifact(), before[0].artifact());
    assert_eq!(after[1..], before[1..]);
    let again = entries(&e);
    assert_eq!(
        made[..2],
        again[..2],
        "drawings of the same pins are not made again"
    );
    assert_ne!(made[2], again[2]);
}

#[test]
fn a_live_only_connection_is_not_synced() {
    let record = order("C51118", DIODES, AP2112, "SOT-25-5", None);
    let mut e = engine(vec![Box::new(source("digikey", terms("digikey"), vec![record]))]);
    let head = e.store.head();
    let refused = e.sync("digikey").unwrap_err();
    assert!(refused.contains("live offers only"), "{refused}");
    assert_eq!(e.store.head(), head);
}

#[test]
fn a_source_that_forbids_keeping_its_data_is_gone_at_every_exit() {
    let mut rec = order("C51118", DIODES, AP2112, "SOT-25-5", Some("ds1"));
    rec.files.push(FileRef {
        kind: ArtifactKind::SourceFile,
        name: "listing.json".into(),
        media_type: "application/json".into(),
        target: Target::Own,
        bytes: Some(b"{\"stock\":7}".to_vec()),
        locator: None,
        upstream: None,
    });
    let mut fake = jlc(vec![rec]);
    fake.offers.insert(
        "C51118".into(),
        vec![zs_connect::record::Offer::new("jlcpcb", "C51118", DIODES, AP2112)],
    );
    let mut e = engine(vec![Box::new(fake)]);
    e.sync("jlcpcb").unwrap();
    let id = part(&e, DIODES, AP2112);
    assert_eq!(e.offers(&id, true)[0].offers.len(), 1);
    assert_eq!(e.need(&id, ArtifactKind::Footprint).name(), "ready");
    let file = Hash::of(b"{\"stock\":7}");
    assert!(e.artifact_bytes(&file, &Audience::Anyone).is_ok());
    assert!(e.store.purge("jlcpcb").is_err(), "its terms still allow it");

    let mut live = terms("jlcpcb");
    live.licence.obligations.push(Obligation::NoStore);
    e.record_terms(live, "tester", "jlcpcb wants live display only")
        .unwrap();
    assert!(e.part(&id).unwrap().properties.is_empty());
    assert!(e.artifact_bytes(&file, &Audience::Anyone).is_err());
    assert_ne!(
        e.cached(&id, ArtifactKind::Footprint).map(|a| a.name()),
        Some("ready"),
        "the footprint rested on the package it named"
    );
    assert!(zs_supply::current(&e.store, "jlcpcb", "C51118").is_none());
    assert!(
        zs_supply::history(&e.store, "jlcpcb", "C51118")
            .unwrap()
            .is_empty()
    );
    let out = tempfile::tempdir().unwrap();
    let published = e.publish(out.path(), "x").unwrap();
    assert!(published.refused.iter().any(|(h, _)| *h == file));

    assert!(e.store.has_blob(&file));
    assert_eq!(e.store.purge("jlcpcb").unwrap(), 1);
    assert!(!e.store.has_blob(&file));
}

/// Three listings of one part: the last one links a Chinese sheet, the others two revisions in English.
#[test]
fn the_newest_english_datasheet_is_used_and_no_more_are_fetched_than_needed() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut e = engine(vec![]);
    e.config.document_facts = |pdf| {
        let fact = |value: &str| {
            Some(zs_extract::facts::DocumentFact {
                value: value.into(),
                page: 1,
                bbox: None,
                text: value.into(),
                confidence: 0.9,
            })
        };
        let text = String::from_utf8_lossy(pdf);
        let (_, said) = text.split_once(' ').unwrap();
        let (language, date) = said.split_once(' ').unwrap();
        Ok(zs_extract::facts::DocumentFacts {
            language: fact(language),
            revision: None,
            date: fact(date),
        })
    };
    let listed = |locators: &[&str]| {
        let mut fake = jlc(locators
            .iter()
            .enumerate()
            .map(|(n, l)| order(&format!("C{n}"), DIODES, AP2112, "SOT-25-5", Some(l)))
            .collect());
        for (locator, pdf) in [
            ("old", "%PDF en 2014-10"),
            ("new", "%PDF en 2019-06"),
            ("cn", "%PDF zh 2021-01"),
        ] {
            fake.documents.insert(locator.into(), pdf.into());
        }
        Box::new(Metered(fake, calls.clone())) as BoxedProvider
    };
    e.providers = vec![listed(&["old", "new", "cn"]).into()];
    e.sync("jlcpcb").unwrap();
    let id = part(&e, DIODES, AP2112);
    let document = |e: &mut Engine| {
        for _ in 0..4 {
            e.need(&id, ArtifactKind::Document);
            e.work(1);
        }
        let answer = e.need(&id, ArtifactKind::Document);
        e.store.read_artifact(answer.artifact().unwrap()).unwrap()
    };
    calls.store(0, Ordering::SeqCst);
    assert_eq!(document(&mut e), b"%PDF en 2019-06");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "the Chinese one, then an English one"
    );
    let facts = e.document_facts(&id).unwrap();
    assert_eq!(facts.date.unwrap().value, "2019-06");
}

#[test]
fn the_index_follows_facts_results_offers_and_merges() {
    let page = |e: &Engine, text: &str| {
        let q = zs_store::IndexQuery {
            text: text.into(),
            limit: 10,
            ..Default::default()
        };
        e.indexed(&q).unwrap()
    };
    let list = || {
        vec![
            order("C51118", DIODES, AP2112, "SOT-25-5", None),
            order("C2845288", "TECH PUBLIC", AP2112, "SOT-23-5", None),
        ]
    };
    let mut fake = jlc(list());
    let mut offer = zs_connect::record::Offer::new("jlcpcb", "C51118", DIODES, AP2112);
    offer.stock = 77;
    fake.offers.insert("C51118".into(), vec![offer]);
    let mut e = engine(vec![Box::new(fake)]);
    assert_eq!(page(&e, "").total, 0);
    e.sync("jlcpcb").unwrap();
    assert_eq!(page(&e, "ap2112").total, 2);
    assert_eq!(page(&e, "ap2112 diodes regulators").total, 1);
    let hit = |e: &Engine| page(e, "c51118").hits[0].clone();
    assert!(hit(&e)["footprint"].is_null());

    // A drawing that was made, an offer that was recorded.
    let a = part(&e, DIODES, AP2112);
    e.need(&a, ArtifactKind::Footprint);
    assert!(hit(&e)["footprint"].is_string());
    e.offers(&a, true);
    assert_eq!(hit(&e)["stock"], 77);

    let b = part(&e, "TECH PUBLIC", AP2112);
    e.resolve_candidate(&a, &b, "merge", "tester", "the same")
        .unwrap();
    let merged = page(&e, "ap2112");
    assert_eq!(merged.total, 1);
    assert_eq!(merged.hits[0]["orderables"].as_array().unwrap().len(), 2);
    e.unmerge(&b, "tester", "not the same").unwrap();
    assert_eq!(page(&e, "ap2112").total, 2);

    // Without the cache the index is filled again.
    e.store.clear_cache().unwrap();
    assert_eq!(page(&e, "ap2112").total, 2);
}

#[test]
fn a_change_feed_says_nothing_about_what_it_does_not_list() {
    let mut e = engine(vec![Box::new(jlc(vec![
        order("C1", DIODES, AP2112, "SOT-25-5", None),
        order("C2", "Acme", "X-1", "SOIC-8", None),
    ]))]);
    e.sync("jlcpcb").unwrap();
    e.providers[0] = connected(jlc(vec![order("C2", "Acme", "X-1", "TSSOP-8", None)]));
    let r = e.sync_changes("jlcpcb").unwrap();
    assert_eq!((r.changed, r.gone), (1, 0));
}

/// A source with one value for a part it knows by number.
fn stated(source: &str, number: &str, volts: f64) -> Record {
    Record {
        key: format!("{source}-{number}"),
        entity: EntityKind::Part,
        label: number.into(),
        keys: vec![mpn_key(DIODES, number)],
        parent: None,
        facts: vec![
            Fact::own("mpn", Value::text(number)),
            Fact::own("manufacturer", Value::text(DIODES)),
            Fact::own("package_text", Value::text("SOT-23-5")),
            Fact::own("output_voltage.nominal", Value::qty(volts, Unit::Volt)),
        ],
        files: vec![],
        links: vec![],
    }
}

fn library(id: &str, records: Vec<Record>) -> BoxedProvider {
    Box::new(source(id, custom_terms(id, LicenceClass::Attribution), records))
}

fn parts_of(e: &Engine) -> Vec<(Id, Vec<Key>)> {
    let sorted = |i: &Identity| {
        let mut keys = i.keys.clone();
        keys.sort();
        (i.id.clone(), keys)
    };
    e.store
        .identities(EntityKind::Part)
        .iter()
        .map(|i| sorted(i))
        .collect()
}

fn property(e: &Engine, id: &Id, name: &str) -> zs_engine::view::PropertyView {
    let part = e.part(id).unwrap();
    part.properties.into_iter().find(|p| p.property == name).unwrap()
}

/// Two homes know one source in common, `shared`, and one of their own each. They disagree about the
/// AP7361C: `left` says 3.3 V, `right` 1.8 V.
#[test]
fn homes_merged_both_ways_are_the_same_and_keep_their_conflicts() {
    const VOUT: &str = "output_voltage.nominal";
    let shared = || library("shared", vec![stated("shared", AP2112, 3.3)]);
    let mut a = engine(vec![
        shared(),
        library(
            "left",
            vec![stated("left", "AP7361C-33", 3.3), stated("left", "ONLY-A", 5.0)],
        ),
    ]);
    let mut b = engine(vec![
        shared(),
        library(
            "right",
            vec![stated("right", "AP7361C-33", 1.8), stated("right", "ONLY-B", 5.0)],
        ),
    ]);
    for (e, own) in [(&mut a, "left"), (&mut b, "right")] {
        e.sync("shared").unwrap();
        e.sync(own).unwrap();
        // What a review adds to a key later does not separate the two.
        assert_eq!(e.store.identities(EntityKind::Part).len(), 3);
    }
    let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let path = |i: usize| dirs[i].path().to_str().unwrap().to_owned();
    a.publish(dirs[0].path(), "1").unwrap();
    b.publish(dirs[1].path(), "1").unwrap();
    let into_a = a.pull(&path(1), &[]).unwrap();
    let into_b = b.pull(&path(0), &[]).unwrap();
    assert_eq!(
        (into_a.identities, into_b.identities),
        (1, 1),
        "{into_a:?} {into_b:?}"
    );
    assert_eq!(parts_of(&a), parts_of(&b));
    assert_eq!(parts_of(&a).len(), 4, "no part twice");
    assert!(a.candidates().iter().all(|(_, _, c)| c.advice != "merge"));

    for e in [&a, &b] {
        // The value both have from one source is one claim, and nobody confirmed it.
        let common = property(e, &part(e, DIODES, AP2112), VOUT);
        assert_eq!(common.claims.len(), 1);
        assert_eq!(common.reduced.confirmations, ["shared"]);
        let disputed = part(e, DIODES, "AP7361C-33");
        assert!(
            e.conflicts()
                .iter()
                .any(|c| c.subject == disputed && c.property == VOUT)
        );
        assert_eq!(property(e, &disputed, VOUT).claims.len(), 2);
    }

    // Nothing new: nothing is read, nothing is written but the activity.
    let head = a.store.head();
    let again = a.pull(&path(1), &[]).unwrap();
    assert_eq!((again.shards, again.claims), (0, 0));
    assert_eq!(a.store.head(), head + 1);
    // A copy that went around comes back as what it was.
    b.publish(dirs[1].path(), "2").unwrap();
    let back = a.pull(&path(1), &[]).unwrap();
    assert_eq!(
        (back.identities, back.claims, back.withdrawn),
        (0, 0, 0),
        "{back:?}"
    );
    assert!(a.pull(&path(0), &[]).unwrap_err().contains("this home"));
}

#[test]
fn a_shard_changes_with_its_manufacturer_only_and_withdraws_what_it_takes_back() {
    let other = |volts| Record {
        keys: vec![mpn_key("Acme", "X-1")],
        ..stated("lib", "X-1", volts)
    };
    let mut a = engine(vec![library("lib", vec![stated("lib", AP2112, 3.3), other(5.0)])]);
    a.sync("lib").unwrap();
    let id = part(&a, DIODES, AP2112);
    a.need(&id, ArtifactKind::Footprint);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_str().unwrap().to_owned();
    let shards = |r: &zs_engine::view::PublishReport| -> std::collections::BTreeMap<String, Hash> {
        r.shards
            .iter()
            .map(|s| (s.name.clone(), s.manifest.clone()))
            .collect()
    };
    let first = shards(&a.publish(dir.path(), "1").unwrap());
    assert!(
        first.contains_key("diodes") && first.contains_key("acme"),
        "{first:?}"
    );
    let facts = |maker: &str| std::fs::read(dir.path().join(format!("shards/{maker}/facts.jsonl"))).unwrap();
    let before = facts("diodes");
    // Made again without the cache, the shard is the same to the byte.
    a.store.clear_cache().unwrap();
    a.need(&id, ArtifactKind::Footprint);
    assert_eq!(shards(&a.publish(dir.path(), "2").unwrap()), first);

    let mut b = engine(vec![library("lib", vec![])]);
    assert!(b.pull(&path, &["Nobody".into()]).is_err());
    b.pull(&path, &[DIODES.into()]).unwrap();
    assert_eq!(
        b.store.identities(EntityKind::Part).len(),
        1,
        "only the maker asked for"
    );
    b.pull(&path, &[]).unwrap();
    let acme = part(&b, "Acme", "X-1");
    assert_eq!(property(&b, &acme, "output_voltage.nominal").display, "5 V");
    assert_eq!(
        b.need(&id, ArtifactKind::Footprint).name(),
        "ready",
        "drawn from what was pulled"
    );

    a.providers[0] = library("lib", vec![stated("lib", AP2112, 3.3), other(1.8)]).into();
    a.sync("lib").unwrap();
    let second = shards(&a.publish(dir.path(), "3").unwrap());
    assert_eq!((&second["diodes"], facts("diodes")), (&first["diodes"], before));
    assert_ne!(second["acme"], first["acme"]);
    let r = b.pull(&path, &[]).unwrap();
    assert_eq!((r.shards, r.claims, r.withdrawn), (1, 1, 1), "{r:?}");
    assert_eq!(property(&b, &acme, "output_voltage.nominal").display, "1.8 V");

    let damaged = dir.path().join("shards/acme/facts.jsonl");
    std::fs::write(damaged, "{}").unwrap();
    let mut c = engine(vec![]);
    assert!(
        c.pull(&path, &["Acme".into()])
            .unwrap_err()
            .contains("not what the manifest names")
    );
}

#[test]
fn reviewers_of_two_homes_can_disagree() {
    const VOUT: &str = "output_voltage.nominal";
    let mut homes: Vec<Engine> = (0..2)
        .map(|_| engine(vec![library("lib", vec![stated("lib", AP2112, 3.0)])]))
        .collect();
    let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    for (i, volts) in [3.3, 1.8].into_iter().enumerate() {
        let e = &mut homes[i];
        e.sync("lib").unwrap();
        let subject = part(e, DIODES, AP2112);
        e.review(ReviewDecision {
            subject,
            property: VOUT.into(),
            action: "correct".into(),
            claim: None,
            value: Some(Value::qty(volts, Unit::Volt)),
            author: "someone".into(),
            reason: "read the datasheet".into(),
        })
        .unwrap();
        e.publish(dirs[i].path(), "1").unwrap();
    }
    let [a, b] = &mut homes[..] else { unreachable!() };
    let path = |i: usize| dirs[i].path().to_str().unwrap().to_owned();
    a.pull(&path(1), &[]).unwrap();
    let id = part(a, DIODES, AP2112);
    assert_eq!(property(a, &id, VOUT).claims.len(), 3);
    assert!(
        a.conflicts().iter().any(|c| c.property == VOUT),
        "neither overrules the other"
    );
    assert_eq!(
        property(a, &id, VOUT).display,
        "3.3 V",
        "the one made here is shown"
    );
    // And back: the first home's own review is not a second opinion.
    b.pull(&path(0), &[]).unwrap();
    b.publish(dirs[1].path(), "2").unwrap();
    assert_eq!(a.pull(&path(1), &[]).unwrap().claims, 0);
}

#[test]
fn a_sync_indexes_what_it_changed_and_searches_meanwhile_do_not_wait() {
    let find = |e: &Engine| {
        let q = zs_store::IndexQuery {
            text: "ap2112".into(),
            limit: 10,
            ..Default::default()
        };
        let page = e.indexed(&q).unwrap();
        (page.total, page.behind > 0)
    };
    let mut e = engine(vec![Box::new(jlc(vec![order(
        "C51118", DIODES, AP2112, "SOT-25-5", None,
    )]))]);
    e.sync("jlcpcb").unwrap();
    let stale = e.store.cache().stale().unwrap();
    assert_eq!((stale.head, stale.announced), (e.store.head(), false));
    assert!(stale.subjects.is_empty(), "nothing is left for a search");

    // Another process is in the middle of a sync: the page is the old one and says so.
    e.store.cache().indexing(true).unwrap();
    let clone = zs_store::Event::IdentityCreated {
        identity: Identity {
            id: Id(String::new()),
            kind: EntityKind::Part,
            label: AP2112.into(),
            keys: vec![mpn_key("TECH PUBLIC", AP2112)],
            status: IdentityStatus::Active,
            parents: vec![],
        },
    };
    e.store.append(vec![clone]).unwrap();
    assert_eq!(find(&e), (1, true));
    e.store.cache().indexing(false).unwrap();
    assert_eq!(find(&e), (2, false));
}
