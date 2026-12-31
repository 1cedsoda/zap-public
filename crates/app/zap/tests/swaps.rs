// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Pin and gate swaps from the proposal to the source (docs/21-pro.typ): accepted, the port block has the other
//! order, the schematic is drawn from it and the diff says which pins changed their net.

use std::fs;

use zap_protocol::query::{Query, QueryResult, SwapInfo};
use zap_protocol::{Apply, Request, ServerMessage};

use crate::common::{self, Person};

const MAIN: &str = "\
use std::units::*
use std::electrical::*
use std::connector::PinHeader

board Main() {
  net a
  net b
  net c
  net gnd
  let j_in = PinHeader(n: 4, i_rated: 1A) { pin: [a, b, c, gnd] }
  let j_out = PinHeader(n: 4, i_rated: 1A) { pin: [c, b, a, gnd] }
  swappable([j_out.pin[0], j_out.pin[1], j_out.pin[2]])
}
";

const BOARD: &str = "\
place(j_in, at: (0mm, 0mm))
place(j_out, at: (20mm, 0mm))
let gnd_bottom = zone(gnd, on: bottom)
";

fn answer(person: &mut Person, query: Query) -> QueryResult {
    match person.ask(Request::Query(query)) {
        ServerMessage::Answer { answer, .. } => answer.result,
        other => panic!("{other:?}"),
    }
}

fn proposals(person: &mut Person) -> Vec<SwapInfo> {
    match answer(person, Query::Swaps { prefix: None }) {
        QueryResult::Swaps(found) => found,
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_accepted_swap_edits_the_port_block_and_the_diff_shows_it() {
    let files = [
        ("zap.toml", "[package]\nname = \"crossed\"\n"),
        ("src/main.zap", MAIN),
        ("src/main.pcb.zap", BOARD),
    ];
    let dir = common::project("swaps", &files);
    common::repository(&dir);
    let host = common::host(&dir);
    let mut ada = Person::new(&host);

    let found = proposals(&mut ada);
    let [swap] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!(swap.parts, ["j_out"]);
    assert_eq!(swap.swaps, [("pin[0]".to_owned(), "pin[2]".to_owned())]);
    assert!(swap.after_nm < swap.before_nm, "{swap:?}");
    assert_eq!(
        fs::read_to_string(dir.join("src/main.zap")).unwrap(),
        MAIN,
        "a proposal"
    );

    ada.done(Request::Apply(Apply::new(swap.ops.clone())));
    let netlist = answer(&mut ada, Query::Netlist);
    let QueryResult::Netlist(nets) = netlist else {
        panic!("{netlist:?}");
    };
    assert!(nets.contains("a: j_in.pin[0], j_out.pin[0]"), "{nets}");
    let text = fs::read_to_string(dir.join("src/main.zap")).unwrap();
    assert_eq!(text, MAIN.replace("[c, b, a, gnd]", "[a, b, c, gnd]"));
    assert_eq!(proposals(&mut ada), []);

    let run = common::zap(&dir, &["diff".to_owned(), "--view".to_owned()]);
    let said = format!("{}{}", run.out, run.err);
    assert!(
        said.contains("j_out.pin[0]") && said.contains("j_out.pin[2]"),
        "{said}"
    );
    let sheets = fs::read_dir(dir.join("out/diff")).unwrap();
    let drawn: Vec<String> = sheets
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        drawn
            .iter()
            .any(|f| f.contains("sheet") || f.contains("schematic")),
        "{drawn:?}"
    );
}

/// One source, one swap: the copies of a module count together and follow together.
#[test]
fn the_copies_of_a_module_swap_together() {
    let unit = "\
use std::units::*
use std::electrical::*
use std::connector::PinHeader

module Unit() {
  net a
  net b
  let j_in = PinHeader(n: 2, i_rated: 1A) { pin: [a, b] }
  let j_out = PinHeader(n: 2, i_rated: 1A) { pin: [b, a] }
  swappable(j_out.pin)
}
";
    let main = "use ./unit::Unit\n\nboard Main() {\n  let u: [Unit; 2] = Unit()\n}\n";
    let files = [
        ("zap.toml", "[package]\nname = \"units\"\n"),
        ("src/main.zap", main),
        ("src/main.pcb.zap", "place(u, at: [(0mm, 0mm), (0mm, 20mm)])\n"),
        ("src/unit.zap", unit),
        (
            "src/unit.pcb.zap",
            "place(j_in, at: (0mm, 0mm))\nplace(j_out, at: (10mm, 0mm))\n",
        ),
    ];
    let dir = common::project("swap-copies", &files);
    let host = common::host(&dir);
    let mut ada = Person::new(&host);
    let found = proposals(&mut ada);
    let [swap] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!(swap.parts, ["u[0].j_out", "u[1].j_out"]);
    ada.done(Request::Apply(Apply::new(swap.ops.clone())));
    assert_eq!(proposals(&mut ada), []);
    let text = fs::read_to_string(dir.join("src/unit.zap")).unwrap();
    assert_eq!(text, unit.replace("[b, a]", "[a, b]"));
}
