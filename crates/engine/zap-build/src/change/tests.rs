use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::diag::Diagnostic;
use zap_base::world::{MemoryWorld, Root, VPath, World as _};
use zap_lang::project::{ProjectLinks, ProjectWorld, stdlib};

use crate::release::{NoRelease, Release, Releases};
use crate::{Build, BuildOptions, Checks};

const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Pair {
  port x: Net
  port y: Net
  net m
  let up = Resistor(value: 4.7kΩ ± 1%) { a: x, b: m }
  let down = Resistor(value: 4.7kΩ ± 1%) { a: m, b: y }
}

board Main() {
  net a
  net b
  net c
  let r1 = Resistor(value: 1kΩ ± 1%) { a: a, b: b }
  let r2 = Resistor(value: 1kΩ ± 1%) { a: b, b: c }
  let r3 = Resistor(value: 1kΩ ± 1%) { a: c, b: a }
  let pair = Pair() { x: a, y: b }
}
";

const LAYOUT: &str = "board_outline(rect(40mm, 30mm))
place(r1, at: (-12mm, 0mm))
place(r2, at: (12mm, 0mm))
place(r3, at: (0mm, 8mm))
place(pair.up, at: (0mm, -8mm))
place(pair.down, at: (6mm, -8mm))
";

const DESIGNATORS: &str = "zap.lock/designators/Main.print.toml";

const NUMBERS: &str = "solver = \"designators\"
version = 1

[[pinned]]
used_by = [\"Series\"]
inputs = \"0\"

[pinned.high]
R = 5

[pinned.items]
r1 = { asked = \"R\", result = \"R1\" }
r2 = { asked = \"R\", result = \"R2\" }
r3 = { asked = \"R\", result = \"R3\" }
\"pair.down\" = { asked = \"R\", result = \"R4\" }
\"pair.up\" = { asked = \"R\", result = \"R5\" }
";

const SELECT: &str = "zap.lock/select/Main.toml";

const PARTS: &str = "solver = \"select\"
version = 1

[[pinned]]
used_by = [\"Series\"]
inputs = \"0\"

[pinned.items.r1.result]
def = \"Resistor\"
origin = \"family\"
manufacturer = \"Yageo\"
mpn = \"RC0603FR-071KL\"
reason = \"cheapest\"

[pinned.items.r1.result.offer]
distributor = \"Lcsc\"
sku = \"C22548\"
currency = \"USD\"
unit_price = \"0.001\"
";

type Texts = BTreeMap<String, String>;

fn project(allow: &str) -> Texts {
    let contexts = format!(
        "use std::build::*\nuse ./main::Main\ncontext Default {{ root: Main() }}\n\
         context Series extends Default {{\n  base: release(\"v1\")\n  allow: {allow}\n}}\n"
    );
    [
        ("zap.toml", "[package]\nname = \"p\"\n"),
        ("src/main.zap", MAIN),
        ("src/main.pcb.zap", LAYOUT),
        ("src/contexts.zap", &contexts),
        (DESIGNATORS, NUMBERS),
        (SELECT, PARTS),
    ]
    .map(|(path, text)| (path.to_owned(), text.to_owned()))
    .into()
}

fn world(files: &Texts) -> ProjectWorld<MemoryWorld> {
    let mut builder = MemoryWorld::builder();
    for (path, text) in files {
        builder = builder.file(path.clone(), text.clone());
    }
    ProjectWorld::new(builder.build().unwrap(), stdlib::embedded())
}

/// One release, `v1`.
#[derive(Debug)]
struct One(Arc<Release>);

impl Releases for One {
    fn release(&self, tag: &str) -> Result<Arc<Release>, NoRelease> {
        match tag {
            "v1" => Ok(Arc::clone(&self.0)),
            _ => Err(NoRelease::UnknownTag),
        }
    }
}

fn releases(files: &Texts) -> Arc<dyn Releases> {
    let release = Release::new(Arc::new(world(files)), ProjectLinks::default(), "p".to_owned());
    Arc::new(One(Arc::new(release)))
}

fn build(files: &Texts, releases: Option<Arc<dyn Releases>>) -> Build {
    let world = world(files);
    let root = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    let options = BuildOptions {
        context: Some("Series".to_owned()),
        releases,
        ..BuildOptions::default()
    };
    let build = Build::new(Arc::new(world), root, options);
    let e = build.elaborated();
    assert!(
        e.elaborated && !e.diagnostics.has_errors(),
        "{:#?}",
        e.diagnostics
    );
    build
}

/// `files` with `from` in the file at `path` replaced.
fn with(files: &Texts, path: &str, from: &str, to: &str) -> Texts {
    let mut files = files.clone();
    let text = files.get_mut(path).unwrap();
    assert!(text.contains(from), "`{from}` in {path}");
    *text = text.replace(from, to);
    files
}

fn main_with(files: &Texts, from: &str, to: &str) -> Texts {
    with(files, "src/main.zap", from, to)
}

fn found(old: &Texts, new: &Texts) -> Vec<Diagnostic> {
    build(new, Some(releases(old))).change_findings()
}

/// The instances with too large a change.
fn changed(old: &Texts, new: &Texts) -> Vec<String> {
    let found = found(old, new);
    assert!(found.iter().all(|d| d.code == super::CHANGE_CLASS), "{found:#?}");
    found.into_iter().map(|d| d.path.unwrap()).collect()
}

const CLASSES: [&str; 5] = ["Frozen", "Sourcing", "Value", "Geometry", "Structural"];

/// Checks that `change` is refused at `at` by every class below `class` and by no other.
fn is_of_class(class: &str, at: &[&str], change: impl Fn(&Texts) -> Texts) {
    let least = CLASSES.iter().position(|c| *c == class).unwrap();
    for (i, allow) in CLASSES.iter().enumerate() {
        let old = project(allow);
        let expected = if i < least { at } else { &[] };
        assert_eq!(
            changed(&old, &change(&old)),
            expected,
            "a {class} change under {allow}"
        );
    }
}

#[test]
fn nothing_changed_is_no_finding() {
    let files = project("Frozen");
    let same = main_with(&files, "board Main() {", "// said better\nboard Main() {");
    assert_eq!(changed(&files, &same), [""; 0]);
}

#[test]
fn another_supplier_of_the_same_part_is_sourcing() {
    is_of_class("Sourcing", &["r1"], |f| {
        let f = with(f, SELECT, "C22548", "603-RC0603FR-071KL");
        with(&f, SELECT, "Lcsc", "Mouser")
    });
}

#[test]
fn another_part_on_the_same_land_pattern_is_a_value() {
    is_of_class("Value", &["r2"], |f| {
        main_with(f, "r2 = Resistor(value: 1kΩ", "r2 = Resistor(value: 2.2kΩ")
    });
    is_of_class("Value", &["r1"], |f| with(f, SELECT, "Yageo", "Uniroyal"));
}

#[test]
fn a_position_the_outline_and_a_footprint_are_geometry() {
    is_of_class("Geometry", &["r2"], |f| {
        with(f, "src/main.pcb.zap", "(12mm, 0mm)", "(12mm, 3mm)")
    });
    is_of_class("Geometry", &[""], |f| {
        with(f, "src/main.pcb.zap", "40mm, 30mm", "42mm, 30mm")
    });
}

#[test]
fn a_footprint_is_geometry_and_other_pin_names_are_not() {
    let import = "use std::passive::Resistor";
    let of = |f: &Texts| main_with(f, import, &format!("{import}\nuse std::package::*"));
    let r2 = "r2 = Resistor(value: 1kΩ ± 1%";
    is_of_class("Geometry", &["r2"], |f| {
        main_with(&of(f), r2, &format!("{r2}, package: Chip(I0402)"))
    });

    // Two components on one land pattern: what counts is which pad is on which net.
    let parts = "component Old(package: Package = Sot23(3)) { port base: Net; port emitter: Net; port collector: Net }
component New(package: Package = Sot23(3)) { port b: Net; port e: Net; port c: Net }

board Main() {";
    let with_part = |allow: &str, part: &str| {
        let files = main_with(&of(&project(allow)), "board Main() {", parts);
        main_with(&files, "  let pair =", &format!("  let q = {part}\n  let pair ="))
    };
    let old = "Old() { base: a, emitter: b, collector: c }";
    let swapped = "New() { b: b, e: a, c: c }";
    for (allow, new, expected) in [
        ("Value", "New() { b: a, e: b, c: c }", None),
        ("Sourcing", "New() { b: a, e: b, c: c }", Some("q")),
        ("Geometry", swapped, Some("q")),
    ] {
        let found = changed(&with_part(allow, old), &with_part(allow, new));
        assert_eq!(found.first().map(String::as_str), expected, "{allow}: {new}");
    }
}

#[test]
fn instances_and_connections_are_structural() {
    is_of_class("Structural", &["r4"], |f| {
        main_with(
            f,
            "  let pair =",
            "  let r4 = Resistor(value: 1kΩ ± 1%) { a: a, b: b }\n  let pair =",
        )
    });
    is_of_class("Structural", &["r3"], |f| {
        main_with(f, "{ a: c, b: a }", "{ a: c, b: b }")
    });
}

#[test]
fn what_is_gone_is_told_where_it_was() {
    let new = project("Geometry");
    let more = "  let spare = Resistor(value: 1kΩ ± 1%) { a: x, b: y }\n  let up =";
    let old = main_with(&new, "  let up =", more);
    let found = found(&old, &new);
    let [one] = &found[..] else { panic!("{found:#?}") };
    assert_eq!(one.path.as_deref(), Some("pair"));
    assert!(one.message.contains("`pair.spare` is gone"), "{}", one.message);
}

#[test]
fn a_finding_stands_at_the_let_and_says_what_changed() {
    let old = project("Sourcing");
    let new = main_with(&old, "r2 = Resistor(value: 1kΩ", "r2 = Resistor(value: 2.2kΩ");
    let found = found(&old, &new);
    let [one] = &found[..] else { panic!("{found:#?}") };
    assert!(one.is_error());
    let text = &new["src/main.zap"];
    let line = text[..one.span.start as usize].matches('\n').count();
    assert!(text.lines().nth(line).unwrap().contains("let r2"), "{line}");
    assert!(
        one.message.contains("value was") && one.message.contains("2.2"),
        "{}",
        one.message
    );
    assert!(one.hints[0].contains("`allow: Value`"), "{:?}", one.hints);
}

#[test]
fn the_strictest_class_wins_below_its_subject() {
    let old = project("Structural");
    let import = "use std::passive::Resistor";
    let limited = main_with(&old, import, &format!("{import}\nuse std::design::*"));
    let limited = main_with(&limited, "  net m\n", "  net m\n  allow(up, Value)\n");
    let pair = "  let pair = Pair() { x: a, y: b }\n";
    let limited = main_with(&limited, pair, &format!("{pair}  allow(pair, Frozen)\n"));
    assert_eq!(changed(&old, &limited), [""; 0], "the limit itself is no change");
    // Both parts of the module and one beside it.
    let new = main_with(&limited, "value: 4.7kΩ", "value: 10kΩ");
    let new = main_with(&new, "r1 = Resistor(value: 1kΩ", "r1 = Resistor(value: 3kΩ");
    let told = found(&old, &new);
    let paths: Vec<_> = told.iter().filter_map(|d| d.path.as_deref()).collect();
    assert_eq!(paths, ["pair.down", "pair.up"]);
    for one in &told {
        assert!(one.labels[0].message.contains("`Frozen`"), "{one:#?}");
    }

    // A wider class inside a stricter context changes nothing.
    let strict = |files: &Texts| with(files, "src/contexts.zap", "allow: Structural", "allow: Frozen");
    let wide = main_with(&strict(&new), "  allow(pair, Frozen)\n", "");
    assert_eq!(changed(&strict(&old), &wide), ["pair.down", "pair.up", "r1"]);
}

#[test]
fn a_moved_instance_is_the_same_one() {
    let old = project("Frozen");
    let new = main_with(&old, "let r2 =", "moved r2 -> load\n  let load =");
    let new = with(&new, "src/main.pcb.zap", "place(r2,", "place(load,");
    assert_eq!(changed(&old, &new), [""; 0]);
    // While the release has the old path, the statement is not done.
    let build = build(&new, Some(releases(&old)));
    let codes = |d: &Diagnostic| d.code.as_str() == "moved.stale";
    assert!(!build.analysis(Checks::Design).diagnostics.iter().any(codes));

    let lost = main_with(&new, "moved r2 -> load\n  ", "");
    assert_eq!(changed(&old, &lost), ["", "load"]);
}

#[test]
fn a_module_whose_parts_all_changed_gets_one_finding() {
    let old = project("Value");
    let shifted = [
        "(-12mm, 0mm)",
        "(12mm, 0mm)",
        "(0mm, 8mm)",
        "(0mm, -8mm)",
        "(6mm, -8mm)",
    ]
    .into_iter()
    .fold(old.clone(), |f, at| {
        let to = at.replace("mm)", ".5mm)");
        with(&f, "src/main.pcb.zap", at, &to)
    });
    let found = found(&old, &shifted);
    let [one] = &found[..] else { panic!("{found:#?}") };
    assert!(one.message.contains("all 5 parts"), "{}", one.message);
}

#[test]
fn copper_belongs_to_the_module_its_net_is_in() {
    let mut old = project("Structural");
    old.get_mut("src/main.pcb.zap").unwrap().push_str("route(all)\n");
    let old = main_with(
        &old,
        "use std::passive::Resistor",
        "use std::passive::Resistor\nuse std::design::*",
    );
    let old = main_with(
        &old,
        "let pair = Pair() { x: a, y: b }",
        "let pair = Pair() { x: a, y: b }\n  allow(pair, Value)",
    );
    let new = with(&old, "src/main.pcb.zap", "(6mm, -8mm)", "(7mm, -8mm)");
    let found = found(&old, &new);
    let paths: Vec<_> = found.iter().filter_map(|d| d.path.as_deref()).collect();
    assert_eq!(paths, ["pair", "pair.down"], "{found:#?}");
    assert!(
        found[0].message.contains("the copper of `pair.m`"),
        "{}",
        found[0].message
    );
}

#[test]
fn a_release_that_is_not_there_is_told_at_the_base() {
    let files = project("Structural");
    let told = |build: &Build| {
        let found = build.change_findings();
        let [one] = &found[..] else { panic!("{found:#?}") };
        assert_eq!(one.code, super::NO_RELEASE);
        assert!(one.is_error());
        let text = &files["src/contexts.zap"];
        let at = &text[one.span.start as usize..one.span.end as usize];
        assert!(at.contains("release("), "{at}");
        one.message.clone()
    };
    assert!(told(&build(&files, None)).contains("no Git repository"));

    let other = with(&files, "src/contexts.zap", "release(\"v1\")", "release(\"v9\")");
    let found = found(&files, &other);
    assert_eq!(found.len(), 1);
    assert!(found[0].message.contains("there is no release `v9`"));

    let without = with(&files, "src/contexts.zap", "context Series", "context Pilot");
    assert!(told(&build(&files, Some(releases(&without)))).contains("no context `Series`"));

    let broken = main_with(&files, "Resistor(value: 1kΩ ± 1%) { a: a, b: b }", "Nothing()");
    assert!(told(&build(&files, Some(releases(&broken)))).contains("does not build"));
}

#[test]
fn the_findings_are_part_of_the_whole_check_and_can_be_waited_for() {
    let old = project("Frozen");
    let new = main_with(&old, "r2 = Resistor(value: 1kΩ", "r2 = Resistor(value: 2.2kΩ");
    let build = build(&new, Some(releases(&old)));
    let has = |found: &[Diagnostic]| found.iter().any(|d| d.code == super::CHANGE_CLASS);
    assert!(build.checks_board());
    assert!(has(&build.analysis(Checks::All).diagnostics));
    assert!(!has(&build.analysis(Checks::Design).diagnostics));
    assert!(has(&build.rule_findings().found));
}
