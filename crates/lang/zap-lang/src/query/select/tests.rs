use super::super::super::Checked;
use super::super::super::program::Space;
use super::super::super::tests::{USES, main, run};
use super::super::design::{Design, build, check, diagnostics};
use super::super::fragment::Fragment;
use super::super::value::{Cond, Sym};
use super::super::world::World;

const BOARD: &str = "use std::electrical::*\nuse std::passive::Capacitor\nmodule Half() {\n  \
    port p: Net\n  net mid is Analog\n  let a = Resistor(value: 10kΩ) { a: p, b: mid }\n  let b = TestPoint() { p: mid }\n}\n\
    module Main() {\n  net v is Supply { voltage: 5V }\n  net g is Return\n  net s is Clock { rise_time: 0.5ns }\n  \
    let r = Resistor(value: 1kΩ) { a: v, b: s }\n  let c = Capacitor(value: 1nF) { a: s, b: g }\n  \
    let h = Half() { p: s }\n  let t = TestPoint() { p: v }\n  ";

fn sound(text: &str) -> Checked {
    let checked = main(text);
    assert!(checked.diagnostics.is_empty(), "{:#?}", checked.diagnostics);
    checked
}

/// The codes of a module body that follows [`BOARD`].
fn codes(body: &str) -> Vec<String> {
    let checked = sound(&format!("{BOARD}{body}\n}}\n"));
    let (_, found) = check(&checked);
    found.iter().map(|d| d.code.as_str().to_owned()).collect()
}

/// The paths a query selects that `let q` names in the root module.
fn selected(query: &str) -> Option<Vec<String>> {
    let text = format!("{BOARD}let q = {query}\n  assert q.len >= 0\n}}\n");
    let checked = sound(&text);
    let w = World::new(&checked);
    let design = build(&w).unwrap();
    assert!(diagnostics(&w, Some(&design)).is_empty());
    let root: &Fragment = &design.instances[0].fragment;
    let mut found = None;
    let Cond::Test(_, _, len) = &root.assertions[0].condition else {
        panic!("{:?}", root.assertions[0]);
    };
    if let Sym::Len(query) = &**len {
        found = design.select(&w, 0, query);
    }
    let path = |e| design.path(e).unwrap().to_string();
    Some(found?.into_iter().map(path).collect())
}

fn paths(query: &str) -> Vec<String> {
    selected(query).unwrap_or_else(|| panic!("`{query}` has no answer"))
}

#[test]
fn the_domains_hold_what_is_in_the_scope_and_below() {
    assert_eq!(paths("nets"), ["g", "h.mid", "s", "v"]);
    assert_eq!(paths("instances"), ["r", "c", "h", "h.a", "h.b", "t"]);
    assert_eq!(paths("pins of h"), ["h.a.a", "h.a.b", "h.b.p"]);
    assert_eq!(paths("ports of h"), ["h.p"]);
    assert_eq!(paths("nets of h"), ["h.mid", "s"]);
    assert_eq!(paths("Resistor where value > 0Ω"), ["r", "h.a"]);
}

#[test]
fn conditions_read_the_element_and_the_names_around() {
    assert_eq!(paths("Resistor where value >= 5kΩ"), ["h.a"]);
    assert_eq!(paths("Resistor where value > r.value"), ["h.a"]);
    assert_eq!(paths("nets where voltage >= 3V"), ["v"]);
    assert_eq!(paths("instances where (pins of self).len == 1"), ["h.b", "t"]);
}

#[test]
fn meanings_are_stated_implied_or_derived() {
    assert_eq!(paths("nets where is Supply or is Return"), ["g", "v"]);
    // `Clock` implies `Digital`, and that `Signal`.
    assert_eq!(paths("nets where is Signal"), ["h.mid", "s"]);
    assert_eq!(paths("nets where is HighSpeed"), ["s"]);
    assert_eq!(paths("nets where not is HighVoltage"), ["v"]);
}

#[test]
fn queries_combine_as_sets() {
    assert_eq!(paths("instances - Resistor"), ["c", "h", "h.b", "t"]);
    assert_eq!(
        paths("(nets where is Signal) - (nets of h)"),
        Vec::<String>::new()
    );
}

#[test]
fn what_a_later_phase_knows_has_no_answer() {
    assert_eq!(selected("nets where width >= 1mm"), None);
}

#[test]
fn an_assertion_over_a_query_is_checked() {
    assert!(codes("assert (Resistor where value >= 5kΩ).len == 1 and v is Supply").is_empty());
    assert_eq!(codes("assert (instances - Resistor).len == 1"), ["assert.failed"]);
    assert_eq!(codes("assert g is Supply"), ["assert.failed"]);
}

#[test]
fn tracks_are_the_facts_in_force_and_all_is_what_the_place_expects() {
    let layout = "track([v, r.a], width: 0.3mm)\nlet main = track([s, r.b], width: 0.5mm)\n  when v.voltage > 6V { track([g, c.b], width: 1mm) }\n";
    let with = |layout: &str, assertion: &str| {
        let text = format!("{USES}{BOARD}{assertion}\n}}\n");
        let checked = run(&[("main.zap", text.as_str()), ("main.pcb.zap", layout)]);
        assert!(checked.diagnostics.is_empty(), "{:#?}", checked.diagnostics);
        let (_, found) = check(&checked);
        found
            .iter()
            .map(|d| d.code.as_str().to_owned())
            .collect::<Vec<_>>()
    };
    let found = |assertion: &str| with(layout, assertion);
    assert!(found("assert tracks.len == 2 and (tracks where ends.len == 2).len == 2").is_empty());
    assert_eq!(found("assert tracks.len == 3"), ["assert.failed"]);
    // The guard counts the tracks outside of guards, then adds one.
    let every = format!(
        "{layout}let every: Set<Track> = all\nwhen every.len == 2 {{ track([v, t.p], width: 1mm) }}\n"
    );
    assert_eq!(with(&every, "assert tracks.len == 3"), Vec::<String>::new());
    assert!(codes("assert tracks.len == 0").is_empty());
    assert!(codes("let i: Set<Instance> = all\n  assert i.len == 6").is_empty());
    assert!(codes("let i: Set<Instance> = all - [r]\n  assert i.len == 5").is_empty());
    assert!(codes("let i: Set<Resistor> = all\n  assert i.len == 2").is_empty());
    assert!(codes("let n: Set<Net> = all\n  assert n.len == 4").is_empty());
    assert_eq!(codes("let i = all\n  assert i.len == 6"), ["assert.undecided"]);
}

#[test]
fn a_guard_reads_queries_on_what_settled_without_guards() {
    let when =
        |condition: &str| format!("when {condition} {{ s.current in <= 1A }}\n  assert s.current <= 2A");
    assert!(codes(&when("(nets where voltage >= 3V).len == 1")).is_empty());
    assert!(codes(&when("v is Supply and (Resistor where value >= 5kΩ).len == 1")).is_empty());
    assert_eq!(
        codes(&when("(nets where voltage >= 3V).len == 2")),
        ["assert.undecided"]
    );
    // The first guard changes what the second would count; both read the design without them.
    let two = "when v is Supply { s.voltage = 4V }\n  when (nets where voltage >= 3V).len == 1 { g.voltage = 0V }\n  \
               assert g.voltage == 0V and s.voltage == 4V";
    assert!(codes(two).is_empty());
    // The router knows the width of a net.
    assert_eq!(
        codes("when (nets where width >= 1mm).len == 0 { s.current in <= 1A }"),
        ["guard.undecided"]
    );
}

#[test]
fn a_medium_of_a_project_joins_settles_and_names_its_own_supplies() {
    // Heat of std, and one that only this project knows.
    let checked = run(&[(
        "main.zap",
        "use std::units::*\nuse std::electrical::Net\nuse std::thermal::Heat\n\
         connection Water: hydraulic {\n  across pressure: Pressure\n}\nmeaning Supply\nmeaning Return\n\
         component Sink() { port hot: Heat; port cold: Heat; port v: Net\n  hot.temperature = cold.temperature + 20K }\n\
         component Pump() { port inlet: Water is Supply; port out: Water; port drain: Water }\n\
         module Main() {\n  net air: Heat { temperature: 300K .. 310K }\n  net junction: Heat\n  net v\n  \
         let s = Sink() { hot: junction, cold: air, v }\n  let t = Sink() { hot: junction, cold: air, v }\n  \
         net pipe: Water { pressure: 200kPa .. 300kPa }\n  let p = Pump() { out: pipe, _: nc }\n  \
         let q = Pump() { out: pipe, inlet: pipe, _: nc }\n  \
         assert junction.temperature >= 320K and junction.temperature <= 330K\n  \
         assert (nets where is Supply).len == 2\n}\n",
    )]);
    assert!(checked.diagnostics.is_empty(), "{:#?}", checked.diagnostics);
    let w = World::new(&checked);
    let design: Design = build(&w).unwrap();
    let found = diagnostics(&w, Some(&design));
    let codes: Vec<&str> = found.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["connect.rest_hides"], "{found:#?}");
    assert_eq!(
        design.netlist(&w, Some("thermal")),
        "air: s.cold, t.cold\njunction: s.hot, t.hot\n"
    );
    assert_eq!(design.netlist(&w, Some("electrical")), "v: s.v, t.v\n");
    let names = |medium| {
        let nets = design.nets_of(&w, Some(medium));
        nets.map(|n| n.name.to_string()).collect::<Vec<_>>()
    };
    // The two pins that `nc` leaves alone are nets of their own.
    assert_eq!(names("hydraulic"), ["p.drain", "p.inlet", "pipe", "q.drain"]);
    // The supply of water is not that of electricity.
    let files = checked.program.file_ixs();
    let supply = files
        .filter_map(|f| checked.program.file(f).declared(Space::Meaning, "Supply").first())
        .count();
    assert_eq!(supply, 2);
}
