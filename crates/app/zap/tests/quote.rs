// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! `zap quote` on `examples/sensor-node`: what the design gives for its board and parts lies within our ranges around
//! the quotes that JLCPCB and PCBWay gave for it (`research/quotes`, not public: `tools/data.py`).

use crate::common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use common::{Run, zap};
use serde_json::Value;
use zap_solvers::quote::{Quote, QuoteLine, quotes};
use zap_solvers::solver::PinFile;

const QUOTE: &str = "zap.lock/quote/Main.toml";
const BOARDS: [u64; 3] = [5, 50, 500];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if !path.is_dir() {
            fs::copy(&path, &target).unwrap();
        } else if path.file_name().unwrap() != "out" {
            copy(&path, &target);
        }
    }
}

/// A copy of the example without its quotes.
fn sensor_node(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy(&root().join("examples/sensor-node"), &dir);
    let _ = fs::remove_file(dir.join(QUOTE));
    dir
}

fn run(dir: &Path, args: &[&str]) -> Run {
    zap(dir, &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>())
}

fn done(dir: &Path, args: &[&str]) -> Run {
    let run = run(dir, args);
    assert_eq!(run.code, 0, "{args:?}: {}{}", run.out, run.err);
    run
}

/// The quotes pinned for `context`.
fn pinned(dir: &Path, context: &str) -> Vec<Quote> {
    let file = PinFile::from_text(&fs::read_to_string(dir.join(QUOTE)).unwrap()).unwrap();
    let claim = file
        .claims()
        .iter()
        .find(|c| c.used_by.contains(context))
        .unwrap();
    let pins = claim.read::<QuoteLine>().unwrap();
    quotes(pins.results().map(|(_, line)| line))
}

/// The real quote for `boards` in `file` of those that `is_node` accepts.
fn real(file: &str, boards: u64, is_node: impl Fn(&Value) -> bool) -> f64 {
    let text = fs::read_to_string(root().join("research/quotes/2026-12-25").join(file)).unwrap();
    let all: Value = serde_json::from_str(&text).unwrap();
    let found = all["quotes"].as_array().unwrap().iter();
    let mut found = found.filter(|q| q["quantity"] == boards && is_node(q));
    found.next().unwrap()["total_usd"].as_f64().unwrap()
}

fn is_board(q: &Value) -> bool {
    q["layers"] == 2 && q["size_mm"][0] == 64.2 && !q["finish"].as_str().unwrap().contains("ENIG")
}

fn is_assembly(q: &Value) -> bool {
    q["unique_parts"] == 23 && q["smd_parts"] == 33 && q["bga_qfp_parts"] == 1 && q["tht_parts"] == 0
}

fn assert_holds(quote: &Quote, stage: &str, usd: f64) {
    // What is bought and sent is no part of the provider's own price.
    let own = quote
        .lines
        .iter()
        .filter(|l| l.stage == stage && l.source.contains("://"));
    let own: Vec<_> = own.filter(|l| !l.item.contains(" to ")).collect();
    assert!(own.iter().all(|l| l.missing.is_none()), "{own:?}");
    let ours: zap_solvers::quote::Range = own.iter().filter_map(|l| l.price).sum();
    assert!(
        ours.contains(usd),
        "{} boards, {stage}: {usd} is not in {ours}",
        quote.boards
    );
}

#[test]
#[ignore = "needs quotes that are not public: tools/data.py pull"]
fn our_ranges_hold_the_real_quotes_of_the_sensor_node() {
    let dir = sensor_node("quotes-real");
    done(&dir, &["lock", "--context", "AllPcbway"]);
    let args = [
        "quote",
        "--context",
        "BoardsJlcpcb",
        "--context",
        "BoardsPcbway",
        "--context",
        "AllPcbway",
    ];
    let said = done(&dir, &args).out;
    assert!(said.contains("Totals, USD"), "{said}");
    let (jlcpcb, pcbway, all) = (
        pinned(&dir, "BoardsJlcpcb"),
        pinned(&dir, "BoardsPcbway"),
        pinned(&dir, "AllPcbway"),
    );
    // What was entered on PCBWay's page is what the design has.
    let used = |item: &str| all[1].lines.iter().find(|l| l.item == item).map(|l| l.qty);
    assert_eq!(
        [
            "unique parts",
            "SMD parts",
            "fine-pitch parts",
            "through-hole parts"
        ]
        .map(used),
        [Some(23), Some(33), Some(1), None]
    );
    for (i, boards) in BOARDS.into_iter().enumerate() {
        assert_eq!(
            (jlcpcb[i].boards, pcbway[i].boards, all[i].boards),
            (boards, boards, boards)
        );
        assert_holds(&jlcpcb[i], "fab", real("jlcpcb-pcb.json", boards, is_board));
        assert_holds(&pcbway[i], "fab", real("pcbway-pcb.json", boards, is_board));
        assert_holds(&all[i], "fab", real("pcbway-pcb.json", boards, is_board));
        assert_holds(&all[i], "smt", real("pcbway-assembly.json", boards, is_assembly));
    }
}

#[test]
fn a_quote_is_pinned_reused_and_stale_after_a_change_of_the_board() {
    let dir = sensor_node("quotes-stale");
    let first = done(&dir, &["quote", "--context", "Proto"]).out;
    assert!(first.contains(&format!("wrote {QUOTE}")), "{first}");
    let before = fs::read_to_string(dir.join(QUOTE)).unwrap();
    let again = done(&dir, &["quote", "--context", "Proto"]).out;
    assert!(!again.contains("wrote"), "{again}");
    let quotes = pinned(&dir, "Proto");
    assert_eq!(quotes.iter().map(|q| q.boards).collect::<Vec<_>>(), [10, 30]);
    let stages: BTreeSet<&str> = quotes[0].stages().into_iter().collect();
    assert_eq!(stages, BTreeSet::from(["fab", "hand", "smt"]));
    // One question more pins nothing.
    let seven = done(&dir, &["quote", "--context", "Proto", "--quantity", "7"]).out;
    assert!(seven.contains("7 boards") && !seven.contains("wrote"), "{seven}");
    assert_eq!(fs::read_to_string(dir.join(QUOTE)).unwrap(), before);

    let board = dir.join("src/main.pcb.zap");
    let text = fs::read_to_string(&board).unwrap();
    fs::write(&board, text.replace("margin: 1mm", "margin: 3mm")).unwrap();
    let checked = run(&dir, &["check", "--context", "Proto"]);
    let said = format!("{}{}", checked.out, checked.err);
    assert!(
        said.contains("the quote of `Main` is for another board"),
        "{said}"
    );
    let answer = done(&dir, &["q", "quote", "--json"]).out;
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert!(answer.to_string().contains(r#""state":"stale""#), "{answer}");
}

/// The panel translates what a quote says by [`zap_protocol::phrases`]: nothing in one may be missing there.
#[test]
fn every_text_of_a_quote_is_a_phrase() {
    let dir = common::copy("examples/sensor-node", "quote-phrases");
    let mut left = std::collections::BTreeSet::new();
    let mut seen = 0;
    for context in [
        "Proto",
        "Pilot",
        "UsbOnly",
        "BoardsJlcpcb",
        "BoardsPcbway",
        "AllPcbway",
    ] {
        let args = ["q", "quote", "--context", context, "--json"];
        let run = common::zap(&dir, &args.map(str::to_owned));
        assert_eq!(run.code, 0, "{context}: {}{}", run.out, run.err);
        let answer: serde_json::Value = serde_json::from_str(&run.out).unwrap();
        for quote in answer["result"]["items"]["quotes"].as_array().unwrap() {
            let lines = quote["lines"].as_array().unwrap();
            let fields = ["item", "rule", "missing", "unverified", "advice"];
            let of_lines = lines
                .iter()
                .flat_map(|l| fields.iter().filter_map(|f| l[*f].as_str()));
            let assumed = quote["assumptions"].as_array().unwrap().iter();
            for text in of_lines.chain(assumed.filter_map(|a| a.as_str())) {
                seen += 1;
                let said = zap_protocol::phrases::say(text, &|_, args| {
                    Some(args.iter().map(|(_, v)| format!("<{v}>")).collect())
                });
                // Names, part numbers, code and amounts stay as they are; two words in a row are a phrase.
                let words: Vec<&str> = said.split('`').step_by(2).flat_map(|s| s.split(' ')).collect();
                let is_word = |w: &&str| w.len() > 2 && w.chars().all(|c| c.is_ascii_lowercase());
                if words.windows(2).any(|pair| pair.iter().all(is_word)) {
                    left.insert(format!("{text} -> {said}"));
                }
            }
        }
    }
    assert!(seen > 100, "{seen}");
    assert!(left.is_empty(), "{left:#?}");
}
