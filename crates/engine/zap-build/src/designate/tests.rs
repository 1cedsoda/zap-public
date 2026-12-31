use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_lang::project::{ProjectWorld, stdlib};
use zap_solvers::board::pinned::{Solve, Wanted};

use crate::pins::PinWrite;
use crate::{Build, BuildOptions, Checks};

/// Two designs on one panel, as `docs/19` "Panels with two designs" has them, with a point of the panel itself.
const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::design::designate
use std::geometry::grid
use std::passive::{Resistor, TestPoint}

board Main(pro: Bool = false) {
  net a
  net b
  let r_b = Resistor(value: 1kΩ) { a: a, b: b }
  let r_c = Resistor(value: 2kΩ) { a: a, b: b }
  when pro { let r_pro = Resistor(value: 3kΩ) { a: a, b: b } }
}

board Tag() {
  net a
  net b
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let t = TestPoint() { p: a }
}

panel Array(of: [module], array: (Int, Int)) {
  net tool
  let t = TestPoint() { p: tool }
  let board: {keys(grid(pitch: (1mm, 1mm), n: array)): module} = of[rem(index[0], of.len)]()
}
";

const CONTEXTS: &str = "use std::build::*
use std::design::designate
use ./main::{Main, Tag, Array}
context Default { root: Main() }
context Run extends Default {
  root: Array(of: [Main, Tag], array: (2, 2))
  designators: Designators {
    print: scope(of: board, policy: locked),
    assembly: scope(of: panel, policy: prefix_board(\"{board}{copy}-{print}\")),
  }
}
context Same extends Default { root: Array(of: [Main, Tag], array: (2, 2)) }
";

type Files = BTreeMap<String, String>;

fn files(main: &str, contexts: &str) -> Files {
    [
        ("zap.toml", "[package]\nname = \"three\"\n"),
        ("src/main.zap", main),
        ("src/contexts.zap", contexts),
    ]
    .map(|(path, text)| (path.to_owned(), text.to_owned()))
    .into()
}

fn build(files: &Files, context: &str, designators: Option<Wanted>) -> Build {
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
            designators,
            ..Solve::default()
        },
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

fn keep(files: &mut Files, context: &str) -> Vec<String> {
    let writes = build(files, context, Some(Wanted::default())).designator_writes();
    let paths = writes.iter().map(|w| w.path.clone()).collect();
    files.extend(writes.into_iter().map(|PinWrite { path, text }| (path, text)));
    paths
}

/// Every part with its printed and its assembly designator.
fn shown(files: &Files, context: &str) -> Vec<String> {
    let build = build(files, context, None);
    let numbering = build.designators();
    assert_eq!(numbering.findings, [], "{context}");
    let all = numbering.references();
    all.map(|r| format!("{} {} {}", r.path, r.print, r.assembly))
        .collect()
}

fn codes(files: &Files, context: &str) -> Vec<String> {
    let build = build(files, context, None);
    let found = &build.analysis(Checks::Design).diagnostics;
    let codes = found.iter().map(|d| d.code.as_str().to_owned());
    // What a context leaves unused is not about its numbers.
    let other = |c: &String| c == "connect.dangling" || c.starts_with("lint.");
    codes.filter(|c| !other(c)).collect()
}

const PANEL: [&str; 9] = [
    "board[(0, 0)].r_b R1 A1-R1",
    "board[(0, 0)].r_c R2 A1-R2",
    "board[(0, 1)].r_b R1 A2-R1",
    "board[(0, 1)].r_c R2 A2-R2",
    "board[(1, 0)].r R1 B1-R1",
    "board[(1, 0)].t TP1 B1-TP1",
    "board[(1, 1)].r R1 B2-R1",
    "board[(1, 1)].t TP1 B2-TP1",
    "t TP1 TP1",
];

#[test]
fn boards_on_a_panel_are_printed_alike_and_told_apart_by_the_assembler() {
    let unlocked = CONTEXTS.replace("policy: locked", "policy: path_order");
    let mut files = files(MAIN, &unlocked);
    assert_eq!(shown(&files, "Run"), PANEL);
    let paths = keep(&mut files, "Run");
    let want = ["Array.assembly.marks", "Array.print", "Main.print", "Tag.print"];
    assert_eq!(paths, want.map(|p| format!("zap.lock/designators/{p}.toml")));
    // Both copies use one result.
    let main = &files["zap.lock/designators/Main.print.toml"];
    assert_eq!(main.matches("[[pinned]]").count(), 1);
    assert!(
        main.contains("used_by = [\"Run:board[(0, 0)]\", \"Run:board[(0, 1)]\"]"),
        "{main}"
    );
    assert!(keep(&mut files, "Run").is_empty());
    let csv = build(&files, "Run", None).designators().csv();
    assert_eq!(csv.lines().next(), Some("Path,Board,Copy,Print,Assembly"));
    assert!(csv.contains("\n\"board[(1, 1)].r\",Tag,2,R1,B2-R1\n"), "{csv}");
    assert!(csv.ends_with("\nt,,,TP1,TP1\n"), "{csv}");
}

#[test]
fn a_board_alone_and_on_a_panel_has_the_same_numbers() {
    // The board got its numbers in another order than a fresh numbering would give: `r_a` came last.
    let mut files = files(MAIN, CONTEXTS);
    keep(&mut files, "Default");
    let grown = MAIN.replace(
        "  let r_b =",
        "  let r_a = Resistor(value: 1kΩ) { a: a, b: b }\n  let r_b =",
    );
    files.insert("src/main.zap".to_owned(), grown);
    let alone = ["r_a R3 R3", "r_b R1 R1", "r_c R2 R2"];
    assert_eq!(shown(&files, "Default"), alone);
    // The panel only takes what is pinned.
    let codes = codes(&files, "Run");
    assert!(codes.iter().any(|c| c == "designator.unlocked"), "{codes:?}");
    keep(&mut files, "Default");
    let unlocked = files["src/contexts.zap"].replace("policy: locked", "policy: path_order");
    let mut open = files.clone();
    open.insert("src/contexts.zap".to_owned(), unlocked);
    keep(&mut open, "Run");
    open.insert("src/contexts.zap".to_owned(), CONTEXTS.to_owned());
    let panel = shown(&open, "Run");
    assert_eq!(panel[0], "board[(0, 0)].r_a R3 A1-R3");
    assert_eq!(panel[4], "board[(0, 1)].r_b R1 A2-R1");
}

#[test]
fn a_parts_list_that_cannot_tell_parts_apart_is_refused() {
    let files = files(MAIN, CONTEXTS);
    let clash = build(&files, "Same", None).assembly_clash().unwrap();
    assert_eq!(clash.code, super::DUPLICATE);
    assert!(
        clash
            .message
            .contains("`board[(0, 0)].r_b` and `board[(0, 1)].r_b` are both `R1`"),
        "{}",
        clash.message
    );
    assert_eq!(codes(&files, "Same"), Vec::<String>::new());
    assert!(build(&files, "Default", None).assembly_clash().is_none());
}

#[test]
fn a_module_on_its_own_has_provisional_numbers_until_its_board_pins_them() {
    let alone = |files: &Files| {
        let project = build(files, "Default", None);
        assert!(!project.designators().print.is_provisional());
        let options = BuildOptions {
            context: None,
            module: Some(("src/main.zap".to_owned(), "Main".to_owned())),
            ..BuildOptions::default()
        };
        let alone = Build::new(project.files().clone(), project.root(), options);
        let all = alone.designators();
        assert_eq!(all.print.len(), 2);
        assert_eq!(all.print, all.assembly);
        all.print.is_provisional()
    };
    let mut files = files(MAIN, CONTEXTS);
    assert!(alone(&files));
    keep(&mut files, "Default");
    assert!(!alone(&files));
}

#[test]
fn moved_carries_the_number_of_a_part_and_of_a_board() {
    let mut files = files(MAIN, &CONTEXTS.replace("policy: locked", "policy: path_order"));
    keep(&mut files, "Run");
    let main = MAIN
        .replace("let r_b =", "moved r_b -> r_z\n  let r_z =")
        .replace("let board: {", "moved board[(0, 0)] -> card[(0, 0)]\n  moved board[(0, 1)] -> card[(0, 1)]\n  moved board[(1, 0)] -> card[(1, 0)]\n  moved board[(1, 1)] -> card[(1, 1)]\n  let card: {");
    files.insert("src/main.zap".to_owned(), main);
    let now = shown(&files, "Run");
    assert_eq!(now[1], "card[(0, 0)].r_z R1 A1-R1", "{now:?}");
    assert_eq!(now[2], "card[(0, 1)].r_c R2 A2-R2", "{now:?}");
    assert!(!codes(&files, "Run").iter().any(|c| c == "moved.stale"));
    keep(&mut files, "Run");
    assert_eq!(shown(&files, "Run"), now);
    assert!(codes(&files, "Run").iter().any(|c| c == "moved.stale"));
}

#[test]
fn designate_counts_where_its_module_is_the_scope() {
    let main = MAIN
        .replace("  when pro", "  designate(r_b, \"R7\")\n  when pro")
        .replace("  net tool\n", "  net tool\n  designate(t, \"FID9\")\n");
    let contexts = format!(
        "{}context Whole extends Default {{ root: Array(of: [Main], array: (1, 1))
  designators: Designators {{ print: scope(of: root) }}
}}
context Fixed extends Default {{ designate(r_c, \"R9\") }}
",
        CONTEXTS.replace("policy: locked", "policy: path_order")
    );
    let files = files(&main, &contexts);
    assert_eq!(shown(&files, "Default"), ["r_b R7 R7", "r_c R1 R1"]);
    assert_eq!(shown(&files, "Fixed"), ["r_b R7 R7", "r_c R9 R9"]);
    // The scope is the whole build: only what its module says counts.
    let whole = shown(&files, "Whole");
    assert_eq!(
        whole,
        [
            "board[(0, 0)].r_b R1 R1",
            "board[(0, 0)].r_c R2 R2",
            "t FID9 FID9"
        ]
    );
    assert_eq!(shown(&files, "Run")[0], "board[(0, 0)].r_b R7 A1-R7");
}

#[test]
fn two_texts_for_one_part_contradict() {
    let contexts = format!("{CONTEXTS}context Other extends Default {{ designate(r_b, \"R8\") }}\n");
    let files = files(
        &MAIN.replace("  when pro", "  designate(r_b, \"R7\")\n  when pro"),
        &contexts,
    );
    assert!(codes(&files, "Other").contains(&"fact.conflict".to_owned()));
}

const CHANNELS: &str = "use std::units::*
use std::electrical::Net
use std::passive::{Capacitor, Resistor}

module Channel() {
  port a: Net
  port b: Net
  let r_x = Resistor(value: 1kΩ) { a: a, b: b }
  let r_y = Resistor(value: 1kΩ) { a: a, b: b }
}

board Main() {
  net a
  net b
  let ch: [Channel; 3] = Channel() { a: a, b: b }
  let r_z = Resistor(value: 1kΩ) { a: a, b: b }
}
";

#[test]
fn channels_number_their_insides_alike() {
    let contexts = |print: &str| {
        format!(
            "use std::build::*
use ./main::{{Main, Channel}}
context Default {{
  root: Main()
  designators: Designators {{ print: {print} }}
}}
"
        )
    };
    let each = files(CHANNELS, &contexts("scope(of: each(Channel))"));
    let shown_each = shown(&each, "Default");
    assert_eq!(shown_each[2..4], ["ch[1].r_x R1 R1", "ch[1].r_y R2 R2"]);
    let mut hundreds = files(CHANNELS, &contexts("scope(of: board, policy: hundreds(Channel))"));
    let want = [
        "ch[0].r_x R101 R101",
        "ch[0].r_y R102 R102",
        "ch[1].r_x R201 R201",
        "ch[1].r_y R202 R202",
        "ch[2].r_x R301 R301",
        "ch[2].r_y R302 R302",
        "r_z R1 R1",
    ];
    assert_eq!(shown(&hundreds, "Default"), want);
    keep(&mut hundreds, "Default");
    let grown = CHANNELS
        .replace(
            "  let r_x =",
            "  let r_a = Resistor(value: 1kΩ) { a: a, b: b }\n  let r_x =",
        )
        .replace("[Channel; 3]", "[Channel; 4]");
    hundreds.insert("src/main.zap".to_owned(), grown);
    let now = shown(&hundreds, "Default");
    assert_eq!(now[..2], ["ch[0].r_a R103 R103", "ch[0].r_x R101 R101"]);
    assert_eq!(now[9..11], ["ch[3].r_a R403 R403", "ch[3].r_x R401 R401"]);
}

#[test]
fn a_function_of_the_project_reads_the_part() {
    let contexts = "use std::build::*
use ./main::Main
context Default {
  root: Main()
  designators: Designators { print: scope(of: board, policy: by((part, n) => \"{part.name}/{n}\")) }
}
";
    assert_eq!(
        shown(&files(MAIN, contexts), "Default"),
        ["r_b r_b/1 r_b/1", "r_c r_c/2 r_c/2"]
    );
}

#[test]
fn position_numbers_from_the_top_left_and_a_move_changes_nothing() {
    let contexts = "use std::build::*
use ./main::Main
context Default {
  root: Main()
  designators: Designators { print: scope(of: board, policy: position) }
}
";
    let layout = |b: &str, c: &str| {
        format!("board_outline(rect(40mm, 30mm))\nplace(r_b, at: {b})\nplace(r_c, at: {c})\n")
    };
    let mut files = files(MAIN, contexts);
    let path = "src/main.pcb.zap".to_owned();
    // Half a millimetre lower is the same row.
    files.insert(path.clone(), layout("(10mm, 5mm)", "(-10mm, 4.5mm)"));
    assert_eq!(shown(&files, "Default"), ["r_b R2 R2", "r_c R1 R1"]);
    files.insert(path.clone(), layout("(10mm, 5mm)", "(-10mm, 0mm)"));
    assert_eq!(shown(&files, "Default"), ["r_b R1 R1", "r_c R2 R2"]);
    keep(&mut files, "Default");
    files.insert(path, layout("(10mm, 0mm)", "(-10mm, 5mm)"));
    assert_eq!(shown(&files, "Default"), ["r_b R1 R1", "r_c R2 R2"]);
    assert!(keep(&mut files, "Default").is_empty());
}

#[test]
fn a_frozen_context_gives_no_number() {
    let contexts = format!("{CONTEXTS}context Still extends Default {{ allow: Frozen }}\n");
    let mut files = files(MAIN, &contexts);
    assert!(codes(&files, "Still").contains(&"pin.stale".to_owned()));
    keep(&mut files, "Default");
    assert!(!codes(&files, "Still").contains(&"pin.stale".to_owned()));
    let grown = MAIN.replace(
        "  let r_b =",
        "  let r_a = Resistor(value: 1kΩ) { a: a, b: b }\n  let r_b =",
    );
    files.insert("src/main.zap".to_owned(), grown);
    assert!(codes(&files, "Still").contains(&"pin.stale".to_owned()));
    assert!(keep(&mut files, "Still").is_empty());
}

#[test]
fn fresh_is_the_only_way_to_other_numbers() {
    let mut files = files(MAIN, CONTEXTS);
    keep(&mut files, "Default");
    let grown = MAIN.replace(
        "  let r_b =",
        "  let r_a = Resistor(value: 1kΩ) { a: a, b: b }\n  let r_b =",
    );
    files.insert("src/main.zap".to_owned(), grown);
    let fresh = Wanted {
        fresh: true,
        ..Wanted::default()
    };
    let writes = build(&files, "Default", Some(fresh)).designator_writes();
    files.extend(writes.into_iter().map(|w| (w.path, w.text)));
    assert_eq!(shown(&files, "Default"), ["r_a R1 R1", "r_b R2 R2", "r_c R3 R3"]);
}
