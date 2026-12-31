//! How the store behaves with very many parts (`docs/parts/10-architecture.typ`, "Measured with a million parts").
//!
//!   scale fill <home> <parts> [first]          synthetic parts, numbered from `first`
//!   //!   scale create <home> <postgres-url>         empty tables, to be filled from the SQLite onesscale index <home> [postgres-url]          builds the search index
//!   scale ask <home> <parts> [postgres-url]
//!   scale sync <home> <parts> [postgres-url]
//!
//! The data is made up: 500 makers, 60 categories, 10 packages, 10 claims for a part and its order code.

use std::path::Path;
use std::time::Instant;
use zs_connect::providers::fake::Fake;
use zs_connect::record::Parent;
use zs_connect::{Fact, Record, Target};
use zs_engine::{Engine, Seeds};
use zs_model::*;
use zs_store::{ChangeSet, Event, IndexQuery, Store};

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

const CATEGORIES: [&str; 12] = [
    "Voltage Regulators - Linear",
    "Chip Resistor - Surface Mount",
    "Multilayer Ceramic Capacitors",
    "MOSFETs",
    "Switching Diodes",
    "Operational Amplifier",
    "Microcontrollers",
    "Inductors",
    "Crystals",
    "Logic Buffers",
    "Bipolar Transistors",
    "Connectors",
];
const PACKAGES: [&str; 10] = [
    "SOT-23-5", "SOIC-8", "0402", "0603", "TSSOP-16", "SOT-23", "LQFP-48", "QFN-32", "SOD-123", "SOT-89",
];

fn number(n: u64) -> String {
    // Scattered, so that neighbours in the store are not neighbours in the alphabet.
    let x = n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let letter = |i: u32| char::from(b'A' + ((x >> (8 * i)) % 26) as u8);
    let tail = (x >> 40) % 90 + 10;
    format!("{}{}{}{n:07}-{tail}", letter(1), letter(2), letter(3))
}

fn maker(n: u64) -> String {
    format!("Maker {}", n * 7 % 500)
}

fn category(n: u64) -> String {
    format!("{} {}", CATEGORIES[(n % 12) as usize], n / 12 % 5)
}

fn part_key(n: u64) -> Key {
    zs_identity::mpn_key(&maker(n), &number(n))
}

fn terms() -> TermsRecord {
    TermsRecord {
        id: "synthetic".into(),
        connection: "synthetic".into(),
        version: 1,
        url: String::new(),
        fetched: None,
        text_hash: None,
        licence: Licence {
            spdx: None,
            class: LicenceClass::Open,
            obligations: vec![],
        },
        verified: true,
        note: String::new(),
    }
}

/// A part as its distributor lists it; `revision` is what changes between two syncs.
fn record(n: u64, revision: i64) -> Record {
    let volt = |property: &str, v: u64| Fact::parent(property, Value::qty(v as f64, Unit::Volt));
    let code = format!("C{n}");
    let text = format!("{} mA {} V {} rev {revision}", n % 900 + 100, n % 30, category(n));
    Record {
        key: code.clone(),
        entity: EntityKind::Orderable,
        label: code.clone(),
        keys: vec![Key::new("lcsc", code)],
        parent: Some(Parent {
            entity: EntityKind::Part,
            keys: vec![part_key(n)],
            label: number(n),
        }),
        facts: vec![
            Fact::own("library", Value::text("extended")),
            Fact::own("stock", Value::Int { value: 100 }),
            Fact::parent("mpn", Value::text(number(n))),
            Fact::parent("manufacturer", Value::text(maker(n))),
            Fact::parent("package_text", Value::text(PACKAGES[(n / 7 % 10) as usize])),
            Fact::parent("category", Value::text(category(n))),
            Fact::parent("description", Value::text(text)),
            volt("supply_voltage.abs_max", n % 40),
            volt("output_voltage.nominal", n % 12),
            volt("rated_voltage.nominal", n % 50),
        ],
        files: vec![],
        links: vec![],
    }
}

/// What a sync of the record writes, without the lookups a sync makes on the way.
fn events(n: u64, out: &mut Vec<(Time, Event)>) {
    let now = zs_model::now();
    let r = record(n, 1);
    let part = Id::of_key(EntityKind::Part, &part_key(n));
    let own = Id::mint(EntityKind::Orderable, &r.keys);
    let identity = |kind, label: String, keys: Vec<Key>, parents| Event::IdentityCreated {
        identity: Identity {
            id: Id(String::new()),
            kind,
            label,
            keys,
            status: IdentityStatus::Active,
            parents,
        },
    };
    out.push((
        now,
        identity(EntityKind::Part, number(n), vec![part_key(n)], vec![]),
    ));
    out.push((
        now,
        identity(
            EntityKind::Orderable,
            r.label.clone(),
            r.keys.clone(),
            vec![part.clone()],
        ),
    ));
    for (i, f) in r.facts.iter().enumerate() {
        let of_part = matches!(f.target, Target::Parent);
        let claim = Claim {
            // Given and not assigned, so stores filled in pieces fit together.
            id: n * 10 + i as u64 + 1,
            subject: if of_part { part.clone() } else { own.clone() },
            property: f.property.clone(),
            value: f.value.clone(),
            source: SourceRef {
                connection: "synthetic".into(),
                record: r.key.clone(),
            },
            upstream: None,
            route: Route::Import,
            evidence: vec![],
            confidence: 0.7,
            conditions: vec![],
            valid_from: None,
            recorded: now,
            change_set: 1,
            terms: terms().reference(),
            scope: Scope::Public,
            rule: None,
        };
        out.push((now, Event::ClaimAdded { claim }));
    }
    let value = serde_json::json!({ "fingerprint": r.fingerprint(), "id": own });
    out.push((
        now,
        Event::State {
            ns: "sync.synthetic".into(),
            key: r.key,
            value,
        },
    ));
}

fn fill(home: &Path, parts: u64, first: u64) -> Outcome<()> {
    let store = Store::open_scratch(home)?;
    let start = Instant::now();
    if first == 0 {
        let change_set = ChangeSet {
            id: 1,
            author: "scale".into(),
            reason: "synthetic".into(),
            time: zs_model::now(),
        };
        store.append(vec![
            Event::ChangeSet(change_set),
            Event::TermsRecorded { terms: terms() },
        ])?;
    }
    let mut n = first;
    while n < first + parts {
        let end = (n + 5000).min(first + parts);
        let mut batch = Vec::new();
        (n..end).for_each(|n| events(n, &mut batch));
        store.append_at(batch)?;
        n = end;
    }
    println!("fill: {parts} parts in {:.1} s", start.elapsed().as_secs_f64());
    Ok(())
}

fn open(home: &Path, url: Option<&str>, records: Vec<Record>) -> Outcome<Engine> {
    let store = match url {
        Some(url) => Store::open_shared(home, url, "zs")?,
        None => Store::open(home)?,
    };
    let mut source = Fake::new("synthetic", terms());
    source.records = records;
    let mut e = Engine::with_providers(store, vec![Box::new(source)])?;
    // With a scope of its own the connection is not asked about every part the store knows.
    e.config.seeds = Seeds::parse("[connections.synthetic]\nper_keyword = 1\nkeywords = [\"all\"]\n")?;
    Ok(e)
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// Median and worst of ten runs, each on a fresh engine that remembers nothing.
fn time(name: &str, mut run: impl FnMut(u64) -> Outcome<(f64, String)>) -> Outcome<()> {
    let mut took = Vec::new();
    let mut last = String::new();
    for i in 0..10 {
        let (ms, what) = run(i)?;
        took.push(ms);
        last = what;
    }
    took.sort_by(f64::total_cmp);
    println!(
        "{name:<28} median {:>8.1} ms  worst {:>8.1} ms  {last}",
        took[5], took[9]
    );
    Ok(())
}

fn ask(home: &Path, parts: u64, url: Option<&str>) -> Outcome<()> {
    let any = |i: u64| (i * 7919 + 13) * 104_729 % parts;
    time("open", |_| {
        let start = Instant::now();
        let e = open(home, url, vec![])?;
        Ok((ms(start), format!("head {}", e.store.head())))
    })?;
    time("show", |i| {
        let e = open(home, url, vec![])?;
        let id = Id::of_key(EntityKind::Part, &part_key(any(i)));
        let start = Instant::now();
        let part = e.part(&id).ok_or("no such part")?;
        Ok((ms(start), format!("{} properties", part.properties.len())))
    })?;
    let words = |text: String| IndexQuery {
        text,
        limit: 20,
        ..IndexQuery::default()
    };
    type Query<'a> = Box<dyn Fn(u64) -> IndexQuery + 'a>;
    let queries: Vec<(&str, Query)> = vec![
        ("exact number", Box::new(|i| words(number(any(i))))),
        ("order code", Box::new(|i| words(format!("C{}", any(i))))),
        (
            "piece of a number",
            Box::new(|i| words(number(any(i))[2..8].into())),
        ),
        (
            "words, package, in stock",
            Box::new(|i| IndexQuery {
                package: Some("SOT-23-5".into()),
                in_stock: true,
                ..words(format!("voltage regulators {} v", i % 30))
            }),
        ),
        ("one broad word", Box::new(|_| words("resistor".into()))),
        (
            "maker filter only",
            Box::new(|i| IndexQuery {
                maker: Some(maker(any(i))),
                ..words(String::new())
            }),
        ),
        ("no query at all", Box::new(|_| words(String::new()))),
    ];
    for (name, query) in queries {
        time(name, |i| {
            let e = open(home, url, vec![])?;
            let q = query(i);
            let start = Instant::now();
            let page = e.indexed(&q)?;
            Ok((ms(start), format!("{} found", page.total)))
        })?;
    }
    Ok(())
}

fn sync(home: &Path, parts: u64, url: Option<&str>) -> Outcome<()> {
    // Another number each time, so that every record has changed.
    let revision = zs_model::now().timestamp();
    let records = (0..1000).map(|i| record(i * (parts / 1000), revision)).collect();
    let mut e = open(home, url, records)?;
    let start = Instant::now();
    let report = e.sync_changes("synthetic")?;
    println!(
        "sync of {} changed records: {:.0} ms, {} claims, {} errors",
        report.changed,
        ms(start),
        report.claims_written,
        report.errors.len()
    );
    let start = Instant::now();
    let page = e.indexed(&IndexQuery {
        text: number(0),
        limit: 5,
        ..IndexQuery::default()
    })?;
    println!("first search after it: {:.0} ms, {} found", ms(start), page.total);
    Ok(())
}

fn main() -> Outcome<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    let home = Path::new(arg(1).ok_or("a home is needed")?);
    let parts = || -> Outcome<u64> { Ok(arg(2).ok_or("how many parts?")?.parse()?) };
    match arg(0) {
        Some("fill") => fill(home, parts()?, arg(3).unwrap_or("0").parse()?),
        Some("index") => {
            let e = open(home, arg(2), vec![])?;
            let start = Instant::now();
            let page = e.indexed(&IndexQuery::default())?;
            let secs = start.elapsed().as_secs_f64();
            println!("index: {} parts in {secs:.1} s", page.total);
            Ok(())
        }
        Some("ask") => ask(home, parts()?, arg(3)),
        Some("sync") => sync(home, parts()?, arg(3)),
        Some("create") => {
            Store::open_shared(home, arg(2).ok_or("which database?")?, "zs")?;
            Ok(())
        }
        _ => Err("fill, create, index, ask or sync".into()),
    }
}
