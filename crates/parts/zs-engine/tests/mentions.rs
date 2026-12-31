//! Numbers a datasheet names: when they stay mentions, and what makes parts of them.

use std::sync::Arc;
use zs_connect::packages::text_parent;
use zs_connect::providers::{fake::Fake, terms};
use zs_connect::record::{Offer, Parent};
use zs_connect::{Fact, FileRef, Link, Record, Target};
use zs_derive::Answer;
use zs_engine::view::*;
use zs_engine::{BoxedProvider, Engine};
use zs_extract::facts::{DocumentFact, DocumentFacts};
use zs_extract::{Extraction, Extractor, Hint, Line, OrderRow, Page, PageText};
use zs_identity::mpn_key;
use zs_model::*;
use zs_store::{Reads, Store};

const DIODES: &str = "Diodes Incorporated";
const AP2112: &str = "AP2112K-3.3TRG1";
const SIBLING: &str = "AP2112K-1.8TRG1";
/// Its datasheet names the sibling too.
const OTHER: &str = "AP7361C-33E-13";

/// A fake PDF is its text. `ROW <number> <package>` lines are its ordering table, `FACT <name> <value>`
/// lines its imprint.
fn pages(pdf: &[u8]) -> Result<PageText, String> {
    let line = |text: &str| Line {
        text: text.to_owned(),
        bbox: [0.0; 4],
        words: vec![],
    };
    let text = String::from_utf8_lossy(pdf);
    Ok(PageText {
        ocr: vec![],
        pages: vec![Page {
            number: 7,
            width: 612.0,
            height: 792.0,
            lines: text.lines().map(line).collect(),
        }],
    })
}

fn facts(pdf: &[u8]) -> Result<DocumentFacts, String> {
    let text = String::from_utf8_lossy(pdf).into_owned();
    let fact = |name: &str| {
        let value = text
            .lines()
            .find_map(|l| l.strip_prefix("FACT ")?.strip_prefix(name))?;
        Some(DocumentFact {
            value: value.trim().to_owned(),
            page: 1,
            bbox: None,
            text: String::new(),
            confidence: 1.0,
        })
    };
    Ok(DocumentFacts {
        language: fact("language"),
        revision: fact("revision"),
        date: fact("date"),
    })
}

struct Table;

impl Extractor for Table {
    fn name(&self) -> &str {
        "table"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extract(&self, doc: &PageText, _: &Hint) -> Result<Extraction, String> {
        let row = |l: &Line| {
            let mut words = l.text.strip_prefix("ROW ")?.split(' ');
            Some(OrderRow {
                mpn: words.next()?.to_owned(),
                package: words.next().unwrap_or_default().to_owned(),
                page: 7,
                bbox: Some([1.0, 2.0, 3.0, 4.0]),
                text: l.text.clone(),
            })
        };
        Ok(Extraction {
            ordering: doc.pages[0].lines.iter().filter_map(row).collect(),
            ..Extraction::default()
        })
    }
}

/// A datasheet with prose of its own, long enough to be compared.
fn datasheet(topic: &str, facts: &[&str], rows: &[&str]) -> Vec<u8> {
    let mut lines = vec!["%PDF-1.7".to_owned()];
    lines.extend((0..100).map(|n| format!("{topic}{n}")));
    lines.extend(facts.iter().map(|f| format!("FACT {f}")));
    lines.extend(rows.iter().map(|r| format!("ROW {r}")));
    lines.join("\n").into_bytes()
}

fn order(code: &str, maker: &str, number: &str) -> Record {
    let package = text_parent("SOT-23-5").unwrap();
    Record {
        key: code.into(),
        entity: EntityKind::Orderable,
        label: code.into(),
        keys: vec![Key::new("lcsc", code)],
        parent: Some(Parent {
            entity: EntityKind::Part,
            keys: vec![mpn_key(maker, number)],
            label: number.into(),
        }),
        facts: vec![
            Fact::parent("mpn", Value::text(number)),
            Fact::parent("manufacturer", Value::text(maker)),
            Fact::parent("package_text", Value::text("SOT-23-5")),
        ],
        files: vec![FileRef {
            kind: ArtifactKind::Document,
            name: format!("{code}.pdf"),
            media_type: "application/pdf".into(),
            target: Target::Parent,
            bytes: None,
            locator: Some(format!("{code}.pdf")),
            upstream: Some("manufacturer:diodes".into()),
        }],
        links: vec![Link {
            relation: "package".into(),
            entity: package.entity,
            keys: package.keys,
            label: package.label,
        }],
    }
}

fn symbol(name: &str, upstream: Option<&str>) -> Record {
    let mut named = Fact::own("names_part", Value::text(name));
    named.upstream = upstream.map(str::to_owned);
    Record {
        key: format!("Regulator_Linear:{name}"),
        entity: EntityKind::Symbol,
        label: format!("Regulator_Linear:{name}"),
        keys: vec![Key::new("kicad.symbol", format!("Regulator_Linear:{name}"))],
        parent: None,
        facts: vec![
            named,
            Fact::own("datasheet_url", Value::text("https://www.diodes.com/ap2112.pdf")),
        ],
        files: vec![],
        links: vec![],
    }
}

/// The symbol as a library draws it that links another datasheet, or none.
fn symbol_linking(name: &str, url: Option<&str>) -> Record {
    let mut record = symbol(name, None);
    record.facts.pop();
    record
        .facts
        .extend(url.map(|u| Fact::own("datasheet_url", Value::text(u))));
    record
}
fn library(records: Vec<Record>) -> BoxedProvider {
    let mut f = Fake::new("kicad", terms("kicad"));
    f.records = records;
    Box::new(f)
}

/// An engine over a distributor with one part per datasheet, all of them read.
fn world(datasheets: Vec<(&str, Vec<u8>)>, others: Vec<BoxedProvider>) -> Engine {
    let mut jlc = Fake::new("jlcpcb", terms("jlcpcb"));
    for (n, (number, pdf)) in datasheets.into_iter().enumerate() {
        let code = format!("C{}", n + 1);
        jlc.records.push(order(&code, DIODES, number));
        jlc.documents.insert(format!("{code}.pdf"), pdf);
    }
    let mut providers: Vec<BoxedProvider> = vec![Box::new(jlc)];
    providers.extend(others);
    let mut e = Engine::with_providers(Store::memory(), providers).unwrap();
    e.config.pages = pages;
    e.config.document_facts = facts;
    e.config.extractors = Arc::new(|| vec![Box::new(Table) as Box<dyn Extractor>]);
    let connections: Vec<String> = e.sources().into_iter().map(|s| s.id).collect();
    for c in connections {
        e.sync(&c).unwrap();
    }
    read(&mut e);
    e
}

fn read(e: &mut Engine) {
    e.need_all(&[ArtifactKind::PinTable], true, |_, _, _| {});
}

fn one(rows: &[&str]) -> Vec<(&'static str, Vec<u8>)> {
    vec![(AP2112, datasheet("ldo", &[], rows))]
}

fn part(e: &Engine, number: &str) -> Option<Id> {
    e.store.lookup(&mpn_key(DIODES, number))
}

fn mention(e: &Engine, number: &str) -> MentionView {
    let mut found = e.find_mentions(number);
    assert_eq!(found.len(), 1, "{number}: {found:?}");
    found.remove(0)
}

fn promotion(e: &Engine, number: &str) -> PromotionView {
    let id = part(e, number).unwrap_or_else(|| panic!("{number} is no part"));
    e.part(&id).unwrap().promotion.expect("a promotion")
}

fn decide(e: &mut Engine, id: &Id, action: &str) -> Result<u64, String> {
    e.review(ReviewDecision {
        subject: id.clone(),
        property: "mention".into(),
        action: action.into(),
        claim: None,
        value: None,
        author: "ada".into(),
        reason: "asked the maker".into(),
    })
}

#[test]
fn no_identity_rests_on_the_table_of_one_datasheet() {
    let rows = ["AP2112K-3.3TRG1 SOT-25", "AP2112K-1.8TRG1 SOT-25"];
    let mut e = world(one(&rows), vec![]);
    let own = part(&e, AP2112).unwrap();
    let parts = e.store.identities(EntityKind::Part);
    assert_eq!(parts.len(), 1, "{parts:?}");

    let m = mention(&e, SIBLING);
    assert_eq!(m.verdict, Verdict::Plausible);
    assert_eq!(m.package.as_deref(), Some("SOT-25"));
    let [named] = m.named_by.as_slice() else {
        panic!("{:?}", m.named_by)
    };
    assert_eq!((named.page, &named.part), (Some(7), &own));
    assert_eq!(named.document, Hash::of(&one(&rows)[0].1), "the PDF itself");
    assert!(m.answer().contains("on page 7, not confirmed"), "{}", m.answer());
    assert!(e.find_mentions(AP2112).is_empty(), "a part is no mention");
    assert!(e.part(&m.id).is_none() && e.store.claims(&m.id).is_empty());

    // Apart in every list and count.
    let q = SearchQuery {
        text: "ap2112k".into(),
        ..Default::default()
    };
    assert_eq!(e.search(&q).len(), 1);
    assert_eq!(e.search_mentions(&q), vec![m.clone()]);
    assert_eq!(e.stats().mentions.plausible, 1);
    assert_eq!(e.report_coverage().parts, 1);
    assert_eq!(e.report_coverage().mentions.plausible, 1);
    let asked = e.need_all(&[ArtifactKind::Footprint], false, |_, _, _| {});
    assert_eq!((asked.parts, asked.mentions), (1, 1));
    let queued = e.review_queue();
    let item = queued.iter().find(|i| i.property == "mention").unwrap();
    assert_eq!((&item.subject, item.label.as_str()), (&m.id, SIBLING));
    assert!(item.anchor_page.is_some());

    // It is derived: gone with the cache, back with the extraction, and never a fact.
    let head = e.store.head();
    e.store.clear_cache().unwrap();
    assert!(e.find_mentions(SIBLING).is_empty());
    read(&mut e);
    assert_eq!(mention(&e, SIBLING), m);
    assert_eq!(e.store.head(), head);
}

#[test]
fn a_symbol_with_exactly_the_number_confirms_it_whichever_came_first() {
    let rows = ["AP2112K-1.8TRG1 SOT-25", "AP2112K-2.5TRG1 SOT-25"];
    // The symbol of the series names no single number.
    let symbols = || vec![symbol(SIBLING, None), symbol("AP2112K-2.5", None)];
    let before = world(one(&rows), vec![library(symbols())]);
    let mut after = world(one(&rows), vec![library(vec![])]);
    assert!(part(&after, SIBLING).is_none());
    after.providers[1] = library(symbols()).into();
    after.sync("kicad").unwrap();
    for e in [&before, &after] {
        let p = promotion(e, SIBLING);
        assert_eq!((p.by, p.lost), (PromotedBy::Library, None));
        assert!(p.evidence.contains("Regulator_Linear:AP2112K-1.8TRG1"));
        assert_eq!(e.stats().promoted, vec![("library".to_owned(), 1)]);
        let id = part(e, SIBLING).unwrap();
        assert_eq!(e.part(&id).unwrap().symbols.len(), 1, "linked as well");
        mention(e, "AP2112K-2.5TRG1");
    }
    assert_eq!(part(&before, SIBLING), part(&after, SIBLING));

    // The part outlives its evidence, and says so.
    after.providers[1] = library(vec![]).into();
    after.sync("kicad").unwrap();
    let lost = promotion(&after, SIBLING).lost.expect("the symbol is gone");
    assert!(lost.contains("kicad no longer has"), "{lost}");
}

#[test]
fn a_symbol_drawn_from_the_same_datasheet_is_no_second_root() {
    let maker = Some("manufacturer:diodes");
    let e = world(
        one(&["AP2112K-1.8TRG1 SOT-25"]),
        vec![library(vec![symbol(SIBLING, maker)])],
    );
    assert!(part(&e, SIBLING).is_none());
    mention(&e, SIBLING);
}

#[test]
fn a_symbol_confirms_the_number_of_its_own_maker_only() {
    let rows = ["AP2112K-1.8TRG1 SOT-25"];
    let with = |url: Option<&str>| {
        let e = world(one(&rows), vec![library(vec![symbol_linking(SIBLING, url)])]);
        assert!(part(&e, SIBLING).is_none(), "{url:?} confirmed the number");
        let reason = e
            .review_queue()
            .into_iter()
            .find(|i| i.property == "mention")
            .map(|i| i.reason)
            .unwrap();
        (mention(&e, SIBLING).supported_by, reason)
    };
    let (support, _) = with(Some("https://www.onsemi.com/ap2112.pdf"));
    assert_eq!(support, None, "another maker's part of the same number");
    for url in [None, Some("https://www.farnell.com/ap2112.pdf")] {
        let (support, reason) = with(url);
        assert!(support.unwrap().contains("Regulator_Linear:AP2112K-1.8TRG1"));
        assert!(
            reason.ends_with("a library names this number, the maker is unknown"),
            "{reason}"
        );
    }
}
#[test]
fn another_datasheet_confirms_a_number_unless_it_is_the_same_one_again() {
    let row = &["AP2112K-1.8TRG1 SOT-25"];
    let first = datasheet("ldo", &["revision 3", "date 2020", "language en"], row);
    let with = |other: Vec<u8>| world(vec![(AP2112, first.clone()), (OTHER, other)], vec![]);

    let e = with(datasheet("cmos", &["revision 1", "language en"], row));
    let p = promotion(&e, SIBLING);
    assert_eq!((p.by, p.lost), (PromotedBy::Document, None));
    assert!(p.evidence.contains(AP2112) && p.evidence.contains(OTHER));

    let mut reprint = b"%PDF-1.7\nProvided by a distributor\n".to_vec();
    reprint.extend(datasheet("ldo", &["revision 4", "date 2023"], row));
    for (what, copy) in [
        ("the same file", first.clone()),
        ("a reprint", reprint),
        (
            "the same revision",
            datasheet("cmos", &["revision 3", "date 2020", "language en"], row),
        ),
        ("a translation", datasheet("wendler", &["language zh"], row)),
        (
            "a scan without text",
            b"%PDF-1.7\nROW AP2112K-1.8TRG1 SOT-25".to_vec(),
        ),
    ] {
        let e = with(copy);
        assert!(part(&e, SIBLING).is_none(), "{what} confirmed the number");
        mention(&e, SIBLING);
    }
}

#[test]
fn a_part_whose_second_datasheet_drops_the_number_stays_and_says_why() {
    let row = &["AP2112K-1.8TRG1 SOT-25"];
    let sheets = vec![
        (AP2112, datasheet("ldo", &[], row)),
        (OTHER, datasheet("cmos", &[], row)),
    ];
    let mut e = world(sheets, vec![]);
    assert_eq!(promotion(&e, SIBLING).lost, None);
    e.config.extractors = Arc::new(Vec::new);
    e.store.clear_cache().unwrap();
    assert_eq!(promotion(&e, SIBLING).lost, None, "not read is not dropped");
    read(&mut e);
    let lost = promotion(&e, SIBLING).lost.expect("no table names it");
    assert!(lost.contains("no longer names it"), "{lost}");
}

fn offer(connection: &str, sku: &str, maker: &str) -> Offer {
    let mut o = Offer::new(connection, sku, maker, SIBLING);
    o.stock = 10;
    o
}

/// A distributor with this offer, its catalogue record if it has a catalogue, and these terms.
fn distributor(id: &str, by: TermsRecord, offers: Vec<Offer>, records: Vec<Record>) -> BoxedProvider {
    let mut f = Fake::new(id, by);
    for o in offers {
        f.offers.insert(o.sku.clone(), vec![o]);
    }
    f.records = records;
    Box::new(f)
}

#[test]
fn a_distributor_confirms_a_number_with_its_record_or_an_offer() {
    let rows = &["AP2112K-1.8TRG1 SOT-25"];
    let ask = |d: BoxedProvider| {
        let mut e = world(one(rows), vec![]);
        // Added after the sync: its listing alone would have confirmed the number.
        e.providers.push(d.into());
        let id = mention(&e, SIBLING).id;
        let found = e.look_up(&id).unwrap();
        (e, id, found)
    };
    let open = || TermsRecord {
        id: "acme".into(),
        connection: "acme".into(),
        ..terms("jlcpcb")
    };
    let answer = |l: &LookUp| l.asked.last().unwrap().answer.clone();

    let record = order("A1", DIODES, SIBLING);
    let d = distributor("acme", open(), vec![offer("acme", "A1", DIODES)], vec![record]);
    let (e, id, found) = ask(d);
    assert_eq!(answer(&found), AskedAnswer::Listed { sku: "A1".into() });
    assert_eq!(found.part, Some(id.clone()), "the part has the id of the mention");
    assert_eq!(promotion(&e, SIBLING).by, PromotedBy::Distributor);
    assert_eq!(e.part(&id).unwrap().orderables.len(), 1);

    let d = distributor("acme", open(), vec![offer("acme", "A1", DIODES)], vec![]);
    let (e, id, found) = ask(d);
    assert_eq!(found.part, Some(id));
    assert_eq!(promotion(&e, SIBLING).by, PromotedBy::Offer);

    let d = distributor("acme", open(), vec![offer("acme", "A2", "Clone Semi")], vec![]);
    let (e, _, found) = ask(d);
    let manufacturers = vec!["Clone Semi".to_owned()];
    assert_eq!(answer(&found), AskedAnswer::OtherManufacturer { manufacturers });
    assert!(found.part.is_none() && part(&e, SIBLING).is_none());

    let mut live = open();
    live.licence.obligations.push(Obligation::NoStore);
    let d = distributor("acme", live, vec![offer("acme", "A1", DIODES)], vec![]);
    let (e, _, found) = ask(d);
    assert_eq!(answer(&found), AskedAnswer::LiveOnly { sku: "A1".into() });
    assert!(part(&e, SIBLING).is_none(), "nothing is recorded of it");
}

#[test]
fn a_reviewer_confirms_or_rejects_a_number() {
    let mut e = world(one(&["AP2112M-3.3TRG1 SOIC-14"]), vec![]);
    let number = "AP2112M-3.3TRG1";
    let id = mention(&e, number).id;

    decide(&mut e, &id, "reject").unwrap();
    let m = mention(&e, number);
    let by = "ada".to_owned();
    let reason = "asked the maker".to_owned();
    assert_eq!(m.verdict, Verdict::Rejected { by, reason });
    let all = SearchQuery::default();
    assert!(e.search_mentions(&all).is_empty(), "no answer to a search");
    e.providers.push(library(vec![symbol(number, None)]).into());
    e.sync("kicad").unwrap();
    assert!(part(&e, number).is_none(), "a library does not overrule a person");

    assert!(decide(&mut e, &id, "correct").is_err());
    decide(&mut e, &id, "accept").unwrap();
    let p = promotion(&e, number);
    assert_eq!((p.by, p.author.as_str()), (PromotedBy::Review, "ada"));
    assert_eq!(part(&e, number), Some(id.clone()));
    assert!(e.find_mentions(number).is_empty());
    assert!(decide(&mut e, &id, "accept").is_err(), "a part already");
    assert_ne!(
        e.part(&id).unwrap().verification,
        "verified",
        "no value was reviewed"
    );

    // The table says which package, and that is enough for a footprint.
    assert_eq!(e.part(&id).unwrap().package.unwrap().label, "SOIC-14");
    match e.need(&id, ArtifactKind::Footprint) {
        Answer::Ready { route, .. } => assert!(route.starts_with("generate."), "{route}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_row_that_names_no_part_never_gets_past_the_verdict() {
    let junk = ["AP2112", "TO-92", "1-Kbit", "DS39632E/D", "SOT-23-5"];
    let first = datasheet("ldo", &[], &junk);
    let second = datasheet("cmos", &[], &junk);
    let symbols = junk.iter().map(|n| symbol(n, None)).collect();
    let mut e = world(vec![(AP2112, first), (OTHER, second)], vec![library(symbols)]);
    e.sync("kicad").unwrap();
    let parts = e.store.identities(EntityKind::Part);
    assert_eq!(parts.len(), 2, "{parts:?}");
    for number in junk {
        let m = mention(&e, number);
        assert!(matches!(m.verdict, Verdict::NotAPart { .. }), "{number}: {m:?}");
        assert!(decide(&mut e, &m.id, "accept").is_err(), "{number}");
    }
    assert!(e.search_mentions(&SearchQuery::default()).is_empty());
    assert!(!e.review_queue().iter().any(|i| i.property == "mention"));
    assert_eq!(e.stats().mentions.not_a_part, junk.len());
}
