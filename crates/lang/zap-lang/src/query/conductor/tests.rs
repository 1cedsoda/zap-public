use super::super::super::Checked;
use super::super::super::tests::main;
use super::super::design::{Design, build, check, diagnostics};
use super::super::path::Path;
use super::super::world::World;

const BOARD: &str = "use std::electrical::*\nuse std::conductor::*\nuse std::wiring::*\n\
    board Half() {\n  port x: Net\n  port y: Net\n  net mid\n  \
    let r = Resistor(value: 1kΩ) { a: x, b: mid }\n  let s = Resistor(value: 1kΩ) { a: mid, b: y }\n}\n";

fn sound(text: &str) -> Checked {
    let checked = main(&format!("{BOARD}{text}"));
    assert!(checked.diagnostics.is_empty(), "{:#?}", checked.diagnostics);
    checked
}

/// The design of a program without findings.
fn built(checked: &Checked) -> (World<'_>, Design) {
    let w = World::new(checked);
    let design = build(&w).unwrap();
    let found = diagnostics(&w, Some(&design));
    assert!(found.is_empty(), "{found:#?}");
    (w, design)
}

#[test]
fn a_board_has_the_same_netlist_alone_and_in_a_device() {
    let alone = sound("context Default { root: Half() }\n");
    let (w, design) = built(&alone);
    let expected = design.netlist(&w, None);
    assert_eq!(expected, "mid: r.b, s.a\nx: r.a\ny: s.b\n");
    // One board behind a cable, and one whose two ports the device joins: that is no matter of the board.
    let device = sound(
        "device Main() {\n  let a = Half()\n  let b = Half()\n  net loop_\n  connect loop_, b.x, b.y\n  \
         let w = Cable(cores: 2, section: 0.5mm2, length: 1m) { a: [a.x, a.y], b: loop_ }\n}\n",
    );
    let (w, design) = built(&device);
    let boards: Vec<usize> = design.boards(&w).collect();
    assert_eq!(boards.len(), 2);
    for at in boards {
        assert_eq!(design.netlist_of(&w, at, None), expected);
    }
}

#[test]
fn a_system_net_goes_over_every_conductor_in_force_and_no_other() {
    let checked = sound(
        "component Pin() { port p: Net }\ncomponent Link(on: Voltage) {\n  port a: Net\n  port b: Net\n  \
         when on >= 1V { conducts(a, b) }\n}\nmodule Main() {\n  let p: [Pin; 4] = Pin()\n  \
         let u = Link(on: 2V) { a: p[0].p, b: p[1].p }\n  let v = Link(on: 2V) { a: p[2].p, b: p[1].p }\n  \
         let w = Link(on: 0V) { a: p[2].p, b: p[3].p }\n  \
         assert system_net(p[0].p).len == 3 and system_net(p[3].p).len == 1\n}\n",
    );
    let (w, design) = built(&checked);
    assert_eq!(design.conductors(&w).len(), 2);
    let systems = design.systems(&w);
    let of = |name: &str| {
        let net = design
            .nets
            .iter()
            .position(|n| n.name.to_string() == name)
            .unwrap();
        systems.with(net).count()
    };
    assert_eq!([of("p[0].p"), of("p[2].p"), of("p[3].p")], [3, 3, 1]);
}

#[test]
fn the_wiring_list_names_the_parts_at_both_ends_and_what_is_open() {
    let checked = sound(
        "component Pin() { port p: Net }\nmodule Main() {\n  port feed: Net\n  let p: [Pin; 2] = Pin()\n  \
         let w = Wire(section: 1.5mm2, length: 0.5m, color: Red) { a: feed, b: p[0].p }\n  \
         let v = Wire(section: 1.5mm2, length: 0.5m) { a: feed, b: p[1].p }\n  \
         let k = Cable(cores: 2, section: 0.5mm2, length: 1m .. 2m) { a[0]: p[0].p, b[0]: p[1].p, _: nc }\n}\n",
    );
    let (w, design) = built(&checked);
    assert_eq!(
        design.wiring_list(&w),
        "k#core[0]: p[0].p - p[1].p, 0.5mm2, 1000 .. 2000mm\n\
         k#core[1]: nc - nc, 0.5mm2, 1000 .. 2000mm\n\
         v#core: feed - p[1].p, 1.5mm2, 500mm, Black\n\
         w#core: feed - p[0].p, 1.5mm2, 500mm, Red\n"
    );
    assert_eq!(
        design.cable_list(&w),
        "k: Cable 2 x 0.5mm2, 1000 .. 2000mm, p[0] - p[1], 1 of 2 cores used\n"
    );
}

#[test]
fn a_rule_of_std_reports_at_the_part_the_project_placed() {
    let text = "module Inner() {\n  port a: Net\n  port b: Net\n  \
                let w = Wire(section: 1.5mm2, length: 1m) { a, b }\n}\nmodule Main() {\n  \
                net x { protection: 16A }\n  net y\n  let r = Resistor(value: 1kΩ) { a: x, b: y }\n  \
                let i = Inner() { a: x, b: y }\n}\n";
    let checked = sound(text);
    let (_, found) = check(&checked);
    let codes: Vec<&str> = found.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["assert.failed"], "{found:#?}");
    let source = &checked.program.files[0].text;
    let span = found[0].span;
    let at = &source[span.start as usize..span.end as usize];
    assert!(at.starts_with("let w = Wire"), "{at}");
    assert_eq!(
        found[0].path.as_deref(),
        Some(Path::name("i").child("w").to_string().as_str())
    );
    // The statement of std is a label.
    assert_eq!(found[0].labels.len(), 1);
}
