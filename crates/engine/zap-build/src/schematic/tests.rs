use std::collections::BTreeMap;
use std::path::Path as FsPath;
use std::sync::Arc;

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_geom::schematic::DesignNets;
use zap_lang::project::{ProjectWorld, stdlib};
use zap_model::Path;
use zap_solvers::board::pinned::{Solve, Wanted};
use zap_solvers::solver::{PinFile, State};

use crate::{Build, BuildOptions, Checks};

const STAGE: &str = "zap.lock/arrange/Stage.toml";

const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::passive::*

module Stage() {
  port vin: Net
  port vout: Net
  port gnd: Net
  let r = Resistor(value: 1kΩ ± 1%) { a: vin, b: vout }
  let c = Capacitor(value: 100nF ± 10%) { a: vout, b: gnd }
}

module Main() {
  net a
  net b
  net c
  net d
  net gnd
  let r1 = Resistor(value: 1kΩ ± 1%) { a: a, b: b }
  let r2 = Resistor(value: 2kΩ ± 1%) { a: b, b: c }
  let r3 = Resistor(value: 3kΩ ± 1%) { a: c, b: a }
  let first = Stage() { vin: c, vout: d, gnd: gnd }
  let second = Stage() { vin: d, vout: a, gnd: gnd }
}
";

const CONTEXTS: &str = "use std::build::*
use ./main::Main
context Default { root: Main() }
context Still extends Default { allow: Frozen }
";

type Files = BTreeMap<String, String>;
/// How the symbols of a sheet are drawn: where, in quarter turns, mirrored.
type Drawn = BTreeMap<String, ((i64, i64), u8, bool)>;

fn project() -> Files {
    [
        ("zap.toml", "[package]\nname = \"sheet\"\n"),
        ("src/main.zap", MAIN),
        ("src/contexts.zap", CONTEXTS),
    ]
    .map(|(path, text)| (path.to_owned(), text.to_owned()))
    .into()
}

fn build(files: &Files, context: &str, arrange: Option<Wanted>) -> Build {
    let build = drafted(files, context, arrange);
    let e = build.elaborated();
    let errors: Vec<_> = e.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(e.elaborated && errors.is_empty(), "{errors:?}");
    build
}

/// A design that may have pins nobody connected yet.
fn drafted(files: &Files, context: &str, arrange: Option<Wanted>) -> Build {
    let mut builder = MemoryWorld::builder();
    for (path, text) in files {
        builder = builder.file(path.clone(), text.clone());
    }
    let world = ProjectWorld::new(builder.build().unwrap(), stdlib::embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    let options = BuildOptions {
        context: Some(context.to_owned()),
        solve: Solve {
            arrange,
            ..Solve::default()
        },
        ..BuildOptions::default()
    };
    Build::new(Arc::new(world), root, options)
}

/// `zap solve arrange`.
fn solve(files: &mut Files, context: &str) {
    let writes = drafted(files, context, Some(Wanted::default())).pin_writes();
    let writes = writes.into_iter().filter(|w| w.path.contains("/arrange/"));
    files.extend(writes.map(|w| (w.path, w.text)));
}

fn drawn(build: &Build, sheet: &str) -> Drawn {
    let sheet = match sheet {
        "" => Path::root(),
        sheet => Path::parse(sheet).unwrap(),
    };
    let e = build.elaborated();
    let nets = DesignNets::new(&e.design).with_symbols(&e.symbols);
    let arrangement = build.arrangement(&sheet);
    let laid = arrangement.lay_out(&nets, &sheet);
    let symbols = laid.sheet.raws.iter().zip(&laid.arranged.frames);
    symbols
        .filter(|(raw, _)| !raw.port)
        .map(|(raw, f)| (raw.sym_path.to_string(), (f.off, f.quarter, f.mirror)))
        .collect()
}

fn state(build: &Build) -> State {
    build.arrangement(&Path::root()).outcome.state
}

/// `files` with `from` in its main file replaced.
fn edited(files: &Files, from: &str, to: &str) -> Files {
    let mut files = files.clone();
    let main = files.get_mut("src/main.zap").unwrap();
    assert!(main.contains(from), "{from}");
    *main = main.replace(from, to);
    files
}

#[test]
fn an_arrangement_is_pinned_and_reused() {
    let mut files = project();
    let before = drawn(&build(&files, "Default", None), "");
    solve(&mut files, "Default");
    let next = build(&files, "Default", None);
    assert_eq!(state(&next), State::Reused);
    assert_eq!(drawn(&next, ""), before);
    assert!(next.pin_writes().iter().all(|w| !w.path.contains("/arrange/")));

    // The sheets of one module have one file, each its own entry.
    let stages = PinFile::from_text(&files[STAGE]).unwrap();
    let users: Vec<&str> = stages
        .claims()
        .iter()
        .flat_map(|c| c.used_by.iter().map(String::as_str))
        .collect();
    assert_eq!(users, ["Default:first", "Default:second"]);
    let kept = files.clone();
    solve(&mut files, "Default");
    assert_eq!(files, kept);
}

#[test]
fn a_new_symbol_moves_no_other() {
    let mut files = project();
    solve(&mut files, "Default");
    let before = drawn(&build(&files, "Default", None), "");
    let more = "  let r3 = Resistor(value: 3kΩ ± 1%) { a: c, b: a }
  let extra = Capacitor(value: 1nF ± 10%) { a: b, b: gnd }
  let r0 = Resistor(value: 5kΩ ± 1%) { a: a, b: d }\n";
    let files = edited(
        &files,
        "  let r3 = Resistor(value: 3kΩ ± 1%) { a: c, b: a }\n",
        more,
    );
    let next = build(&files, "Default", None);
    let mut after = drawn(&next, "");
    let new = [after.remove("extra").unwrap(), after.remove("r0").unwrap()];
    assert_eq!(after, before);
    assert!(new.iter().all(|n| before.values().all(|o| o.0 != n.0)), "{new:?}");
    let outcome = &next.arrangement(&Path::root()).outcome;
    assert!(
        outcome.unsolved.is_empty() && outcome.conflicts.is_empty(),
        "{outcome:?}"
    );
    assert_eq!(outcome.changed.len(), 2);
}

#[test]
fn a_removed_symbol_and_a_longer_text_move_nothing() {
    let mut files = project();
    solve(&mut files, "Default");
    let before = drawn(&build(&files, "Default", None), "");
    let long = edited(
        &files,
        "r1 = Resistor(value: 1kΩ ± 1%)",
        "r1 = Resistor(value: 1.2345678kΩ ± 1.2345%)",
    );
    let next = build(&long, "Default", None);
    assert_eq!((state(&next), drawn(&next, "")), (State::Reused, before.clone()));

    let gone = edited(
        &files,
        "  let r2 = Resistor(value: 2kΩ ± 1%) { a: b, b: c }\n",
        "",
    );
    let mut after = before;
    after.remove("r2").unwrap();
    assert_eq!(drawn(&build(&gone, "Default", None), ""), after);
}

#[test]
fn only_what_lies_in_the_way_of_a_stated_position_moves() {
    let mut files = project();
    solve(&mut files, "Default");
    let before = drawn(&build(&files, "Default", None), "");
    let (at, ..) = before["r2"];
    let mm = |nm: i64| format!("{}.{:06}mm", nm.div_euclid(1_000_000), nm.rem_euclid(1_000_000));
    let place = format!("place(r1, at: ({}, {}))\n", mm(at.0), mm(at.1));
    files.insert("src/main.sch.zap".to_owned(), place);
    let after = drawn(&build(&files, "Default", None), "");
    assert_eq!(after["r1"].0, at);
    let moved = after.iter().filter(|(name, at)| before[*name] != **at);
    let moved: Vec<&str> = moved.map(|(name, _)| name.as_str()).collect();
    assert_eq!(moved, ["r1", "r2"]);
}

#[test]
fn a_new_relation_moves_what_it_names_and_then_holds() {
    let mut files = project();
    solve(&mut files, "Default");
    let before = drawn(&build(&files, "Default", None), "");
    files.insert(
        "src/main.sch.zap".to_owned(),
        "align([r1, first], axis: y)\n".to_owned(),
    );
    let after = drawn(&build(&files, "Default", None), "");
    assert_ne!(before["r1"].0.0, before["first"].0.0);
    assert_eq!(after["r1"].0.0, after["first"].0.0, "{after:?}");
    let same = after.iter().filter(|(name, at)| before[*name] == **at).count();
    assert!(same >= 3, "{before:?} {after:?}");
    solve(&mut files, "Default");
    let next = build(&files, "Default", None);
    assert_eq!((state(&next), drawn(&next, "")), (State::Reused, after));
}

#[test]
fn the_designators_of_another_context_move_nothing() {
    let mut files = project();
    solve(&mut files, "Default");
    let next = build(&files, "Default", None);
    let mut texts = zap_model::Designators::default();
    for path in next.elaborated().design.instances().keys() {
        texts.insert(path.clone(), format!("PANEL-{path}-1000"));
    }
    let shown = next.labelled_arrangement(&Path::root(), &texts);
    let nets = DesignNets::new(&next.elaborated().design);
    let root = Path::root();
    let laid = shown.lay_out(&nets, &root);
    let symbols = laid.sheet.raws.iter().zip(&laid.arranged.frames);
    let places = symbols
        .filter(|(raw, _)| !raw.port)
        .map(|(raw, f)| (raw.sym_path.to_string(), f.off));
    let before = drawn(&next, "").into_iter().map(|(name, (at, ..))| (name, at));
    assert_eq!(places.collect::<BTreeMap<_, _>>(), before.collect());
    let r1 = Path::parse("r1").unwrap();
    assert_eq!(shown.options().designators.get(&r1), Some("PANEL-r1-1000"));
}

#[test]
fn a_value_as_long_as_the_last_one_lays_nothing_out() {
    let files = project();
    let root = Path::root();
    let first = build(&files, "Default", None);
    let layouts = Arc::clone(first.arrangement(&root).layouts());
    let shown = |build: &Build| {
        let e = build.elaborated();
        let nets = DesignNets::new(&e.design).with_symbols(&e.symbols);
        format!("{:?}", build.arrangement(&root).lay_out(&nets, &root))
    };
    let before = shown(&first);
    let made = layouts.count();
    assert!(made > 0);
    for (value, anew) in [("7kΩ", false), ("4.75kΩ", true)] {
        let files = edited(&files, "value: 2kΩ", &format!("value: {value}"));
        let next = build(&files, "Default", None);
        next.adopt_layouts(&root, Arc::clone(&layouts));
        let after = shown(&next);
        assert_ne!(after, before, "{value} is not on the sheet");
        assert_eq!(after, shown(&build(&files, "Default", None)), "{value}");
        assert_eq!(layouts.count() > made, anew, "{value}");
    }
}

#[test]
fn a_renamed_symbol_keeps_its_place() {
    let mut files = project();
    solve(&mut files, "Default");
    let before = drawn(&build(&files, "Default", None), "");
    let files = edited(&files, "  let r2 =", "  moved r2 -> middle\n  let middle =");
    let next = build(&files, "Default", None);
    assert_eq!(drawn(&next, "")["middle"], before["r2"]);
    let stale = &next.analysis(Checks::Design).diagnostics;
    assert!(
        stale.iter().all(|d| d.code.as_str() != "moved.stale"),
        "{stale:?}"
    );
}

#[test]
fn a_frozen_context_arranges_nothing_again() {
    let mut files = project();
    solve(&mut files, "Default");
    let told = |files: &Files| {
        let found = build(files, "Still", None).arrangement_findings();
        found.iter().map(|d| d.is_error()).collect::<Vec<_>>()
    };
    assert!(told(&files).is_empty());
    let less = edited(
        &files,
        "  let r2 = Resistor(value: 2kΩ ± 1%) { a: b, b: c }\n",
        "",
    );
    assert_eq!(told(&less), [true]);
}

/// The sheets of the example come from its pins, and an edit moves nothing but what it is about.
#[test]
fn the_sheets_of_the_sensor_node_are_pinned() {
    let example = FsPath::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
    // Every pin, as the program reads them: a chosen resistor shows another value text than an open one
    // (`225.5Ω .. 238.3Ω` for `223Ω .. 243Ω`), and the sheet leaves room for what it shows.
    let mut files = Files::new();
    let mut dirs = vec![example.clone(), example.join("src"), example.join("zap.lock")];
    while let Some(dir) = dirs.pop() {
        for path in std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()) {
            if path.is_file() {
                let name = path.strip_prefix(&example).unwrap().to_str().unwrap().to_owned();
                files.insert(name, std::fs::read_to_string(&path).unwrap());
            } else if dir.ends_with("zap.lock") {
                dirs.push(path);
            }
        }
    }
    let pinned = build(&files, "Proto", None);
    for sheet in pinned.sheets() {
        let outcome = &pinned.arrangement(&sheet).outcome;
        assert_eq!(outcome.state, State::Reused, "{sheet}: {:?}", outcome.conflicts);
    }
    let mut unpinned = files.clone();
    unpinned.retain(|path, _| !path.contains("/arrange/"));
    let fresh = build(&unpinned, "Proto", None);
    for sheet in ["", "bar"] {
        assert_eq!(drawn(&pinned, sheet), drawn(&fresh, sheet));
    }
    // What `zap solve arrange --fresh` writes is what is committed.
    let again = build(
        &files,
        "Proto",
        Some(Wanted {
            fresh: true,
            ..Wanted::default()
        }),
    );
    let writes = again
        .pin_writes()
        .into_iter()
        .filter(|w| w.path.contains("/arrange/"));
    for write in writes {
        assert_eq!(Some(&write.text), files.get(&write.path), "{}", write.path);
    }

    let before = drawn(&pinned, "");
    let main = files.get_mut("src/main.zap").unwrap();
    let last = main.find("  let bar = ").unwrap();
    main.insert_str(
        last,
        "  let r_test = Resistor(value: 10kΩ ± 1%) { a: sense, b: gnd }\n",
    );
    let next = build(&files, "Proto", None);
    let mut after = drawn(&next, "");
    assert!(after.remove("r_test").is_some());
    assert_eq!(after, before);
}

/// A part whose pins have names that say nothing, so what they connect to decides their edges.
const BOXED: &str = "use std::electrical::Net
use std::passive::*
use std::units::*

component Chip() {
  port a0: Net
  port a1: Net
  port a2: Net
  port out: Net
}

module Main() {
  net gnd
  net vcc
  net x
  let u1 = Chip()
  let r1 = Resistor(value: 1kΩ ± 1%)
}
";

/// The edge each pin of `u1` stands on.
fn edges(build: &Build) -> BTreeMap<String, String> {
    let sheet = Path::root();
    let e = build.elaborated();
    let nets = DesignNets::new(&e.design).with_symbols(&e.symbols);
    let arrangement = build.arrangement(&sheet);
    let laid = arrangement.lay_out(&nets, &sheet);
    let s = laid
        .sheet
        .raws
        .iter()
        .position(|raw| raw.sym_path.to_string() == "u1");
    let pins = &laid.sheet.local[s.unwrap()].pins;
    pins.iter()
        .map(|p| (p.path.to_string(), format!("{:?}", p.side)))
        .collect()
}

#[test]
fn the_pins_of_a_part_stay_on_their_edges_while_it_is_wired() {
    for stated in [false, true] {
        let mut files = project();
        files.insert("src/main.zap".to_owned(), BOXED.to_owned());
        if stated {
            let place = "place(u1, at: (50.8mm, 50.8mm))\n".to_owned();
            files.insert("src/main.sch.zap".to_owned(), place);
        }
        solve(&mut files, "Default");
        let first = edges(&drafted(&files, "Default", None));
        assert_eq!(first.len(), 4);
        for wire in [
            "connect u1.a0, gnd",
            "connect u1.a1, vcc",
            "connect u1.a2, x\n  connect x, r1.a",
            "connect u1.out, r1.b",
        ] {
            let main = files["src/main.zap"].trim_end().trim_end_matches('}').to_owned();
            files.insert("src/main.zap".to_owned(), format!("{main}  {wire}\n}}\n"));
            let next = drafted(&files, "Default", None);
            assert!(next.elaborated().elaborated, "{wire}");
            assert_eq!(edges(&next), first, "{wire}, stated: {stated}");
            for write in next.pin_writes() {
                files.insert(write.path, write.text);
            }
        }
    }
}

/// A sheet with a port, a resistor nobody connected and one between two nets.
const WITH_PORT: &str = "use std::electrical::Net
use std::passive::*
use std::units::*

module Main() {
  port gnd: Net
  net vcc
  let r1 = Resistor(value: 1kΩ ± 1%)
  let r2 = Resistor(value: 2kΩ ± 1%) { a: vcc, b: gnd }
}
";

/// Where the port tab of the sheet stands.
fn tab(build: &Build) -> (i64, i64) {
    let sheet = Path::root();
    let e = build.elaborated();
    let nets = DesignNets::new(&e.design).with_symbols(&e.symbols);
    let arrangement = build.arrangement(&sheet);
    let laid = arrangement.lay_out(&nets, &sheet);
    let at = laid.sheet.raws.iter().position(|raw| raw.port).unwrap();
    laid.arranged.frames[at].off
}

/// A person who wires clicks pin after pin: what stands at a stated position turns only once no pin of it is left to click,
/// and the ports stay where they were.
#[test]
fn a_resistor_and_the_ports_wait_for_the_next_click() {
    let mut files = project();
    files.insert("src/main.zap".to_owned(), WITH_PORT.to_owned());
    let place = "place(r1, at: (50.8mm, 50.8mm))\nplace(r2, at: (71.12mm, 50.8mm))\n".to_owned();
    files.insert("src/main.sch.zap".to_owned(), place);
    solve(&mut files, "Default");
    let first = drafted(&files, "Default", None);
    let (r1, ports) = (drawn(&first, "")["r1"], tab(&first));
    let half = edited(
        &files,
        "r1 = Resistor(value: 1kΩ ± 1%)",
        "r1 = Resistor(value: 1kΩ ± 1%) { b: gnd }",
    );
    let next = drafted(&half, "Default", None);
    assert!(next.elaborated().elaborated);
    assert_eq!(drawn(&next, "")["r1"], r1);
    assert_eq!(tab(&next), ports);
}
/// An edit that comes before the pins of the last one are written goes by where the symbols are.
#[test]
fn an_arrangement_nobody_wrote_yet_is_kept() {
    let mut files = project();
    solve(&mut files, "Default");
    let root = Path::root();
    let added = edited(
        &files,
        "  let first = Stage()",
        "  let r4 = Resistor(value: 4kΩ ± 1%) { a: a, b: b }\n  let first = Stage()",
    );
    let first = build(&added, "Default", None);
    let seen = drawn(&first, "");
    let wired = edited(&added, "4kΩ ± 1%) { a: a, b: b }", "4kΩ ± 1%) { a: d, b: gnd }");
    let next = build(&wired, "Default", None);
    next.arrange_after(&root, first.arranged_from(&root), first.arrangement(&root));
    assert_eq!(drawn(&next, "")["r4"].0, seen["r4"].0);
}
