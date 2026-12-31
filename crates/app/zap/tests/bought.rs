// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! What is bought, on `examples/sensor-node`: its lock has second sources for the regulator (TECH PUBLIC instead of
//! Diodes Incorporated, under one number) and the USB connector (`USB4105-GF-A-120` instead of `USB4105-GF-A`). Every
//! output names them, and `zap supply fetch` keeps the offers of all that is chosen.

use crate::common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use common::{Run, zap};
use zap_solvers::solver::PinFile;
use zap_solvers::supply::{LockedPart, Snapshot};

const OFFERS: &str = "supply/jlcpcb/2026-12-16.json";

fn done(dir: &Path, args: &[&str]) -> Run {
    let run = zap(dir, &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>());
    assert_eq!(run.code, 0, "{args:?}: {}{}", run.out, run.err);
    run
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The one line of `text` with `word`.
fn line<'a>(text: &'a str, word: &str) -> &'a str {
    let mut found = text.lines().filter(|l| l.contains(word));
    let line = found.next().unwrap_or_else(|| panic!("no `{word}` in {text}"));
    assert_eq!(found.next(), None, "{word}");
    line
}

/// The row of the JSON list `rows` for the order number `sku`.
fn row<'a>(rows: &'a serde_json::Value, sku: &str) -> &'a serde_json::Value {
    let of = |r: &&serde_json::Value| r["sku"] == sku || r["supply"]["sku"] == sku;
    rows.as_array().unwrap().iter().find(of).unwrap()
}

#[test]
fn every_output_names_the_part_that_is_bought() {
    let dir = common::copy("examples/sensor-node", "bought");
    let context = ["--context", "Proto"];
    let outputs = ["export", "--fab", "--step", "--idx", "--idf", "--typst"];
    done(&dir, &[&outputs[..], &context].concat());

    let mut lists = 0;
    let mut open = vec![dir.join("out")];
    while let Some(at) = open.pop() {
        for entry in fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
                continue;
            }
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if !name.ends_with("bom.csv") {
                continue;
            }
            let text = read(path);
            if !text.contains("C5184243") {
                continue;
            }
            lists += 1;
            let (usb, ldo) = (line(&text, "C5184243"), line(&text, "C23380830"));
            if text.starts_with("Comment,") {
                assert!(usb.starts_with("\"USB4105-GF-A-120\","), "{name}: {usb}");
                continue;
            }
            assert!(usb.contains("\"GCT\",\"USB4105-GF-A-120\""), "{name}: {usb}");
            assert!(
                ldo.contains("\"TECH PUBLIC\",\"AP2112K-3.3TRG1\""),
                "{name}: {ldo}"
            );
            assert!(
                ldo.ends_with("\"Diodes Incorporated AP2112K-3.3TRG1\""),
                "{name}: {ldo}"
            );
            let alternates = usb.rsplit('"').nth(1).unwrap();
            let alternates: Vec<&str> = alternates.split("; ").collect();
            assert!(alternates.contains(&"GCT USB4105-GF-A"), "{name}: {usb}");
            assert!(!alternates.contains(&"GCT USB4105-GF-A-120"), "{name}: {usb}");
        }
    }
    assert!(
        lists >= 2,
        "the list of the board and that of the stage, not {lists}"
    );

    let json: serde_json::Value =
        serde_json::from_str(&read(dir.join("out/Proto/fab/sensor-node-bom.json"))).unwrap();
    assert_eq!(row(&json["lines"], "C23380830")["manufacturer"], "TECH PUBLIC");
    assert_eq!(row(&json["lines"], "C5184243")["mpn"], "USB4105-GF-A-120");

    let step = read(dir.join("out/Proto/sensor-node.step"));
    assert!(step.contains("PRODUCT('USB4105-GF-A-120'"));
    assert!(!step.contains("PRODUCT('USB4105-GF-A'"));

    let asked = done(&dir, &[&["q", "bom", "--json"][..], &context].concat()).out;
    let answer: serde_json::Value = serde_json::from_str(&asked).unwrap();
    let bom = answer["result"]["items"].clone();
    assert_eq!(row(&bom, "C23380830")["manufacturer"], "TECH PUBLIC");
    assert_eq!(row(&bom, "C5184243")["mpn"], "USB4105-GF-A-120");

    let part = done(&dir, &[&["parts", "ldo"][..], &context].concat()).out;
    assert!(part.contains("bought as  TECH PUBLIC AP2112K-3.3TRG1"), "{part}");
}

/// The order numbers that the contexts of the project have chosen at JLCPCB's public library.
fn chosen(dir: &Path) -> BTreeSet<String> {
    let file = PinFile::from_text(&read(dir.join("zap.lock/select/Main.toml"))).unwrap();
    let mut out = BTreeSet::new();
    for claim in file.claims() {
        let pins = claim.read::<LockedPart>().unwrap();
        let offers = pins.results().filter_map(|(_, part)| part.offer.as_ref());
        out.extend(offers.filter(|o| o.layer == "jlcpcb").map(|o| o.sku.clone()));
    }
    out
}

fn fetch(dir: &Path, offers: &Snapshot, more: &[&str]) -> (Run, Snapshot) {
    let source = dir.join("answers.json");
    fs::write(&source, offers.to_json()).unwrap();
    let source = format!("snapshot:{}", source.display());
    let args = ["supply", "fetch", "--source", &source, "--date", "2026-12-28"];
    let run = done(dir, &[&args[..], more].concat());
    let written = Snapshot::from_json(&read(dir.join("supply/jlcpcb/2026-12-28.json"))).unwrap();
    (run, written)
}

/// Asked from one context and without candidates, the parts that any context has chosen still keep their numbers.
#[test]
fn a_fetch_asks_for_what_every_context_has_chosen() {
    let dir = common::copy("examples/sensor-node", "fetch-chosen");
    let offers = Snapshot::from_json(&read(dir.join(OFFERS))).unwrap();
    let (run, written) = fetch(&dir, &offers, &["--context", "Proto", "--candidates", "0"]);
    assert!(!run.err.contains("warning"), "{}", run.err);
    let there: BTreeSet<String> = written.parts.values().flatten().map(|o| o.sku.clone()).collect();
    let chosen = chosen(&dir);
    assert!(chosen.len() > 15, "{chosen:?}");
    let lost: Vec<&String> = chosen.difference(&there).collect();
    assert!(lost.is_empty(), "{lost:?}");
}

#[test]
fn a_fetch_tells_what_lost_its_offer_and_what_replaces_it() {
    let dir = common::copy("examples/sensor-node", "fetch-lost");
    let mut offers = Snapshot::from_json(&read(dir.join(OFFERS))).unwrap();
    // The pull-ups are sold no longer, and there are few of the resistors at the connector.
    offers.parts.get_mut("0402WGF4701T*").unwrap().clear();
    for offer in offers.parts.get_mut("0402WGF5101T*").unwrap() {
        offer.stock = 3;
    }
    let (run, _) = fetch(&dir, &offers, &[]);
    let gone = line(&run.err, "0402WGF4701TCE");
    assert!(gone.contains("r_scl r_sda"), "{gone}");
    assert!(
        gone.contains("has no offer any more (it was JLCPCB C25900)"),
        "{gone}"
    );
    assert!(gone.contains("would replace it (JLCPCB C"), "{gone}");
    assert!(gone.contains("Proto") && gone.contains("UsbOnly"), "{gone}");
    let short = line(&run.err, "0402WGF5101TCE");
    assert!(
        short.contains("has only 3 pieces left at JLCPCB C25905"),
        "{short}"
    );

    // The command it names does what it says.
    let (_, command) = gone.split_once("`zap ").unwrap();
    let args: Vec<&str> = command.trim_end_matches('`').split(' ').collect();
    let run = done(&dir, &args);
    assert!(!run.err.contains("0402WGF4701TCE has"), "{}", run.err);
    assert!(run.err.contains("r_sda: "), "{}", run.err);
}
