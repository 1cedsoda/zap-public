// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! An accepted swap of pins or gates: the source says who has which net now, in the port block and wherever a member is
//! named.

use zap_base::world::VPath;
use zap_protocol::op::{ObjectPath, Operation};
use zap_session::ops::{Project, apply_transaction};

const DUAL: &str = "\
use std::electrical::*
use std::active::OpampChannel

component Dual() {
  port ch: [OpampChannel; 2]
  port v_pos: Net
  port v_neg: Net
  swappable(ch)
}
";

const USES: &str = "\
use std::units::*
use std::electrical::*
use std::passive::Resistor
use std::connector::PinHeader
use ./dual::Dual

";

fn project(main: &str, layout: &str) -> Project {
    let std = zap_lang::project::stdlib::embedded();
    let std: Vec<(String, String)> = std.into_iter().map(|(p, t)| (format!("std/{p}"), t)).collect();
    let mut all: Vec<(&str, &str)> = std.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    let main = format!("{USES}{main}");
    all.push(("zap.toml", "[package]\n"));
    all.push(("dual.zap", DUAL));
    all.push(("main.zap", &main));
    all.push(("main.pcb.zap", layout));
    Project::from_files(&all, "main.zap").unwrap()
}

/// The circuit and the layout after the swap, without what is above the modules.
fn swapped(
    main: &str,
    layout: &str,
    (of, a, b): (&str, &str, &str),
) -> Result<(String, String), zap_base::diag::Diagnostic> {
    let old = project(main, layout);
    let op = Operation::SwapPins {
        instance: ObjectPath::parse(of),
        a: a.to_owned(),
        b: b.to_owned(),
    };
    let edits = apply_transaction(&old, &[op])?;
    let new = old.with_edits(&edits).unwrap();
    let text = |path: &str| new.text(&VPath::new(path).unwrap()).unwrap();
    let main = text("main.zap");
    Ok((main.strip_prefix(USES).unwrap().to_owned(), text("main.pcb.zap")))
}

fn board(body: &str) -> String {
    format!("board Main() {{\n  net a\n  net b\n  net c\n  net gnd\n  net v\n{body}}}\n")
}

/// `(before, after)` with `lines` swapped for others.
fn turns(before: &str, after: &str, layout: (&str, &str), swap: (&str, &str, &str)) {
    let (circuit, pcb) = swapped(&board(before), layout.0, swap).unwrap();
    assert_eq!(circuit, board(after));
    assert_eq!(pcb, layout.1);
}

#[test]
fn the_pins_of_a_connector_trade_places_in_its_port_block() {
    turns(
        "  let j = PinHeader(n: 4) { pin: [a, b, c, gnd] }\n  swappable(j.pin)\n",
        "  let j = PinHeader(n: 4) { pin: [c, b, a, gnd] }\n  swappable(j.pin)\n",
        ("", ""),
        ("j", "pin[0]", "pin[2]"),
    );
    // Written out where it has to be.
    turns(
        "  net out: [Net; 3]\n  let j = PinHeader(n: 4) { pin: out + [gnd] }\n  swappable(j.pin)\n",
        "  net out: [Net; 3]\n  let j = PinHeader(n: 4) { pin: [out[0], out[2], out[1], gnd] }\n  swappable(j.pin)\n",
        ("", ""),
        ("j", "pin[1]", "pin[2]"),
    );
}

#[test]
fn what_names_a_gate_names_the_other_one() {
    let resistor = "  let r = Resistor(value: 1kΩ) { a: u.ch[0].out, b: c }\n";
    turns(
        &format!(
            "{resistor}  let u = Dual() {{ ch[0].in_p: a, ch[1].in_p: b, v_pos: v, v_neg: gnd }}\n  connect u.ch[0].in_n, gnd\n"
        ),
        &format!(
            "{}  let u = Dual() {{ ch[0].in_p: b, ch[1].in_p: a, v_pos: v, v_neg: gnd }}\n  connect u.ch[1].in_n, gnd\n",
            resistor.replace("ch[0]", "ch[1]")
        ),
        ("near(r, u.ch[0].out)\n", "near(r, u.ch[1].out)\n"),
        ("u", "ch[0]", "ch[1]"),
    );
    // One statement about both.
    turns(
        "  net x: [Net; 2]\n  let u = Dual() { v_pos: v, v_neg: gnd }\n  connect u.ch.in_p, x\n  connect u.ch.in_n, u.ch.out\n",
        "  net x: [Net; 2]\n  let u = Dual() { v_pos: v, v_neg: gnd }\n  connect [u.ch[1].in_p, u.ch[0].in_p], x\n  connect [u.ch[1].in_n, u.ch[0].in_n], [u.ch[1].out, u.ch[0].out]\n",
        ("", ""),
        ("u", "ch[0]", "ch[1]"),
    );
}

#[test]
fn only_what_is_stated_and_said_one_by_one_swaps() {
    let refused = |body: &str, swap| {
        let no = swapped(&board(body), "", swap).unwrap_err();
        (no.code.to_string(), no.message)
    };
    let header = "  let j = PinHeader(n: 4) { pin: [a, b, c, gnd] }\n";
    let (code, why) = refused(header, ("j", "pin[0]", "pin[1]"));
    assert_eq!(code, "ops.not_swappable");
    assert!(why.contains("swappable(..)"), "{why}");
    let gates = "  let u: [Dual; 2] = Dual() { ch[0].in_p: a, ch[1].in_p: b, v_pos: v, v_neg: gnd }\n";
    let (code, why) = refused(gates, ("u[0]", "ch[0]", "ch[1]"));
    assert_eq!(code, "ops.not_swappable");
    assert!(why.contains("one by one"), "{why}");
}
