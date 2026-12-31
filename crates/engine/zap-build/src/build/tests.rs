use std::sync::Arc;

use zap_base::diag::Diagnostic;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_lang::project::{ProjectWorld, stdlib};

use super::{Build, BuildOptions, Checks};

const PAIR: &str = "use std::units::*
use std::passive::Resistor

module Main {
  net vin
  net vout
  net gnd
  let hi = Resistor(value: 10kΩ ± 1%) { a: vin, b: vout }
  let lo = Resistor(value: 20kΩ ± 1%) { a: vout, b: gnd }
}
";

/// A context whose board one fab makes.
const CONTEXT: (&str, &str) = (
    "src/contexts.zap",
    "use std::fab::JlcpcbStandard2L
use ./main::Main

context Default {
  root: Main()
  target: JlcpcbStandard2L
}
",
);

fn build(main: &str) -> Build {
    build_with(main, &[])
}

fn build_with(main: &str, files: &[(&str, &str)]) -> Build {
    let base = MemoryWorld::builder()
        .file("zap.toml", "[package]\nname = \"pair\"\n")
        .file("src/main.zap", main);
    let base = files
        .iter()
        .fold(base, |w, (path, text)| w.file(*path, *text))
        .build()
        .unwrap();
    let files = ProjectWorld::new(base, stdlib::embedded());
    let root = files
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    Build::new(Arc::new(files), root, BuildOptions::default())
}

fn codes(found: &[Diagnostic]) -> Vec<&str> {
    found.iter().map(|d| d.code.as_str()).collect()
}

#[test]
fn a_build_answers_every_query() {
    let main = PAIR
        .replace("1%)", "1%, package: Chip(I0402))")
        .replace("use std::units::*\n", "use std::units::*\nuse std::package::*\n");
    let build = build(&main);
    assert_eq!(build.name(), "pair");
    let e = build.elaborated();
    assert!(e.elaborated, "{:?}", e.diagnostics);
    let findings = &build.analysis(Checks::All).diagnostics;
    assert!(!findings.iter().any(Diagnostic::is_error), "{findings:#?}");
    assert!(
        build.netlist().contains("vout: hi.b, lo.a"),
        "{}",
        build.netlist()
    );
    assert!(build.kicad_netlist().contains("(ref \"hi\")"));
    assert_eq!(build.layout().board.placements.iter().count(), 2);
    let fab = build.fab(&zap_io::gerber::Options::default()).unwrap();
    assert!(fab.files.iter().any(|f| f.name == "pair-F_Cu.gbr"));
    assert!(
        !fab.diagnostics.iter().any(Diagnostic::is_error),
        "{:?}",
        fab.diagnostics
    );
    assert!(build.kicad_board().contains("(kicad_pcb"));
    assert!(!build.tokens(build.root()).is_empty());
    assert!(build.design().is_some());
    assert_eq!(e.declaring_file("Main").as_deref(), Some("src/main.zap"));
}

/// One module, more ports with other arguments: two components in the model, one name in every output.
#[test]
fn a_module_in_two_shapes_has_one_name() {
    let source = "use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Bar(n: Int) {
  port tap: [Net; n]
  port gnd: Net
  let r: [Resistor; n] = Resistor(value: 1kΩ ± 1%) { a: tap, b: gnd }
}

module Main {
  net gnd
  let one = Bar(n: 1) { gnd: gnd, _: nc }
  let two = Bar(n: 2) { gnd: gnd, _: nc }
}
";
    let build = build(source);
    let e = build.elaborated();
    assert!(
        e.elaborated && !e.diagnostics.has_errors(),
        "{:#?}",
        e.diagnostics
    );
    let names = |of: fn(&zap_model::Instance) -> &str| -> Vec<String> {
        ["one", "two"]
            .iter()
            .filter_map(|p| {
                e.design
                    .instance(&zap_model::Path::parse(p)?)
                    .map(|i| of(i).to_owned())
            })
            .collect()
    };
    assert_eq!(names(|i| &i.def), ["Bar", "Bar#2"]);
    assert_eq!(names(|i| i.type_name()), ["Bar", "Bar"]);
    assert!(!build.kicad_netlist().contains('#'), "{}", build.kicad_netlist());
}

#[test]
fn the_rules_add_to_the_checks_without_a_board() {
    let build = build_with(PAIR, &[CONTEXT]);
    let all = codes(&build.analysis(Checks::All).design_findings);
    assert!(all.contains(&"drc.unrouted"), "{all:?}");
    let mut composed = codes(&build.analysis(Checks::Design).design_findings);
    let rules = build.rule_findings();
    composed.extend(codes(&rules.found));
    assert_eq!(all, composed);
    assert!(codes(&build.analysis(Checks::Program).design_findings).is_empty());
}

/// A zone that comes to nothing says so whatever its area is, and whether or not a fab is named.
#[test]
fn a_zone_without_copper_says_why() {
    let main = PAIR
        .replace("module Main", "board Main")
        .replace("1%)", "1%, package: Chip(I0402))")
        .replace("use std::units::*\n", "use std::units::*\nuse std::package::*\n");
    let zones = [
        ("zone(vin, on: top, area: fits(all, margin: 2mm))", None),
        ("zone(vin, on: top, area: hi.courtyard, connect: solid)", None),
        ("zone(vin, on: bottom, area: fits(all))", Some("board.zone_empty")),
        ("zone(vin, on: top, area: lo.courtyard)", Some("board.zone_empty")),
        (
            "zone(vin, on: top, area: rect(1mm, 1mm, at: (90mm, 0mm)))",
            Some("board.zone_empty"),
        ),
        (
            "zone(vin, on: top, area: rect(1mm, 1mm) & rect(1mm, 1mm, at: (9mm, 0mm)))",
            Some("board.zone_empty"),
        ),
        ("zone(vin, on: custom(\"L9\"))", Some("board.zone_invalid")),
        ("zone(vin, on: inner(1))", Some("layer.region")),
        ("zone(vin, on: silk(top))", Some("layout.layer")),
        (
            "zone(vin, on: top, area: fits(all).offset(1mm))",
            Some("layout.area"),
        ),
    ];
    for (zone, expected) in zones {
        let layout = format!(
            "board_outline(rect(40mm, 20mm))\nplace(hi, at: (-5mm, 0mm))\nplace(lo, at: (5mm, 0mm))\n{zone}\n"
        );
        let own = ("src/main.pcb.zap", &*layout);
        for files in [&[own, CONTEXT][..], &[own]] {
            let build = build_with(&main, files);
            let found = codes(&build.analysis(Checks::All).diagnostics);
            let about = [
                "board.zone_empty",
                "board.zone_invalid",
                "layer.region",
                "layout.layer",
                "layout.area",
            ];
            let said: Vec<&str> = found.iter().copied().filter(|c| about.contains(c)).collect();
            let expected: Vec<&str> = expected.into_iter().collect();
            assert_eq!(said, expected, "{zone}, {} files: {found:?}", files.len());
        }
    }
}

#[test]
fn an_unknown_target_is_reported_before_the_board_is_laid_out() {
    let nobody = CONTEXT.1.replace("JlcpcbStandard2L", "Nobody");
    let build = build_with(PAIR, &[(CONTEXT.0, &nobody)]);
    let found = codes(&build.analysis(Checks::Design).diagnostics);
    assert!(found.contains(&"name.unresolved"), "{found:?}");
    assert!(build.laid_out().is_none());
}

#[test]
fn a_board_laid_out_before_is_taken_over() {
    let first = build(PAIR);
    let next = build(PAIR);
    next.adopt(Arc::clone(first.layout()));
    assert!(Arc::ptr_eq(first.layout(), next.layout()));
}

#[test]
fn a_broken_program_still_has_findings_and_no_design() {
    let build = build("module Main {\n  let r = Nothing()\n");
    assert!(build.analysis(Checks::All).has_errors());
    assert_eq!(build.netlist(), "");
    assert!(build.drc().is_none());
}

const FIXED: &str = "use std::units::*
use std::package::*
use std::passive::Resistor

module Main {
  net a
  net b
  let r = Resistor(value: 10kΩ ± 1%, package: Fixed(\"Odd\")) { a: a, b: b }
}
";

const LAND: &str = "(footprint \"Odd\" (layer \"F.Cu\")
  (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\"))
  (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\")))
";

/// What the fabrication data of `build` has of parts, and the codes of its errors.
fn made(build: &Build) -> (usize, Vec<&'static str>) {
    let setup = build.setup();
    let design = &build.elaborated().design;
    let input = zap_io::gerber::FabInput::new("x", design, &build.layout().board, &setup.footprints);
    let parts = zap_io::gerber::collect(&input).0.parts.len();
    let fab = build.fab(&zap_io::gerber::Options::default()).unwrap();
    let errors = fab.diagnostics.iter().filter(|d| d.is_error());
    (parts, errors.map(|d| d.code.as_str()).collect())
}

#[test]
fn a_footprint_that_is_missing_or_unreadable_is_an_error_in_every_analysis() {
    for (file, says) in [
        (None, "the project has no footprint `Odd`"),
        (Some("(footprint"), "cannot be read"),
    ] {
        let land = file.map(|text| ("footprints/Odd.kicad_mod", text));
        let extra: Vec<_> = [CONTEXT].into_iter().chain(land).collect();
        let build = build_with(FIXED, &extra);
        for checks in [Checks::Footprints, Checks::Design, Checks::Rules, Checks::All] {
            let analysis = build.analysis(checks);
            let found: Vec<&Diagnostic> = analysis
                .diagnostics
                .iter()
                .filter(|d| d.code.as_str().starts_with("footprint."))
                .collect();
            let [one] = found.as_slice() else {
                panic!("{checks:?}: {:#?}", analysis.diagnostics);
            };
            assert!(one.is_error() && one.message.contains(says), "{one:?}");
            assert_eq!(
                (one.code.as_str(), one.path.as_deref()),
                ("footprint.unknown_package", Some("r"))
            );
            assert_eq!(
                build.world().path(one.span.file).unwrap().path.to_string(),
                "src/main.zap"
            );
        }
        assert_eq!(made(&build), (0, vec!["footprint.unknown_package"]));
    }
    let build = build_with(FIXED, &[CONTEXT, ("footprints/Odd.kicad_mod", LAND)]);
    assert!(!build.analysis(Checks::Footprints).has_errors());
    assert_eq!(made(&build), (1, vec![]));
}

#[test]
fn a_part_without_a_package_is_a_design_and_no_board_to_manufacture() {
    let build = build(PAIR);
    assert!(!build.analysis(Checks::All).has_errors());
    assert_eq!(made(&build), (0, vec!["footprint.unspecified"; 2]));
}

#[test]
fn a_waiver_does_not_make_a_footprint() {
    let main = FIXED
        .replace(
            "b: b }\n",
            "b: b }\n  waive(\"footprint.unknown_package\", at: r, because: \"later\")\n",
        )
        .replace(
            "use std::units::*\n",
            "use std::units::*\nuse std::design::waive\n",
        );
    let build = build_with(&main, &[]);
    assert_eq!(made(&build), (0, vec!["footprint.unknown_package"]));
}

/// The board is made of the land patterns that the modules of the design give.
#[test]
fn a_package_module_reaches_the_board() {
    let source = |pitch: &str| {
        format!(
            "use std::units::*
use std::electrical::Net
use std::package::Package

package Land(pitch: Length) -> [layout] {{
  assert pitch >= 1mm because \"the pads touch\"
  footprint(\"Own\")
  pad(\"1\", shape: rect(0.6mm, 0.6mm), at: (-pitch / 2, 0mm))
  pad(\"2\", shape: rect(0.6mm, 0.6mm), at: (pitch / 2, 0mm))
}}

component Part(package: Package = Custom(Land(pitch: {pitch}))) {{
  port a: Net
  port b: Net
}}

module Main {{
  net a
  net b
  let p = Part() {{ a: a, b: b }}
}}
"
        )
    };
    let good = build(&source("3mm"));
    let found = &good.analysis(Checks::Footprints).diagnostics;
    assert!(!found.iter().any(Diagnostic::is_error), "{found:#?}");
    assert_eq!(made(&good), (1, vec![]));
    let resolved = zap_geom::board::resolve(
        &good.elaborated().design,
        &zap_model::Path::parse("p").unwrap(),
        &good.setup().footprints,
    );
    assert_eq!(resolved.footprint.name, "Own");

    // One mistake is one finding, and still nothing is manufactured.
    let refused = build(&source("0.5mm"));
    let found = &refused.analysis(Checks::All).diagnostics;
    let errors: Vec<&str> = found
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code.as_str())
        .collect();
    assert_eq!(errors, ["assert.failed"], "{found:#?}");
    assert_eq!(made(&refused), (0, vec!["footprint.unspecified"]));
}

/// The pads of a fixed footprint go to the pins that the part's map says.
#[test]
fn a_fixed_footprint_keeps_the_pin_map_of_its_part() {
    let main = "use std::electrical::Net
use std::package::{Package, PadId}

component Part(package: Package = Fixed(\"Odd\"), pads: {Pin: PadId} = {a: 2, b: \"1\"}) {
  port a: Net
  port b: Net
}

module Main {
  net x
  net y
  let r = Part() { a: x, b: y }
}
";
    let good = build_with(main, &[("footprints/Odd.kicad_mod", LAND)]);
    let found = &good.analysis(Checks::Footprints).diagnostics;
    assert!(!found.iter().any(Diagnostic::is_error), "{found:#?}");
    let part = zap_model::Path::parse("r").unwrap();
    let resolved = zap_geom::board::resolve(&good.elaborated().design, &part, &good.setup().footprints);
    let pins: Vec<String> = resolved.pins.iter().flatten().map(|p| p.to_string()).collect();
    assert_eq!(pins, ["r.b", "r.a"]);

    let bad = main.replace("a=2", "a=7").replace("a: 2", "a: 7");
    let build = build_with(&bad, &[("footprints/Odd.kicad_mod", LAND)]);
    let found = &build.analysis(Checks::Footprints).diagnostics;
    assert!(found.iter().any(Diagnostic::is_error), "{found:#?}");
}

#[test]
fn the_lock_says_nothing_about_a_module_on_its_own() {
    let lock = "version = 1\n[modules]\n\"code/old.wasm\" = \"00\"\n";
    let main = format!(
        "{PAIR}\nmodule Spare {{\n  net a\n  net b\n  let r = Resistor(value: 1kΩ) {{ a: a, b: b }}\n}}\n"
    );
    let whole = build_with(&main, &[("zap.lock/parts.toml", lock)]);
    let stale = |b: &Build| codes(&b.analysis(Checks::Design).design_findings).contains(&"lock.stale");
    assert!(stale(&whole), "the design names no such module");
    let mut options = whole.options().clone();
    options.module = Some(("src/main.zap".to_owned(), "Spare".to_owned()));
    let alone = Build::new(whole.files().clone(), whole.root(), options);
    assert!(alone.elaborated().elaborated);
    assert!(!stale(&alone));
}

/// A wire between interface values is one bus; where a symbol has no place for one, the wire says so.
#[test]
fn a_stated_wire_that_draws_no_bus_is_found() {
    let main = "use std::units::*
use std::iface::I2C
use std::symbol::Symbol

component Chip() { port i2c: I2C }
component Plug(symbol: Symbol = Connector) { port i2c: I2C }
module Main() {
  net loose: I2C
  let a = Chip()
  let b = Chip()
  let j = Plug()
  connect a.i2c, b.i2c, j.i2c, loose
}
";
    let found = |wires: &str| -> Vec<(String, String)> {
        let b = build_with(main, &[("src/main.sch.zap", wires)]);
        let all = b.analysis(Checks::Design).diagnostics.iter();
        all.filter(|d| d.severity == zap_base::diag::Severity::Error)
            .map(|d| (d.code.as_str().to_owned(), d.message.clone()))
            .collect()
    };
    assert_eq!(found("wire(a.i2c, to: b.i2c)\n"), []);
    assert_eq!(found("wire(a.i2c.sda, to: j.i2c.sda)\n"), []);
    for (wire, end) in [
        ("wire(a.i2c, to: j.i2c)\n", "`j.i2c`"),
        ("wire(j.i2c, to: b.i2c)\n", "`j.i2c`"),
        ("wire(loose, to: b.i2c)\n", "`loose`"),
    ] {
        let found = found(wire);
        let [(code, message)] = found.as_slice() else {
            panic!("{wire}: {found:?}");
        };
        assert_eq!(code, "sch.invalid");
        assert!(message.contains(end), "{message}");
    }
}
