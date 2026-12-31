//! What the surfaces ask of the engine beyond a part itself: offers, alternates, cards, lists, libraries and
//! uploads. Fake connections and a fake extractor, no network.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use zs_connect::providers::{fake::Fake, terms};
use zs_connect::record::{Offer, Parent};
use zs_connect::{Descriptor, Fact, ListScope, PriceBreak, Provider, Record};
use zs_derive::Answer;
use zs_engine::view::{OfferState, SearchQuery};
use zs_engine::{BoxedProvider, Engine, live_offers};
use zs_extract::confidence::{Judged, PINS};
use zs_extract::{Extracted, Extraction, Extractor, Hint, PageText, PinRow};
use zs_identity::mpn_key;
use zs_model::*;
use zs_store::{Reads, Store};
use zs_supply::fx::RateTable;
use zs_terms::Audience;

const LDO: &str = "Voltage Regulators - Linear, Low Drop Out (LDO) Regulators";

fn record(sku: &str, maker: &str, mpn: &str, package: &str, facts: Vec<Fact>) -> Record {
    let mut all = vec![
        Fact::own("library", Value::text("extended")),
        Fact::parent("mpn", Value::text(mpn)),
        Fact::parent("manufacturer", Value::text(maker)),
        Fact::parent("package_text", Value::text(package)),
        Fact::parent("category", Value::text(LDO)),
    ];
    all.extend(facts);
    Record {
        key: sku.into(),
        entity: EntityKind::Orderable,
        label: sku.into(),
        keys: vec![Key::new("lcsc", sku)],
        parent: Some(Parent {
            entity: EntityKind::Part,
            keys: vec![mpn_key(maker, mpn)],
            label: mpn.into(),
        }),
        facts: all,
        files: vec![],
        links: vec![],
    }
}

fn current(ampere: f64) -> Vec<Fact> {
    vec![
        Fact::parent("output_voltage.nominal", Value::qty(3.3, Unit::Volt)),
        Fact::parent("output_current.recommended", Value::qty(ampere, Unit::Ampere)),
    ]
}

fn offer(connection: &str, sku: &str, maker: &str, mpn: &str, currency: &str) -> Offer {
    let mut o = Offer::new(connection, sku, maker, mpn);
    o.stock = 1000;
    o.moq = 1;
    o.order_multiple = Some(5);
    o.url = Some("https://shop.example/x".into());
    o.currency = currency.into();
    o.price_breaks = vec![PriceBreak {
        quantity: 1,
        unit_price: 0.5,
    }];
    o
}

/// The pins of an LDO and the package a datasheet names.
struct Sheet;

impl Extractor for Sheet {
    fn name(&self) -> &str {
        "sheet"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extract(&self, _: &PageText, _: &Hint) -> Result<Extraction, String> {
        let pins = ["VIN", "GND", "EN", "NC", "VOUT"];
        Ok(Extraction {
            judged: [(PINS.to_owned(), Judged::certain())].into(),
            values: vec![Extracted {
                property: "package".into(),
                value: Value::text("SOT-23-5"),
                conditions: vec![],
                page: 1,
                bbox: None,
                text: "SOT-23-5".into(),
                confidence: 0.95,
            }],
            pins: pins
                .iter()
                .enumerate()
                .map(|(i, name)| PinRow {
                    number: (i + 1).to_string(),
                    name: (*name).into(),
                    pin_type: None,
                    description: String::new(),
                    page: 3,
                    bbox: None,
                })
                .collect(),
            ordering: vec![],
        })
    }
}

fn engine(providers: Vec<BoxedProvider>) -> Engine {
    let mut e = Engine::with_providers(Store::memory(), providers).unwrap();
    e.config.pages = |_| {
        Ok(PageText {
            ocr: vec![],
            pages: vec![],
        })
    };
    e.config.document_facts = |_| Ok(Default::default());
    e.config.extractors = Arc::new(|| vec![Box::new(Sheet) as Box<dyn Extractor>]);
    e
}

fn shop(records: Vec<Record>) -> Fake {
    let mut f = Fake::new("jlcpcb", terms("jlcpcb"));
    f.records = records;
    f
}

fn part(e: &Engine, maker: &str, mpn: &str) -> Id {
    e.store.lookup(&mpn_key(maker, mpn)).expect("part synced")
}

/// Never answers until the test is over.
struct Hangs(Fake, Receiver<()>);

// The receiver is only used behind the lock of the connection.
struct Locked(std::sync::Mutex<Hangs>, Descriptor);

impl Provider for Locked {
    fn descriptor(&self) -> Descriptor {
        self.1.clone()
    }
    fn list(&mut self, scope: &ListScope) -> zs_connect::Result<Vec<Record>> {
        self.0.lock().unwrap().0.list(scope)
    }
    fn offers(&mut self, _: &str) -> zs_connect::Result<Vec<Offer>> {
        let _ = self.0.lock().unwrap().1.recv();
        Ok(vec![])
    }
}

#[test]
fn a_silent_distributor_says_so_and_holds_up_no_other() {
    let (_release, wait) = channel();
    let mut slow = Fake::new("slow", terms("jlcpcb"));
    slow.records = vec![record("S1", "Acme", "X-1", "SOT-23-5", vec![])];
    let slow_is = slow.descriptor();
    let slow = Locked(std::sync::Mutex::new(Hangs(slow, wait)), slow_is);
    let mut quick = shop(vec![record("C1", "Acme", "X-1", "SOT-23-5", vec![])]);
    quick
        .offers
        .insert("C1".into(), vec![offer("jlcpcb", "C1", "Acme", "X-1", "USD")]);
    let mut e = engine(vec![Box::new(quick), Box::new(slow)]);
    e.config.offer_timeout = Duration::from_secs(1);
    e.sync("jlcpcb").unwrap();
    e.sync("slow").unwrap();
    let answers = e.offers(&part(&e, "Acme", "X-1"), false);
    let of = |c: &str| answers.iter().find(|a| a.connection == c).unwrap();
    assert_eq!(of("jlcpcb").state, OfferState::Answered);
    let o = &of("jlcpcb").offers[0];
    assert_eq!(o.order_multiple, Some(5));
    assert_eq!(o.url.as_deref(), Some("https://shop.example/x"));
    assert_eq!(of("slow").state, OfferState::TimedOut);
    assert!(of("slow").offers.is_empty() && of("slow").reason.is_some());
}

#[test]
fn offers_under_a_users_key_are_shown_to_that_user_and_kept_nowhere() {
    let mut e = engine(vec![Box::new(shop(vec![record(
        "C1",
        "Acme",
        "X-1",
        "SOT-23-5",
        vec![],
    )]))]);
    e.sync("jlcpcb").unwrap();
    let question = e.live_question(&part(&e, "Acme", "X-1"));
    let account = || -> Vec<BoxedProvider> {
        let mut t = terms("digikey");
        t.connection = "digikey".into();
        let mut f = Fake::new("digikey", t);
        f.offers.insert(
            "D1".into(),
            vec![
                offer("digikey", "D1", "Acme", "X-1", "EUR"),
                offer("digikey", "D2", "Other Maker", "X-1", "EUR"),
            ],
        );
        vec![Box::new(f)]
    };
    let head = e.store.head();
    let wait = Duration::from_secs(5);
    let mine = live_offers(&question, account(), &Audience::Tenant("7".into()), wait);
    assert_eq!(mine[0].state, OfferState::Answered);
    let skus: Vec<&str> = mine[0].offers.iter().map(|o| o.sku.as_str()).collect();
    assert_eq!(skus, ["D1"], "another maker's X-1 is another part");
    assert_eq!(e.store.head(), head);
    let guest = live_offers(&question, account(), &Audience::Anyone, wait);
    assert!(guest[0].offers.is_empty() && guest[0].reason.is_some());
}

#[test]
fn a_better_regulator_is_an_alternate_and_a_weaker_one_is_rejected() {
    let mut e = engine(vec![Box::new(shop(vec![
        record("C1", "Acme", "X-1", "SOT-23-5", current(0.6)),
        record("C2", "Bolt", "Y-1", "SOT-23-5", current(1.0)),
        record("C3", "Cord", "Z-1", "SOT-23-5", current(0.1)),
    ]))]);
    e.sync("jlcpcb").unwrap();
    let found = e.alternates(&part(&e, "Acme", "X-1")).unwrap();
    let names = |v: &[zs_engine::view::AlternateView]| -> Vec<String> {
        v.iter().map(|a| a.part.mpn.clone()).collect()
    };
    assert_eq!(names(&found.alternates), ["Y-1"]);
    assert_eq!(names(&found.rejected), ["Z-1"]);
    assert_eq!((found.compared, found.of), (2, 2));
}

#[test]
fn a_page_counts_all_matches_and_offers_values_to_narrow_them() {
    let mut e = engine(vec![Box::new(shop(vec![
        record("C1", "Acme", "X-1", "SOT-23-5", vec![]),
        record("C2", "Acme", "X-2", "SOT-23-5", vec![]),
        record("C3", "Bolt", "X-3", "SOIC-8", vec![]),
    ]))]);
    e.sync("jlcpcb").unwrap();
    let ask = |q: SearchQuery| e.search_page(&q).unwrap();
    let page = ask(SearchQuery {
        limit: 1,
        ..Default::default()
    });
    assert_eq!((page.hits.len(), page.total), (1, 3));
    assert_eq!(page.facets["maker"][0], ("Acme".to_owned(), 2));
    let other_name = ask(SearchQuery {
        package: Some("SOP-8".into()),
        ..Default::default()
    });
    assert_eq!(other_name.hits[0].mpn, "X-3");
}

#[test]
fn a_list_is_matched_priced_and_converted() {
    let mut source = shop(vec![
        record("C1", "Acme", "X-100", "SOT-23-5", vec![]),
        record("C2", "Bolt", "Y-200", "SOT-23-5", vec![]),
    ]);
    source
        .offers
        .insert("C1".into(), vec![offer("jlcpcb", "C1", "Acme", "X-100", "EUR")]);
    source
        .offers
        .insert("C2".into(), vec![offer("jlcpcb", "C2", "Bolt", "Y-200", "USD")]);
    let mut e = engine(vec![Box::new(source)]);
    e.config.rates = Some(Arc::new(|| {
        Ok(RateTable {
            source: "bank".into(),
            date: "2026-12-24".parse().unwrap(),
            per_euro: [("USD".to_owned(), 2.0)].into(),
        })
    }));
    e.sync("jlcpcb").unwrap();
    let text = "Reference,Quantity,MPN,Manufacturer\nU1,1,X-100,Acme\nU2,1,Y-200,Bolt\nU3,1,NOPE-9,\n";
    let list = e.price_list(text, &Default::default(), 10, "USD").unwrap();
    // Ten of each: 10 × 0.50 EUR at 2 USD, and 10 × 0.50 USD.
    assert!((list.priced.best.total - 15.0).abs() < 1e-9, "{list:?}");
    assert_eq!(list.rate_date.as_deref(), Some("2026-12-24"));
    assert_eq!(list.priced.lines[2].matched, zs_bom::Match::None);
    e.config.rates = Some(Arc::new(|| Err("asked twice on one day".into())));
    assert!(e.rates().is_some(), "the table of the day is kept");
}

#[test]
fn an_upload_draws_for_its_owner_and_for_nobody_else() {
    let mut e = engine(vec![Box::new(shop(vec![record(
        "C1",
        "Acme",
        "X-1",
        "FOOBAR",
        vec![],
    )]))]);
    e.sync("jlcpcb").unwrap();
    let id = part(&e, "Acme", "X-1");
    let before = e.need(&id, ArtifactKind::Symbol);
    assert!(matches!(before, Answer::Impossible { .. }));
    let reading = e.upload_question(&id).read(b"%PDF-1.7 mine");
    let up = e.add_document(&id, b"%PDF-1.7 mine", &reading, "7").unwrap();
    assert_eq!((up.pins, up.symbol, up.footprint), (5, true, true));

    let owner = Audience::Tenant("7".into());
    let mine = e.bundle(&id, &owner).unwrap();
    assert_eq!((mine.symbols.len(), mine.footprints.len()), (1, 1));
    assert_eq!(e.part_for(&id, &owner).unwrap().pins.len(), 5);
    assert!(e.artifact_bytes(&up.document, &owner).is_ok());
    assert!(!e.emit(&id, "kicad", &owner).unwrap().files.is_empty());

    for other in [Audience::Anyone, Audience::Tenant("8".into())] {
        let theirs = e.bundle(&id, &other).unwrap();
        assert!(theirs.symbols.is_empty() && theirs.footprints.is_empty());
        let view = e.part_for(&id, &other).unwrap();
        assert!(view.pins.is_empty() && view.artifacts.is_empty());
        assert!(e.artifact_bytes(&up.document, &other).is_err());
        assert!(e.artifact_for(&up.document, &other).is_none());
    }
    assert_eq!(e.need(&id, ArtifactKind::Symbol), before);
    let hits = e.search(&SearchQuery::default());
    assert!(hits.iter().all(|h| h.symbol.is_none()));

    // The same file from somebody else is theirs as well.
    let theirs = e.add_document(&id, b"%PDF-1.7 mine", &reading, "8").unwrap();
    assert!(
        e.artifact_bytes(&theirs.document, &Audience::Tenant("8".into()))
            .is_ok()
    );
    assert!(e.artifact_bytes(&up.document, &owner).is_ok());
}

#[test]
fn a_card_states_what_an_open_package_leaves_unchecked() {
    let mut e = engine(vec![Box::new(shop(vec![
        record("C1", "Acme", "X-1", "SOT-23-5", vec![]),
        record("C2", "Acme", "X-2", "TO-220", vec![]),
    ]))]);
    e.sync("jlcpcb").unwrap();
    let known = part(&e, "Acme", "X-1");
    for kind in [ArtifactKind::Footprint, ArtifactKind::Body] {
        e.need(&known, kind);
    }
    let card = e.quality_card(&known);
    let pads = card.item("pads.package").unwrap();
    assert!(pads.detail.contains("lead span"), "{pads:?}");
    assert_eq!(card.failures().count(), 0, "{card:?}");
    let named = e.quality_card(&part(&e, "Acme", "X-2"));
    let pads = named.item("pads.package").unwrap();
    assert!(pads.detail.contains("known by name"), "{pads:?}");
}

#[test]
fn a_library_holds_all_parts_and_says_what_stayed_out() {
    let mut e = engine(vec![Box::new(shop(vec![
        record("C1", "Acme", "X-1", "SOT-23-5", vec![]),
        record("C2", "Acme", "X-2", "FOOBAR", vec![]),
    ]))]);
    e.sync("jlcpcb").unwrap();
    let ids = [part(&e, "Acme", "X-1"), part(&e, "Acme", "X-2")];
    let lib = e.emit_library(&ids, "kicad", &Audience::Anyone).unwrap();
    assert_eq!(lib.parts.len(), 2);
    assert!(lib.files.iter().any(|(path, _)| path == "NOTICES.txt"));
    assert!(
        lib.left_out
            .iter()
            .any(|(id, l)| *id == ids[1] && l.element == "footprint")
    );
}
