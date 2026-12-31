// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Operations on projects: what each one writes, that it touches nothing else, and that it finds what
//! it changes by name.

use zap_base::world::VPath;
use zap_protocol::op::{Area, Axis, Compare, LayoutStatement, ObjectPath, Operation, PathItem, Side};
use zap_session::ops::{Project, apply_transaction};

const MAIN: &str = "\
use std::units::*
use std::electrical::Net
use std::passive::Resistor

board Main() {
  port vin: Net
  port vout: Net
  port gnd: Net

  let r_top = Resistor(value: 10kΩ) { a: vin, b: vout }
  let r_bottom = Resistor(value: 10kΩ) { a: vout, b: gnd }
  let load: [Resistor; 3] = Resistor(value: 1kΩ) { a: vout, b: gnd }
}
";

const PCB: &str = "\
// Hand-written.
place(r_top, at: (0mm, 0mm), mirror: x)
place(r_bottom, at: (10mm, 0mm), rot: 90deg, locked: true) // the anchor
place(load, at: axis(n: 3, pitch: 5mm))
near(r_top, r_bottom, max: 12mm)

let out = track([r_top.b, r_bottom.a], width: 0.3mm, path: [
  node(id: \"n1\", at: (2mm, 1mm)),
  auto(),
  node(id: \"fuse\", at: rel(r_bottom.a, (0mm, 2mm)), width: 0.5mm),
  via(id: \"n4\", at: (8mm, 1mm)),
])
let top = zone(gnd, on: top)
";

const SCH: &str = "\
place(r_top, at: (20mm, 40mm), rot: 270deg)
near(r_bottom, r_top.b)
wire(r_top.b, to: r_bottom.a, via: [(20mm, 30mm)])
label(gnd, style: ground)
";

fn vp(s: &str) -> VPath {
    VPath::new(s).unwrap()
}

fn project(files: &[(&str, &str)]) -> Project {
    let std = zap_lang::project::stdlib::embedded();
    let std: Vec<(String, String)> = std.into_iter().map(|(p, t)| (format!("std/{p}"), t)).collect();
    let mut all: Vec<(&str, &str)> = std.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    all.push(("zap.toml", "[package]\n"));
    all.extend(files);
    Project::from_files(&all, "main.zap").unwrap()
}

fn board() -> Project {
    project(&[("main.zap", MAIN), ("main.pcb.zap", PCB), ("main.sch.zap", SCH)])
}

fn path(text: &str) -> ObjectPath {
    ObjectPath::parse(text)
}

/// The project after `ops`.
fn after(project: &Project, ops: &[Operation]) -> Project {
    let edits = apply_transaction(project, ops)
        .unwrap_or_else(|d| panic!("{} {} {:?}", d.code.as_str(), d.message, d.hints));
    project.with_edits(&edits).unwrap()
}

fn refused(project: &Project, op: Operation) -> String {
    apply_transaction(project, &[op])
        .unwrap_err()
        .code
        .as_str()
        .to_owned()
}

/// The lines `-` of the old and `+` of the new files, in the order of the files.
fn changes(old: &Project, new: &Project) -> String {
    let mut out = String::new();
    for file in ["main.zap", "main.pcb.zap", "main.sch.zap"] {
        let (a, b) = (
            old.text(&vp(file)).unwrap_or_default(),
            new.text(&vp(file)).unwrap_or_default(),
        );
        let (a, b): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
        let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let tail = a[head..]
            .iter()
            .rev()
            .zip(b[head..].iter().rev())
            .take_while(|(x, y)| x == y)
            .count();
        out.extend(a[head..a.len() - tail].iter().map(|l| format!("-{l}\n")));
        out.extend(b[head..b.len() - tail].iter().map(|l| format!("+{l}\n")));
    }
    out
}

#[track_caller]
fn writes(op: Operation, want: &str) {
    let old = board();
    let new = after(&old, std::slice::from_ref(&op));
    assert_eq!(changes(&old, &new), want, "{op:?}");
}

fn place(instance: &str, at: (i64, i64), rot: i64) -> Operation {
    Operation::SetPlacement {
        instance: path(instance),
        x_nm: at.0,
        y_nm: at.1,
        rot_udeg: rot,
        side: Side::Top,
        locked: false,
    }
}

const MM: i64 = 1_000_000;

#[test]
fn a_pose_is_the_arguments_of_its_call() {
    writes(
        place("Main.r_top", (MM / 2, -MM), 90 * MM),
        "-place(r_top, at: (0mm, 0mm), mirror: x)\n+place(r_top, at: (0.5mm, -1mm), mirror: x, rot: 90deg)\n",
    );
    writes(
        place("r_bottom", (10 * MM, 0), 0),
        "-place(r_bottom, at: (10mm, 0mm), rot: 90deg, locked: true) // the anchor\n\
         +place(r_bottom, at: (10mm, 0mm)) // the anchor\n",
    );
}

#[test]
fn an_element_of_a_collection_is_placed_by_an_override() {
    writes(
        place("load[1]", (7 * MM, MM), 0),
        "+\n+  override #place@load[1] { at: (7mm, 1mm) }\n",
    );
    // The second time it is the same statement.
    let once = after(&board(), &[place("load[1]", (7 * MM, MM), 0)]);
    let twice = after(&once, &[place("load[1]", (8 * MM, MM), 90 * MM)]);
    assert_eq!(
        changes(&once, &twice),
        "-  override #place@load[1] { at: (7mm, 1mm) }\n+  override #place@load[1] { at: (8mm, 1mm), rot: 90deg }\n"
    );
}

#[test]
fn a_missing_facet_file_is_created() {
    let old = project(&[("main.zap", MAIN)]);
    let symbol = Operation::SetSymbolPlacement {
        instance: path("Main.r_top"),
        x_nm: 20 * MM,
        y_nm: 40 * MM,
        rot_udeg: Some(270 * MM),
        mirror: true,
    };
    let new = after(
        &old,
        &[
            place("r_top", (0, 0), 0),
            place("r_bottom", (5 * MM, 0), 0),
            symbol,
        ],
    );
    let text = |file| new.text(&vp(file)).unwrap();
    assert_eq!(
        text("main.pcb.zap"),
        "place(r_top, at: (0mm, 0mm))\nplace(r_bottom, at: (5mm, 0mm))\n"
    );
    assert_eq!(
        text("main.sch.zap"),
        "place(r_top, at: (20mm, 40mm), rot: 270deg, mirror: true)\n"
    );
    assert_eq!(text("main.zap"), MAIN);
}

#[test]
fn a_facet_file_belongs_to_one_module() {
    let cell =
        "\nmodule Cell() {\n  port a: Net\n  port b: Net\n  let r = Resistor(value: 1kΩ) { a: a, b: b }\n}\n";
    let main = format!("{MAIN}{cell}");
    let old = project(&[("main.zap", &main), ("main.pcb.zap", PCB)]);
    assert_eq!(refused(&old, place("Cell.r", (0, 0), 0)), "ops.facet_owner");
    let old = project(&[("main.zap", &main)]);
    assert_eq!(refused(&old, place("Cell.r", (0, 0), 0)), "ops.facet_owner");
    // In a file of its own it has a layout file of its own.
    let cell = format!("use std::units::*\nuse std::electrical::Net\nuse std::passive::Resistor\n{cell}");
    let main = MAIN.replace(
        "use std::passive::Resistor\n",
        "use std::passive::Resistor\nuse ./cell::Cell\n",
    );
    let main = main.replace(
        "  let load",
        "  let cell = Cell() { a: vout, b: gnd }\n  let load",
    );
    let old = project(&[("main.zap", &main), ("cell.zap", &cell)]);
    let new = after(&old, &[place("Cell.r", (MM, 0), 0)]);
    assert_eq!(
        new.text(&vp("cell.pcb.zap")).unwrap(),
        "place(r, at: (1mm, 0mm))\n"
    );
}

#[test]
fn a_part_inside_an_instance_is_placed_in_the_frame_of_that_instance() {
    let cell = "\
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Cell() {
  port a: Net
  port b: Net

  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 1kΩ) { a: a, b: b }
}
";
    let main = MAIN.replace(
        "use std::passive::Resistor\n",
        "use std::passive::Resistor\nuse ./cell::Cell\n",
    );
    let main = main.replace(
        "  let load",
        "  let cell = Cell() { a: vout, b: gnd }\n  let load",
    );
    for (pose, at, rot) in [
        ("at: (10mm, 20mm), rot: 90deg", "(2mm, -1mm)", ", rot: 270deg"),
        // Turned over, x runs the other way.
        ("at: (10mm, 20mm), side: bottom", "(-1mm, 2mm)", ", side: bottom"),
        ("at: (10mm, 20mm), mirror: y", "(-1mm, 2mm)", ", rot: 180deg"),
    ] {
        let old = project(&[
            ("main.zap", &main),
            ("main.pcb.zap", &format!("place(cell, {pose})\n")),
            ("cell.zap", cell),
            ("cell.pcb.zap", "place(r, at: (0mm, 0mm))\n"),
        ]);
        let inside = |name: &str| Operation::OverridePlacement {
            path: path(&format!("Main.cell.{name}")),
            x_nm: 11 * MM,
            y_nm: 22 * MM,
            rot_udeg: 0,
            side: Side::Top,
            locked: false,
        };
        // Its module states a position: an override replaces it.
        let new = after(&old, &[inside("r")]);
        let want = format!("+\n+  override cell#place@r {{ at: {at}{rot} }}\n");
        assert_eq!(changes(&old, &new), want, "{pose}");
        // Nothing states one: the outer module does.
        let new = after(&old, &[inside("s")]);
        assert_eq!(
            changes(&old, &new),
            format!("+place(cell.s, at: {at}{rot})\n"),
            "{pose}"
        );
    }
}

#[test]
fn symbols_wires_and_labels() {
    let symbol = |instance: &str, mirror| Operation::SetSymbolPlacement {
        instance: path(instance),
        x_nm: MM,
        y_nm: 2 * MM,
        rot_udeg: None,
        mirror,
    };
    writes(
        symbol("r_top", true),
        "-place(r_top, at: (20mm, 40mm), rot: 270deg)\n+place(r_top, at: (1mm, 2mm), mirror: true)\n",
    );
    // A position takes the place of `near`.
    writes(
        symbol("r_bottom", false),
        "-near(r_bottom, r_top.b)\n+place(r_bottom, at: (1mm, 2mm))\n",
    );
    let wire = |a: &str, b: &str, via_nm: &[(i64, i64)]| Operation::SetWire {
        in_component: None,
        a: a.into(),
        b: b.into(),
        via_nm: via_nm.to_vec(),
    };
    // The wire stands in the file from the other end.
    writes(
        wire("r_bottom.a", "r_top.b", &[(MM, 0), (2 * MM, 0)]),
        "-wire(r_top.b, to: r_bottom.a, via: [(20mm, 30mm)])\n\
         +wire(r_top.b, to: r_bottom.a, via: [(2mm, 0mm), (1mm, 0mm)])\n",
    );
    writes(wire("r_top.a", "vin", &[]), "+wire(r_top.a, to: vin)\n");
    writes(
        Operation::RemoveWire {
            in_component: Some("Main".into()),
            a: "r_top.b".into(),
            b: "r_bottom.a".into(),
        },
        "-wire(r_top.b, to: r_bottom.a, via: [(20mm, 30mm)])\n",
    );
    let label = |target: &str, style: &str| Operation::SetLabel {
        in_component: None,
        target: target.into(),
        style: style.into(),
    };
    writes(
        label("gnd", "power"),
        "-label(gnd, style: ground)\n+label(gnd, style: power)\n",
    );
    writes(label("vin", "input"), "+label(vin, style: input)\n");
    assert_eq!(refused(&board(), label("vin", "nc")), "ops.invalid_value");
    writes(
        Operation::RemoveLabel {
            in_component: None,
            target: "gnd".into(),
        },
        "-label(gnd, style: ground)\n",
    );
}

#[test]
fn notes_tasks_and_waivers_stand_in_the_circuit() {
    let note = |text: &str| Operation::AddNote {
        anchor: path("Main.r_top"),
        text: text.into(),
    };
    let todo = Operation::AddTodo {
        anchor: path("vin"),
        assignee: "ada".into(),
        due: Some("2027-01-15".into()),
        text: "measure".into(),
    };
    let waive = |reason: &str, until: Option<&str>| Operation::AddWaiver {
        code: "erc.single_pin".into(),
        anchor: path("Main.r_top"),
        reason: reason.into(),
        until: until.map(str::to_owned),
    };
    let new = after(
        &board(),
        &[
            note("a \"b\" {c}"),
            todo,
            note("two"),
            waive("x", None),
            waive("later", Some("2027-02-01")),
        ],
    );
    let text = new.text(&vp("main.zap")).unwrap();
    // The formatter puts what is about one instance behind it.
    let want = [
        "{ a: vin, b: vout }\n  note(r_top, \"a \\\"b\\\" {{c}}\")\n  let note1 = note(r_top, \"two\")\n",
        "\n  todo(vin, \"measure\", who: \"ada\", due: 2027-01-15)\n",
        "\n  waive(\"erc.single_pin\", at: r_top, because: \"later\", until: 2027-02-01)\n",
        "use std::passive::Resistor\nuse std::design::{ note, todo, waive }\n\n",
    ];
    for want in want {
        assert!(text.contains(want), "{want}{text}");
    }
    let bad = Operation::AddTodo {
        anchor: path("vin"),
        assignee: "ada".into(),
        due: Some("soon".into()),
        text: "x".into(),
    };
    assert_eq!(refused(&board(), bad), "ops.invalid_value");
}

#[test]
fn a_connection_is_found_by_its_ends() {
    let connect = |a: &str, b: &str| Operation::Connect {
        a: a.into(),
        b: b.into(),
        in_component: None,
    };
    let cut = |a: &str, b: &str| Operation::Disconnect {
        a: a.into(),
        b: b.into(),
        in_component: None,
    };
    writes(connect("vin", "vout"), "+  connect vin, vout\n");
    assert_eq!(
        refused(&board(), connect("vin", "r_top.a")),
        "ops.already_connected"
    );
    // The entry of the port block goes, and the wire that drew it.
    writes(
        cut("r_top.b", "vout"),
        "-  let r_top = Resistor(value: 10kΩ) { a: vin, b: vout }\n+  let r_top = Resistor(value: 10kΩ) { a: vin }\n",
    );
    assert_eq!(refused(&board(), cut("r_top.b", "gnd")), "ops.not_connected");
    let once = after(&board(), &[cut("r_top.b", "vout"), cut("r_top.a", "vin")]);
    assert!(
        once.text(&vp("main.zap"))
            .unwrap()
            .contains("let r_top = Resistor(value: 10kΩ)\n")
    );
    let back = after(&once, &[connect("r_top.b", "vout"), connect("r_top.a", "vin")]);
    assert_eq!(
        changes(&once, &back),
        "+  connect r_top.b, vout\n+  connect r_top.a, vin\n"
    );
}

const CHAIN: &str = "\
use std::units::*
use std::electrical::Net
use std::passive::{Led, Resistor}

module Cell() through left -> right {
  port left: Net
  port right: Net

  let res = Resistor(value: 1kΩ)

  connect left -> res -> right
}
board Main() {
  port vin: Net
  port gnd: Net
  net mid

  let r = Resistor(value: 1kΩ)
  let led = Led(color: Red)
  let cell = Cell()

  connect vin -> r -> led -> mid -> cell -> gnd // the lamp
}
";

/// What `ops` change in the text with a chain.
fn in_chain(ops: &[Operation]) -> String {
    let old = project(&[("main.zap", CHAIN)]);
    changes(&old, &after(&old, ops))
}

#[test]
fn what_leaves_a_chain_leaves_its_pieces() {
    let connect = |a: &str, b: &str| Operation::Connect {
        a: a.into(),
        b: b.into(),
        in_component: Some("Main".into()),
    };
    let cut = |a: &str, b: &str| Operation::Disconnect {
        a: a.into(),
        b: b.into(),
        in_component: Some("Main".into()),
    };
    let whole = "-  connect vin -> r -> led -> mid -> cell -> gnd // the lamp\n";
    let old = project(&[("main.zap", CHAIN)]);
    for (a, b) in [
        ("vin", "r.a"),
        ("r.b", "led.anode"),
        ("led.cathode", "mid"),
        ("mid", "cell.left"),
    ] {
        assert_eq!(refused(&old, connect(a, b)), "ops.already_connected", "{a} {b}");
    }
    assert_eq!(refused(&old, cut("vin", "r.b")), "ops.not_connected");
    assert_eq!(
        in_chain(&[connect("vin", "led.cathode")]),
        "+  connect vin, led.cathode\n"
    );
    assert_eq!(
        in_chain(&[cut("r.b", "led.anode")]),
        format!("{whole}+  connect vin, r.a\n+  connect led.cathode -> mid -> cell -> gnd // the lamp\n")
    );
    assert_eq!(
        in_chain(&[cut("mid", "cell.left")]),
        format!("{whole}+  connect vin -> r -> led -> mid\n+  connect cell.right, gnd // the lamp\n")
    );
    assert_eq!(
        in_chain(&[cut("r.a", "vin")]),
        format!("{whole}+  connect r.b -> led -> mid -> cell -> gnd // the lamp\n")
    );
    let led = Operation::RemoveInstance {
        instance: path("Main.led"),
    };
    let want = CHAIN
        .replace("{Led, Resistor}", "Resistor")
        .replace("  let led = Led(color: Red)\n", "")
        .replace(
            "connect vin -> r -> led -> mid",
            "connect vin, r.a\n  connect mid",
        );
    assert_eq!(after(&old, &[led]).text(&vp("main.zap")).unwrap(), want);
}

#[test]
fn a_rename_reaches_the_links_and_the_way() {
    let rename = |of: &str, new: &str| Operation::RenameDeclaration {
        path: path(of),
        new_name: new.into(),
    };
    let old = project(&[("main.zap", CHAIN)]);
    let new = after(&old, &[rename("Main.led", "lamp"), rename("Cell.left", "input")]);
    let text = new.text(&vp("main.zap")).unwrap();
    assert!(
        text.contains("module Cell() through input -> right {\n  port input: Net\n"),
        "{text}"
    );
    assert!(text.contains("  connect input -> res -> right\n"), "{text}");
    assert!(
        text.contains("  connect vin -> r -> lamp -> mid -> cell -> gnd // the lamp\n"),
        "{text}"
    );
}

#[test]
fn values_ports_and_instances() {
    let argument = |instance: &str, param: &str, value: &str| Operation::SetArgument {
        instance: path(instance),
        param: param.into(),
        value_text: value.into(),
    };
    writes(
        argument("Main.r_top", "value", "22kΩ ± 1%"),
        "-  let r_top = Resistor(value: 10kΩ) { a: vin, b: vout }\n\
         +  let r_top = Resistor(value: 22kΩ ± 1%) { a: vin, b: vout }\n",
    );
    writes(
        argument("load[2]", "value", "2kΩ"),
        "+\n+  override load[2] { value: 2kΩ }\n",
    );
    assert_eq!(
        refused(&board(), argument("r_top", "valu", "1kΩ")),
        "ops.unknown_param"
    );
    assert_eq!(
        refused(&board(), argument("r_none", "value", "1kΩ")),
        "ops.unknown_path"
    );
    let field = |field: &str, value: &str| Operation::SetField {
        instance: path("r_top"),
        field: field.into(),
        value_text: value.into(),
    };
    writes(
        field("b", "gnd"),
        "-  let r_top = Resistor(value: 10kΩ) { a: vin, b: vout }\n+  let r_top = Resistor(value: 10kΩ) { a: vin, b: gnd }\n",
    );
    writes(
        field("value", "1kΩ"),
        "-  let r_top = Resistor(value: 10kΩ) { a: vin, b: vout }\n+  let r_top = Resistor(value: 1kΩ) { a: vin, b: vout }\n",
    );
    let port = |name: &str, net| Operation::AddPort {
        name: name.into(),
        type_text: "Net".into(),
        net,
        in_component: Some("Main".into()),
    };
    writes(port("en", false), "+  port en: Net\n");
    assert_eq!(refused(&board(), port("vin", true)), "ops.name_taken");
    let add = |component: &str, name: &str| Operation::AddInstance {
        component: component.into(),
        name: name.into(),
        args: vec![("value".into(), "100nF".into())],
        in_component: None,
    };
    let old = board();
    let new = after(&old, &[add("std::passive::Capacitor", "c")]);
    let text = new.text(&vp("main.zap")).unwrap();
    assert!(
        text.contains("use std::passive::{ Resistor, Capacitor }\n"),
        "{text}"
    );
    assert!(
        text.ends_with("{ a: vout, b: gnd }\n  let c = Capacitor(value: 100nF)\n}\n"),
        "{text}"
    );
}

#[test]
fn layout_statements() {
    let set = |statement| Operation::SetLayout {
        in_component: None,
        replace: None,
        statement,
    };
    let replace = |old: &str, statement| Operation::SetLayout {
        in_component: None,
        replace: Some(old.into()),
        statement,
    };
    let near = |within_nm| LayoutStatement::Near {
        part: "r_top".into(),
        anchor: "r_bottom.a".into(),
        within_nm,
    };
    writes(
        set(near(Some(MM))),
        "-near(r_top, r_bottom, max: 12mm)\n+near(r_top, r_bottom.a, max: 1mm)\n",
    );
    writes(
        set(near(None)),
        "-near(r_top, r_bottom, max: 12mm)\n+near(r_top, r_bottom.a)\n",
    );
    let dist = |compare| LayoutStatement::Dist {
        axis: Some(Axis::X),
        a: "r_top".into(),
        b: "r_bottom".into(),
        compare,
        value_nm: 10 * MM,
    };
    let once = after(&board(), &[set(dist(Compare::AtMost))]);
    assert_eq!(changes(&board(), &once), "+dist_x(r_top, r_bottom, max: 10mm)\n");
    let twice = after(&once, &[set(dist(Compare::Exactly))]);
    assert_eq!(changes(&board(), &twice), "+dist_x(r_top, r_bottom, eq: 10mm)\n");
    writes(
        set(LayoutStatement::Align {
            axis: Axis::Y,
            anchors: vec!["r_top".into(), "r_bottom".into()],
        }),
        "+align([r_top, r_bottom], axis: x)\n",
    );
    let zone = |side, clearance_nm| LayoutStatement::Zone {
        net: "gnd".into(),
        side,
        area: Area::Rect {
            width_nm: 4 * MM,
            height_nm: 2 * MM,
            x_nm: 0,
            y_nm: 0,
        },
        clearance_nm,
    };
    writes(
        set(zone(Side::Bottom, None)),
        "+zone(gnd, on: bottom, area: rect(at: (0mm, 0mm), w: 4mm, h: 2mm))\n",
    );
    // By the name of the fact, and by its text; the name stays.
    for old in ["#top", "let top = zone(gnd,on:top)"] {
        writes(
            replace(old, zone(Side::Top, Some(MM / 2))),
            "-let top = zone(gnd, on: top)\n\
             +let top = zone(gnd, on: top, area: rect(at: (0mm, 0mm), w: 4mm, h: 2mm), clearance: 0.5mm)\n",
        );
    }
    let two = after(
        &board(),
        &[set(zone(Side::Bottom, None)), set(zone(Side::Bottom, Some(MM)))],
    );
    assert!(
        two.text(&vp("main.pcb.zap"))
            .unwrap()
            .contains("\nlet zone1 = zone(gnd, on: bottom, ")
    );
    let route = |width_nm| LayoutStatement::Route {
        net: None,
        width_nm,
        clearance_nm: None,
    };
    let routed = after(&board(), &[set(route(Some(MM))), set(route(None))]);
    assert_eq!(changes(&board(), &routed), "+route(all)\n");
    let outline = LayoutStatement::Outline {
        area: Area::Board { margin_nm: MM },
        radius_nm: 2 * MM,
    };
    writes(
        set(outline),
        "+board_outline(fits(all, margin: 1mm), radius: 2mm)\n",
    );
    writes(
        set(LayoutStatement::Text(
            "keepout( rect(at:(0mm,0mm), w: 1mm, h: 1mm), of: vias )".into(),
        )),
        "+keepout(rect(at: (0mm, 0mm), w: 1mm, h: 1mm), of: vias)\n",
    );
    let remove = |statement: &str| Operation::RemoveLayout {
        in_component: None,
        statement: statement.into(),
    };
    writes(
        remove("#near@r_top(b: r_bottom)"),
        "-near(r_top, r_bottom, max: 12mm)\n",
    );
    writes(remove("#top"), "-let top = zone(gnd, on: top)\n");
    assert_eq!(refused(&board(), remove("#bottom")), "ops.unknown_path");
}

fn track_path(after: Option<&str>, before: Option<&str>, items: Vec<PathItem>) -> Operation {
    Operation::SetTrackPath {
        in_component: None,
        track: "out".into(),
        after: after.map(str::to_owned),
        before: before.map(str::to_owned),
        items,
    }
}

fn node(id: Option<&str>, at: Option<(i64, i64)>) -> PathItem {
    PathItem::Node {
        id: id.map(str::to_owned),
        at_nm: at,
        width_nm: None,
    }
}

#[test]
fn a_stretch_of_a_track_is_replaced_between_two_ids() {
    // New items get numbers the track does not use: `n4` is a via.
    writes(
        track_path(
            Some("n1"),
            Some("fuse"),
            vec![node(None, Some((3 * MM, 0))), node(None, Some((4 * MM, 0)))],
        ),
        "-  auto(),\n+  node(id: \"n5\", at: (3mm, 0mm)), node(id: \"n6\", at: (4mm, 0mm)),\n",
    );
    // An item that is given with its id keeps what is not said.
    writes(
        track_path(
            Some("n1"),
            Some("n4"),
            vec![node(Some("fuse"), Some((5 * MM, MM)))],
        ),
        "-  auto(),\n-  node(id: \"fuse\", at: rel(r_bottom.a, (0mm, 2mm)), width: 0.5mm),\n\
         +  node(id: \"fuse\", at: (5mm, 1mm), width: 0.5mm),\n",
    );
    writes(
        track_path(Some("fuse"), None, vec![]),
        "-  via(id: \"n4\", at: (8mm, 1mm)),\n",
    );
    // An inner layer needs a board that has one.
    let inner = track_path(
        None,
        Some("n1"),
        vec![PathItem::Auto {
            layer: Some("inner(1)".into()),
            width_nm: None,
        }],
    );
    let main = format!(
        "use std::build::*\nuse std::fab::JlcpcbStandard4L\n{MAIN}\n\
         context Four {{\n  root: Main()\n  target: JlcpcbStandard4L\n}}\n"
    );
    let mut four = project(&[("main.zap", &main), ("main.pcb.zap", PCB), ("main.sch.zap", SCH)]);
    four.set_context(Some("Four".to_owned()));
    assert_eq!(
        changes(&four, &after(&four, &[inner])),
        "-  node(id: \"n1\", at: (2mm, 1mm)),\n+  auto(layer: inner(1)), node(id: \"n1\", at: (2mm, 1mm)),\n"
    );
    assert_eq!(
        refused(&board(), track_path(Some("fuse"), Some("n1"), vec![])),
        "ops.invalid_value"
    );
    assert_eq!(
        refused(&board(), track_path(Some("gone"), None, vec![])),
        "ops.unknown_path"
    );
    assert_eq!(
        refused(
            &board(),
            track_path(Some("fuse"), None, vec![node(Some("n1"), None)])
        ),
        "ops.name_taken"
    );
    let empty = after(&board(), &[track_path(None, None, vec![])]);
    assert!(
        empty
            .text(&vp("main.pcb.zap"))
            .unwrap()
            .contains("let out = track([r_top.b, r_bottom.a], width: 0.3mm)\n")
    );
}

#[test]
fn tracks_and_their_nodes() {
    let add = Operation::AddTrack {
        in_component: None,
        name: "low".into(),
        from: "r_bottom.b".into(),
        to: "load[0].b".into(),
        vertices_nm: vec![(0, 0), (MM, 0)],
        width_nm: Some(MM / 4),
        layer: Some("bottom".into()),
        vias: vec![1],
    };
    let old = board();
    let new = after(&old, &[add]);
    assert_eq!(
        changes(&old, &new),
        "+let low = track([r_bottom.b, load[0].b], width: 0.25mm, on: bottom, path: [node(id: \"n1\", at: (0mm, 0mm)), \
         via(id: \"v2\", at: (1mm, 0mm))])\n"
    );
    let set = |node: &str| Operation::SetTrackNode {
        in_component: None,
        track: "out".into(),
        node: node.into(),
        x_nm: MM,
        y_nm: MM,
    };
    writes(
        set("n1"),
        "-  node(id: \"n1\", at: (2mm, 1mm)),\n+  node(id: \"n1\", at: (1mm, 1mm)),\n",
    );
    writes(
        set("fuse"),
        "-  node(id: \"fuse\", at: rel(r_bottom.a, (0mm, 2mm)), width: 0.5mm),\n\
         +  node(id: \"fuse\", at: rel(r_bottom.a, (1mm, 1mm)), width: 0.5mm),\n",
    );
    writes(
        Operation::AddTrackNode {
            in_component: None,
            track: "out".into(),
            after: "r_top.b".into(),
            node: "bend".into(),
            x_nm: 0,
            y_nm: MM,
        },
        "-  node(id: \"n1\", at: (2mm, 1mm)),\n+  node(id: \"bend\", at: (0mm, 1mm)), node(id: \"n1\", at: (2mm, 1mm)),\n",
    );
    let removed = after(
        &old,
        &[Operation::RemoveTrack {
            in_component: None,
            track: "out".into(),
        }],
    );
    let text = removed.text(&vp("main.pcb.zap")).unwrap();
    assert!(
        !text.contains("track") && text.contains("max: 12mm)\n\nlet top"),
        "{text}"
    );
}

#[test]
fn a_rename_reaches_every_file_and_leaves_the_old_path_behind() {
    let rename = |of: &str, new: &str| Operation::RenameDeclaration {
        path: path(of),
        new_name: new.into(),
    };
    let old = board();
    let new = after(&old, &[rename("Main.r_top", "r_hi")]);
    for (file, text) in [("main.pcb.zap", PCB), ("main.sch.zap", SCH)] {
        assert_eq!(new.text(&vp(file)).unwrap(), text.replace("r_top", "r_hi"));
    }
    let want = MAIN
        .replace("r_top", "r_hi")
        .replace("gnd }\n}", "gnd }\n\n  moved r_top -> r_hi\n}");
    assert_eq!(new.text(&vp("main.zap")).unwrap(), want);
    // Back again there is nothing to say.
    let back = after(&new, &[rename("Main.r_hi", "r_top")]);
    assert_eq!(changes(&old, &back), "");
    let new = after(&old, &[rename("vout", "vfb")]);
    assert!(
        !new.text(&vp("main.zap"))
            .unwrap()
            .replace("moved vout", "")
            .contains("vout")
    );
    assert_eq!(refused(&old, rename("Main.r_top", "vin")), "ops.name_taken");
    // A module and a port of it, used in another file.
    let cell = "use std::units::*\nuse std::electrical::Net\nuse std::passive::Resistor\n\n\
                module Cell(r: Resistance = 1kΩ) {\n  port a: Net\n  port b: Net\n\n  let res = Resistor(value: r) { a: a, b: b }\n}\n";
    let main = MAIN.replace(
        "use std::passive::Resistor\n",
        "use std::passive::Resistor\nuse ./cell::Cell\n",
    );
    let main = main.replace(
        "  let load",
        "  let cell = Cell(r: 2kΩ) { a: vout, b: gnd }\n  connect cell.a, vin\n  let load",
    );
    let old = project(&[("main.zap", &main), ("cell.zap", cell)]);
    let new = after(
        &old,
        &[
            rename("Cell", "Tap"),
            rename("Tap.a", "top"),
            rename("Tap.r", "value"),
        ],
    );
    let text = new.text(&vp("main.zap")).unwrap();
    assert!(text.contains("use ./cell::Tap\n"), "{text}");
    assert!(
        text.contains("let cell = Tap(value: 2kΩ) { top: vout, b: gnd }\n"),
        "{text}"
    );
    assert!(text.contains("connect cell.top, vin\n"), "{text}");
    let text = new.text(&vp("cell.zap")).unwrap();
    assert!(
        text.contains("module Tap(value: Resistance = 1kΩ) {\n  port top: Net\n"),
        "{text}"
    );
    assert!(
        text.contains("Resistor(value: value) { a: top, b: b }\n"),
        "{text}"
    );
}

#[test]
fn a_removed_part_takes_what_is_about_it_along() {
    let remove = |of: &str| Operation::RemoveInstance { instance: path(of) };
    let new = after(&board(), &[remove("Main.r_bottom")]);
    let text = |file| new.text(&vp(file)).unwrap();
    assert_eq!(
        text("main.zap"),
        MAIN.replace("  let r_bottom = Resistor(value: 10kΩ) { a: vout, b: gnd }\n", "")
    );
    assert_eq!(
        text("main.pcb.zap"),
        "// Hand-written.\nplace(r_top, at: (0mm, 0mm), mirror: x)\nplace(load, at: axis(n: 3, pitch: 5mm))\n\n\
         let top = zone(gnd, on: top)\n"
    );
    assert_eq!(
        text("main.sch.zap"),
        "place(r_top, at: (20mm, 40mm), rot: 270deg)\nlabel(gnd, style: ground)\n"
    );
    assert_eq!(refused(&board(), remove("load[1]")), "ops.read_only");
    // A list keeps the others.
    let more = after(
        &board(),
        &[Operation::SetLayout {
            in_component: None,
            replace: None,
            statement: LayoutStatement::Pattern {
                parts: vec!["r_top".into(), "r_bottom".into(), "load[0]".into()],
                column: false,
                pitch_nm: MM,
            },
        }],
    );
    let less = after(&more, &[remove("r_bottom")]);
    assert!(
        less.text(&vp("main.pcb.zap"))
            .unwrap()
            .ends_with("align([r_top, load[0]], shape: row, pitch: 1mm)\n")
    );
}

#[test]
fn any_fact_is_written_by_its_identity() {
    let set = |statement: &str, facet: Option<&str>| Operation::SetFact {
        in_component: None,
        facet: facet.map(str::to_owned),
        statement: statement.into(),
    };
    writes(
        set("place(r_top, at: (1mm, 1mm))", Some("layout")),
        "-place(r_top, at: (0mm, 0mm), mirror: x)\n+place(r_top, at: (1mm, 1mm))\n",
    );
    assert_eq!(
        refused(&board(), set("place(r_top, at: (1mm, 1mm))", None)),
        "ops.ambiguous_path"
    );
    writes(set("near(load[0], r_top.b)", None), "+near(load[0], r_top.b)\n");
    writes(
        set("near(load[0], r_top.b)", Some("schematic")),
        "+near(load[0], r_top.b)\n",
    );
    writes(
        set("let top = zone(gnd, on: bottom)", None),
        "-let top = zone(gnd, on: top)\n+let top = zone(gnd, on: bottom)\n",
    );
    writes(
        set("keepout(rect(at: (0mm, 0mm), w: 1mm, h: 1mm))", None),
        "+keepout(rect(at: (0mm, 0mm), w: 1mm, h: 1mm))\n",
    );
    let new = after(
        &board(),
        &[
            set("designate(r_top, \"R7\")", None),
            set("designate(r_top, \"R8\")", None),
        ],
    );
    let text = new.text(&vp("main.zap")).unwrap();
    assert!(
        text.contains("  designate(r_top, \"R8\")\n") && !text.contains("R7"),
        "{text}"
    );
    assert!(text.contains("use std::design::designate\n"), "{text}");
    assert_eq!(refused(&board(), set("Resistor()", None)), "ops.unknown_path");
    assert_eq!(
        refused(&board(), set("zone(gnd, on: top)", Some("schematic"))),
        "ops.invalid_value"
    );

    let argument = |fact: &str, param: &str, value: Option<&str>| Operation::SetFactArgument {
        in_component: None,
        fact: fact.into(),
        param: param.into(),
        value_text: value.map(str::to_owned),
    };
    writes(
        argument("near@r_top(b: r_bottom)", "max", Some("3mm")),
        "-near(r_top, r_bottom, max: 12mm)\n+near(r_top, r_bottom, max: 3mm)\n",
    );
    writes(
        argument("out", "width", None),
        "-let out = track([r_top.b, r_bottom.a], width: 0.3mm, path: [\n+let out = track([r_top.b, r_bottom.a], path: [\n",
    );
    writes(
        argument("place@load[1]", "rot", Some("90deg")),
        "+\n+  override #place@load[1] { rot: 90deg }\n",
    );
    assert_eq!(
        refused(&board(), argument("place@r_top", "rot", None)),
        "ops.ambiguous_path"
    );
    writes(
        argument("schematic::place@r_top", "rot", None),
        "-place(r_top, at: (20mm, 40mm), rot: 270deg)\n+place(r_top, at: (20mm, 40mm))\n",
    );
    assert_eq!(
        refused(&board(), argument("top", "colour", Some("1"))),
        "ops.unknown_param"
    );

    let remove = |fact: &str| Operation::RemoveFact {
        in_component: None,
        fact: fact.into(),
    };
    writes(remove("label@gnd"), "-label(gnd, style: ground)\n");
    assert_eq!(refused(&board(), remove("place@load[1]")), "ops.read_only");
    assert_eq!(refused(&board(), remove("label@vin")), "ops.unknown_path");
}

#[test]
fn the_catalog_lists_the_components_of_std() {
    let std = zap_lang::project::stdlib::embedded();
    let modules: Vec<(String, String)> = std
        .into_iter()
        .filter_map(|(file, text)| Some((zap_session::ops::std_module(&file)?, text)))
        .collect();
    let modules: Vec<(&str, &str)> = modules.iter().map(|(m, t)| (m.as_str(), t.as_str())).collect();
    let catalog = zap_session::ops::catalog(&modules);
    let resistor = catalog
        .iter()
        .find(|c| c.path == "std::passive::Resistor")
        .unwrap();
    assert_eq!(resistor.ports, ["a", "b"]);
    let value = resistor.params.iter().find(|p| p.name == "value").unwrap();
    assert_eq!((value.ty.as_str(), &value.default), ("Resistance", &None));
    assert!(!catalog.iter().any(|c| c.name == "Land"));
}
