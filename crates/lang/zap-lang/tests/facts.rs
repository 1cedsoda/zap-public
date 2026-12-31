// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What the facts of designs become for the tools: every design of `spec/corpus` in the design model.

use std::path::Path;

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_geom::footprint::Options;
use zap_lang::facts::{Lowered, lower};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::{Checked, DefId, check, query};
use zap_test::{CASE_PATH, discover};

fn checked(files: &[(&str, &str)]) -> Checked {
    let mut builder = MemoryWorld::builder();
    for (path, text) in files {
        builder = builder.file((*path).to_owned(), (*text).to_owned());
    }
    let world = ProjectWorld::new(builder.build().expect("a world"), embedded());
    let path = VPath::new(CASE_PATH).expect("a path");
    let root = world.resolve(&Root::Project, &path).expect("a file");
    check(&world, root, &ProjectLinks::default())
}

/// Every corpus case with a root, lowered.
fn each(mut f: impl FnMut(&str, &query::world::World<'_>, &query::design::Design, &Lowered)) {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let mut seen = 0;
    for file in discover(&corpus).0 {
        for case in &file.cases {
            let checked = checked(&case.all_files());
            let w = query::world::World::new(&checked);
            let Some(design) = query::design::build(&w) else {
                continue;
            };
            seen += 1;
            f(
                &format!("{}::{}", file.stem(), case.name),
                &w,
                &design,
                &lower(&w, &design, &Options::default(), None),
            );
        }
    }
    assert!(seen > 100, "only {seen} cases have a design");
}

#[test]
fn stated_copper_and_markings_keep_their_frame_and_place() {
    let main = "use std::units::*\nuse std::electrical::Net\n\
                module Coil() { port a: Net }\n\
                board Main() {\n  net a\n  let c = Coil() { a: a }\n}\n";
    let coil = "copper(a, on: bottom, shape: rect(1mm, 1mm))\n";
    let board = "board_outline(rect(40mm, 30mm))\n\
                 copper(a, on: top, shape: rect(2mm, 2mm, at: (3mm, 0mm)))\n\
                 let logo = marking(silk(bottom), shape: rect(1mm, 4mm))\n\
                 place(c, at: (5mm, 0mm))\n";
    // The layout file of a file speaks for its last module, the board; the coil states its copper itself.
    let main = main.replace("port a: Net }", &format!("port a: Net\n  {coil}}}"));
    let main = main.replace(
        "use std::electrical::Net\n",
        "use std::electrical::Net\nuse std::layout::*\nuse std::geometry::*\n",
    );
    let checked = checked(&[
        (CASE_PATH, &main),
        (&CASE_PATH.replace(".zap", ".pcb.zap"), board),
    ]);
    let w = query::world::World::new(&checked);
    let design = query::design::build(&w).expect("a design");
    let lowered = lower(&w, &design, &Options::default(), None);
    let layout = &lowered.layout;
    // A marking stands before copper, and each kind in the order of the instances.
    let [logo, copper @ ..] = layout.artwork.as_slice() else {
        panic!("no artwork: {:?}", lowered.diagnostics);
    };
    let shapes = copper.iter().map(|s| {
        let net = s.net.as_ref().map(ToString::to_string);
        format!("{net:?} in `{}` {:?} {}", s.instance, s.layer, s.contours.len())
    });
    assert_eq!(
        shapes.collect::<Vec<_>>(),
        [
            "Some(\"a\") in `` Copper(Top) 1",
            "Some(\"a\") in `c` Copper(Bottom) 1"
        ],
        "{:?}",
        lowered.diagnostics
    );
    let silk = zap_model::ArtworkLayer::Side {
        kind: zap_model::ArtworkKind::Silk,
        bottom: true,
    };
    assert_eq!(logo.layer, silk);
    let at = |span: zap_base::diag::Span| &board[span.start as usize..span.end as usize];
    assert!(at(copper[0].span).starts_with("copper(a, on: top"));
    assert!(at(logo.span).contains("silk(bottom)"));
}

#[test]
fn a_route_takes_its_nets_in_every_way_a_set_is_named() {
    let main = "use std::units::*\nuse std::electrical::Net\nuse std::passive::Resistor\n\
                module Channel() {\n  port gnd: Net\n  net anode\n  net cathode\n  \
                let r = Resistor(value: 1kΩ) { a: anode, b: cathode }\n  \
                let s = Resistor(value: 1kΩ) { a: cathode, b: gnd }\n}\n\
                board Main() {\n  net gnd\n  let ch: [Channel; 2] = Channel() { gnd: gnd }\n}\n";
    let of = |nets: &str| {
        let board = format!("board_outline(rect(40mm, 30mm))\nroute({nets}, width: 0.8mm)\n");
        let checked = checked(&[
            (CASE_PATH, main),
            (&CASE_PATH.replace(".zap", ".pcb.zap"), &board),
        ]);
        let found: Vec<&str> = checked.diagnostics.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(found, Vec::<&str>::new(), "{nets}");
        let w = query::world::World::new(&checked);
        let design = query::design::build(&w).expect("a design");
        let lowered = lower(&w, &design, &Options::default(), None);
        let routes = lowered.layout.autoroutes.iter();
        let mut nets: Vec<String> = routes.filter_map(|r| Some(r.net.as_ref()?.to_string())).collect();
        nets.sort();
        nets.join(", ")
    };
    let both = "ch[0].anode, ch[0].cathode, ch[1].anode, ch[1].cathode";
    for nets in [
        "ch.anode + ch.cathode",
        "[ch.anode, ch.cathode]",
        "[ch[0].anode, ch.cathode, ch[1].anode]",
        "[[ch.anode], [ch.cathode]]",
    ] {
        assert_eq!(of(nets), both, "{nets}");
    }
    assert_eq!(of("[ch.anode, gnd]"), "ch[0].anode, ch[1].anode, gnd");
}

/// An interface that is written where it is connected gives its nets no second name, and no two nets the same one.
#[test]
fn the_nets_of_interfaces_written_in_place_are_those_they_were_given() {
    const HEAD: &str = "\
use std::electrical::Net
interface Wire { net a; net b }
component Dual() { port ch: [Wire; 2] }
module Main() {
  net p1
  net n1
  net p2
  net n2
";
    for body in [
        "  let d = Dual() { ch: [Wire { a: p1, b: n1 }, Wire { a: p2, b: n2 }] }\n}\n",
        "  let d = Dual() {}\n  connect d.ch[0], Wire { a: p1, b: n1 }\n  connect d.ch[1], Wire { a: p2, b: n2 }\n}\n",
        "  let w = [Wire { a: p1, b: n1 }, Wire { a: p2, b: n2 }]\n  let d = Dual() { ch: w }\n}\n",
    ] {
        let checked = checked(&[(CASE_PATH, &format!("{HEAD}{body}"))]);
        let w = query::world::World::new(&checked);
        let design = query::design::build(&w).expect("a design");
        let mut names: Vec<String> = design.nets.iter().map(|n| n.name.to_string()).collect();
        names.sort();
        assert_eq!(names, ["n1", "n2", "p1", "p2"], "{body}");
        let lowered = lower(&w, &design, &Options::default(), None);
        assert!(lowered.refused.is_none(), "{body}: {:?}", lowered.refused);
        let text = lowered.design.netlist().to_text();
        assert!(
            text.lines().any(|l| l.contains("d.ch[1].a") && l.contains("p2")),
            "{text}"
        );
    }
}

#[test]
fn the_model_takes_every_design_and_has_its_nets() {
    let mut wrong = Vec::new();
    each(|name, w, design, lowered| {
        if let Some(error) = &lowered.refused {
            wrong.push(format!("{name}: {error}"));
        }
        // Of a module that is not found there is no component.
        let known = design
            .instances
            .iter()
            .filter(|i| i.fragment.module != DefId::NONE);
        assert_eq!(
            lowered.design.instances().len(),
            known.count(),
            "{name}: {:?}",
            lowered.refused
        );
        // The model lists the keys of an enum by name, and no pin that is deliberately open.
        let pins = |text: &str| -> Vec<Vec<String>> {
            // The model writes the step of a transform as a key.
            let text = text.replace("[\"#", "#").replace("\"]", "");
            // A key with two parts, as `board[(0, 1)]`, has a comma that parts no pins.
            let mut depth = 0;
            let is_kept = |c: &char| {
                depth += i32::from(*c == '(') - i32::from(*c == ')');
                *c != ' ' || depth == 0
            };
            let text: String = text.chars().filter(is_kept).collect();
            let mut nets = Vec::new();
            for (_, pins) in text.lines().filter_map(|l| l.split_once(": ")) {
                let mut pins: Vec<String> = pins.split(", ").map(str::to_owned).collect();
                pins.sort();
                nets.extend((pins.len() > 1).then_some(pins));
            }
            nets.sort();
            nets
        };
        let model = lowered.design.netlist().to_text();
        let own = design.netlist(w, None);
        if pins(&model) != pins(&own) {
            wrong.push(format!("{name}: the model joins\n{model}the design\n{own}"));
        }
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
