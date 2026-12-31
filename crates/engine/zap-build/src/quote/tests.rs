use std::sync::Arc;

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_lang::project::{ProjectWorld, stdlib};
use zap_solvers::board::pinned::Solve;
use zap_solvers::quote::{Money, Range};
use zap_solvers::solver::{Ask, Bounds, State};

use super::Quoted;
use crate::{Build, BuildOptions};

const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor
use std::package::*
use std::production::*
use std::supply::*

module Main() {
  net a
  net b
  let r1 = Resistor(value: 10kΩ, package: Chip(I0402)) { a: a, b: b }
  let r2 = Resistor(value: 10kΩ, package: Chip(I0402)) { a: a, b: b }
}
quote EmsBerlin for smt {
  setup: 180EUR
  per_unique_part: 2.5EUR
  per_joint: 0.012EUR .. 0.018EUR
  stencil: if sides == 1 then 45EUR else 80EUR
  minimum: 250EUR
}
context Default {
  root: Main()
  quantity: 10 | 5000
  rates: {\"EUR\": 1.10}
  stages: [fab(Jlcpcb), smt(Custom(name: \"EmsBerlin\"), stock: consigned)]
}
context Hand extends Default {
  quantity: 10
  stages: [hand(InHouse, parts: all, per_joint: 0.5USD)]
}
context Nobody extends Default {
  quantity: 10
  stages: [smt(Custom(name: \"Unknown\"))]
}
context Open extends Default { stages: [] }
";

fn build(context: &str, more: &[(&str, &str)]) -> Build {
    build_with(context, more, Solve::default())
}

fn build_with(context: &str, more: &[(&str, &str)], solve: Solve) -> Build {
    let manifest = "[package]\nname = \"divider\"\n";
    let mut files = MemoryWorld::builder().file("zap.toml", manifest);
    if !more.iter().any(|(path, _)| *path == "src/main.zap") {
        files = files.file("src/main.zap", MAIN);
    }
    for (path, text) in more {
        files = files.file((*path).to_owned(), (*text).to_owned());
    }
    let world = ProjectWorld::new(files.build().unwrap(), stdlib::embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    let options = BuildOptions {
        context: Some(context.to_owned()),
        solve,
        ..BuildOptions::default()
    };
    let build = Build::new(Arc::new(world), root, options);
    let e = build.elaborated();
    let errors: Vec<_> = e.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(e.elaborated && errors.is_empty(), "{errors:?}");
    build
}

fn asked(build: &Build) -> Quoted {
    build.quote(&Ask::Solve(Bounds::All), None).unwrap().unwrap()
}

#[test]
fn the_contract_of_a_partner_is_a_price_list() {
    let quoted = asked(&build("Default", &[]));
    let own = |at: usize, wanted: bool| -> Vec<_> {
        let lines = quoted.quotes[at].lines.iter().filter(|l| l.stage == "smt");
        lines
            .filter(|l| (l.source == "quote EmsBerlin") == wanted)
            .cloned()
            .collect()
    };
    // 180 + 45 + 2.5 for the one part are below the least order of 250 EUR, at 1.10 USD.
    let few = own(0, true);
    assert_eq!(few.len(), 1);
    assert_eq!(few[0].price, Some(Range::point(275.0)));
    assert!(few[0].advice.is_some());
    // 5000 boards with four joints each: 227.50 + 240 .. 360 EUR.
    let many: Range = own(1, true).iter().filter_map(|l| l.price).sum();
    assert_eq!(many, Range::usd(514.25, 646.25));
    // Nobody chose the parts, and nobody has a table of the freight to Berlin: both are said, not guessed.
    let open: Vec<_> = own(0, false)
        .into_iter()
        .filter(|l| l.missing.is_some())
        .collect();
    assert_eq!(open.len(), 2, "{open:?}");
}

#[test]
fn own_work_costs_what_the_context_says() {
    let quoted = asked(&build("Hand", &[]));
    let joints = quoted.quotes[0]
        .lines
        .iter()
        .find(|l| l.item == "joints")
        .unwrap();
    assert_eq!((joints.qty, joints.price), (40, Some(Range::point(20.0))));
}

#[test]
fn a_provider_without_a_price_list_has_no_price() {
    let quoted = asked(&build("Nobody", &[]));
    let work = &quoted.quotes[0].lines[0];
    assert!(work.missing.as_ref().unwrap().contains("quote Unknown for smt"));
}

#[test]
fn only_somebody_who_asks_makes_a_quote() {
    let plain = build("Default", &[]);
    let read = plain.quote(&Ask::Build, None).unwrap().unwrap();
    assert_eq!(read.outcome.state, State::Provisional);
    assert!(read.write().is_none());

    let write = asked(&plain).write().unwrap();
    assert_eq!(write.path, "zap.lock/quote/Main.toml");
    let kept = build("Default", &[(&write.path, &write.text)]);
    let read = kept.quote(&Ask::Build, None).unwrap().unwrap();
    assert_eq!((read.outcome.state, read.write()), (State::Reused, None));
    assert!(kept.quote_findings().is_empty());

    // Another price of the partner: the quote stands as it was made, and says that it is old.
    let dearer = MAIN.replace("setup: 180EUR", "setup: 280EUR");
    let moved = build(
        "Default",
        &[("src/main.zap", &dearer), (&write.path, &write.text)],
    );
    let old = moved.quote(&Ask::Build, None).unwrap().unwrap();
    assert_eq!(old.outcome.state, State::Stale);
    assert_eq!(old.quotes, read.quotes);
    let found = moved.quote_findings();
    assert_eq!(
        found.iter().map(|d| d.code.as_str()).collect::<Vec<_>>(),
        ["pin.stale"]
    );
    assert!(asked(&moved).quotes[0].total().max() > read.quotes[0].total().max());

    // Another context sees it to compare with, and does not take it for its own.
    let hand = build("Hand", &[(&write.path, &write.text)]);
    let beside = hand.quote(&Ask::Build, None).unwrap().unwrap();
    assert_eq!(beside.outcome.state, State::Provisional);
    assert_eq!(beside.others.len(), 1);
    assert_eq!(
        (beside.others[0].0.as_str(), &beside.others[0].1),
        ("Default", &read.quotes)
    );
}

/// A check reads the pins and does not route: the drill of the vias that are missing makes no quote old, and nothing else
/// passes as that.
#[test]
fn a_quote_of_a_board_that_waits_for_the_router_is_not_stale() {
    let main = MAIN.replace("module Main()", "board Main()");
    let layout = "\
board_outline(rect(20mm, 10mm))
place(r1, at: (-5mm, 0mm))
place(r2, at: (5mm, 0mm))
zone(b, on: bottom)
route(all)
";
    let files = |main: &str, quote: &str| -> Vec<String> { [main, layout, quote].map(str::to_owned).into() };
    let read = |files: &[String]| {
        let [main, layout, quote] = files else {
            panic!("three files")
        };
        let files: [(&str, &str); 3] = [
            ("src/main.zap", main),
            ("src/main.pcb.zap", layout),
            ("zap.lock/quote/Main.toml", quote),
        ];
        let solve = Solve {
            read: true,
            ..Solve::default()
        };
        let build = build_with("Default", &files, solve);
        assert!(
            build.layout().board.vias.is_empty(),
            "nobody asked for the router"
        );
        let found = build.pin_findings().into_iter();
        let found = found.filter(|d| d.message.contains("quote"));
        found.map(|d| (d.code.as_str(), d.message)).collect::<Vec<_>>()
    };
    let routed = build(
        "Default",
        &[("src/main.zap", &main), ("src/main.pcb.zap", layout)],
    );
    assert!(!routed.layout().board.vias.is_empty(), "a via leads to the plane");
    let quote = asked(&routed).write().unwrap();
    let found = read(&files(&main, &quote.text));
    assert!(
        matches!(&found[..], [("pin.missing", said)] if said.contains("the vias are missing")),
        "{found:?}"
    );

    let dearer = main.replace("setup: 180EUR", "setup: 280EUR");
    let found = read(&files(&dearer, &quote.text));
    assert!(matches!(&found[..], [("pin.stale", _)]), "{found:?}");
}

#[test]
fn a_context_without_stages_has_no_lines() {
    let quoted = asked(&build("Open", &[]));
    assert!(quoted.quotes.is_empty());
    let quoted = build("Default", &[]).quote(&Ask::Solve(Bounds::All), Some(&[0]));
    assert_eq!(quoted.unwrap().unwrap_err().code.as_str(), "quote.no_quantity");
    assert!(Money::ZERO < Money::usd(0.01));
}
