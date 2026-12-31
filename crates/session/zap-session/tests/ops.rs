// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Operations on small sources: exact text before and after, comments and blank lines kept, edits across
//! files, the layout file, undo and redo, and refusals as `ops.*` diagnostics.

use zap_base::world::VPath;
use zap_protocol::ProposalReason;
use zap_protocol::op::{ObjectPath, Operation, Side};
use zap_session::ops::{FileChange, Outcome, Project, Session, apply, apply_transaction, check};
use zap_session::rights::Actor;

use crate::designs;

const MAIN: &str = "\
use std::electrical::Net

connection Fiber: optical {}

component R(value: Int) {
  port a: Net
  port b: Net
}

component F() {
  port f: Fiber
}

board Main() {
  port vin: Net
  port gnd: Net

  // the pull-up
  let r1 = R(value: 1)
  let r2 = R(value: 2) { a: vin }
  let f1 = F()

  connect r1.a, vin
  connect r1.b, gnd
}
";

fn vp(s: &str) -> VPath {
    VPath::new(s).unwrap()
}

fn path(s: &str) -> ObjectPath {
    ObjectPath::parse(s)
}

fn project() -> Project {
    designs::project(&[("main.zap", MAIN)])
}

fn applied(p: &Project, op: Operation) -> Project {
    let edits = apply(p, &op).unwrap_or_else(|d| panic!("{op:?} refused: {d:?}"));
    p.with_edits(&edits).unwrap()
}

fn main_after(op: Operation) -> String {
    applied(&project(), op).text(&vp("main.zap")).unwrap()
}

fn refused(p: &Project, op: Operation) -> &'static str {
    match apply(p, &op) {
        Ok(e) => panic!("{op:?} was not refused: {e:?}"),
        Err(d) => d.code.as_str(),
    }
}

#[test]
fn base_project_is_clean() {
    let built = designs::built(&project());
    // `r2` and `f1` wait for their connections.
    let codes: Vec<&str> = built.diagnostics.errors().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["connect.unmatched"; 2], "{:?}", built.diagnostics);
    assert_eq!(zap_syntax::format::format(MAIN).as_deref(), Some(MAIN));
}

#[test]
fn set_argument_replaces_only_the_value() {
    let p = project();
    let op = Operation::SetArgument {
        instance: path("Main.r1"),
        param: "value".into(),
        value_text: "10".into(),
    };
    let edits = apply(&p, &op).unwrap();
    let Some(FileChange::Edit(e)) = edits.file(&vp("main.zap")) else {
        panic!("{edits:?}")
    };
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].insert, "10");
    assert_eq!(main_after(op), MAIN.replace("R(value: 1)", "R(value: 10)"));
}

#[test]
fn set_argument_unknown_parameter_is_refused() {
    let op = Operation::SetArgument {
        instance: path("Main.r1"),
        param: "tolerance".into(),
        value_text: "1".into(),
    };
    assert_eq!(refused(&project(), op), "ops.unknown_param");
}

#[test]
fn set_field_adds_an_entry_or_a_block() {
    let into_block = Operation::SetField {
        instance: path("Main.r2"),
        field: "b".into(),
        value_text: "gnd".into(),
    };
    assert_eq!(
        main_after(into_block),
        MAIN.replace("{ a: vin }", "{ a: vin, b: gnd }")
    );
    let new_block = Operation::SetField {
        instance: path("Main.f1"),
        field: "f".into(),
        value_text: "nc".into(),
    };
    assert_eq!(main_after(new_block), MAIN.replace("= F()", "= F() { f: nc }"));
}

#[test]
fn add_instance_goes_after_the_last_instance() {
    let op = Operation::AddInstance {
        component: "R".into(),
        name: "r3".into(),
        args: vec![("value".into(), "3".into())],
        in_component: Some("Main".into()),
    };
    assert_eq!(
        main_after(op),
        MAIN.replace("  let f1 = F()\n", "  let f1 = F()\n  let r3 = R(value: 3)\n")
    );
}

#[test]
fn add_instance_name_checks() {
    let taken = Operation::AddInstance {
        component: "R".into(),
        name: "r1".into(),
        args: vec![("value".into(), "3".into())],
        in_component: Some("Main".into()),
    };
    assert_eq!(refused(&project(), taken), "ops.name_taken");
    let keyword = Operation::AddInstance {
        component: "R".into(),
        name: "let".into(),
        args: Vec::new(),
        in_component: Some("Main".into()),
    };
    assert_eq!(refused(&project(), keyword), "ops.invalid_name");
}

#[test]
fn remove_instance_takes_its_comment_and_connections() {
    let op = Operation::RemoveInstance {
        instance: path("Main.r1"),
    };
    let expected = MAIN
        .replace("  // the pull-up\n  let r1 = R(value: 1)\n", "")
        .replace(
            "  let f1 = F()\n\n  connect r1.a, vin\n  connect r1.b, gnd\n",
            "  let f1 = F()\n",
        );
    assert_eq!(main_after(op), expected);
}

#[test]
fn connect_and_disconnect() {
    let connect = Operation::Connect {
        a: "r2.b".into(),
        b: "gnd".into(),
        in_component: Some("Main".into()),
    };
    assert_eq!(
        main_after(connect),
        MAIN.replace(
            "  connect r1.b, gnd\n",
            "  connect r1.b, gnd\n  connect r2.b, gnd\n"
        )
    );
    let statement = Operation::Disconnect {
        a: "vin".into(),
        b: "r1.a".into(),
        in_component: Some("Main".into()),
    };
    assert_eq!(main_after(statement), MAIN.replace("  connect r1.a, vin\n", ""));
    let entry = Operation::Disconnect {
        a: "r2.a".into(),
        b: "vin".into(),
        in_component: Some("Main".into()),
    };
    assert_eq!(
        main_after(entry),
        MAIN.replace("R(value: 2) { a: vin }", "R(value: 2)")
    );
}

#[test]
fn connect_refusals() {
    let duplicate = Operation::Connect {
        a: "gnd".into(),
        b: "r1.b".into(),
        in_component: Some("Main".into()),
    };
    assert_eq!(refused(&project(), duplicate), "ops.already_connected");
    let missing = Operation::Disconnect {
        a: "r2.b".into(),
        b: "gnd".into(),
        in_component: Some("Main".into()),
    };
    assert_eq!(refused(&project(), missing), "ops.not_connected");
}

#[test]
fn incompatible_connect_is_found_by_the_type_check() {
    let op = Operation::Connect {
        a: "r2.b".into(),
        b: "f1.f".into(),
        in_component: Some("Main".into()),
    };
    let report = check(&project(), &op).unwrap();
    assert!(!report.edits.is_empty());
    let codes: Vec<&str> = report.new_errors.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["connect.kind_mismatch"]);
    assert_eq!(refused(&project(), op), "ops.rejected");
}

#[test]
fn a_refusal_quotes_the_line_that_stands_in_the_way() {
    let used = MAIN.replace(
        "connect r1.b, gnd\n",
        "connect r1.b, gnd\n  assert r1.value > 0\n",
    );
    let p = designs::project(&[("main.zap", used.as_str())]);
    let op = Operation::RemoveInstance {
        instance: path("Main.r1"),
    };
    let refusal = apply(&p, &op).unwrap_err();
    assert_eq!(refusal.code.as_str(), "ops.rejected");
    let says = "`r1` is not declared here in `main.zap`: `assert r1.value > 0`";
    assert!(refusal.message.ends_with(says), "{}", refusal.message);
}

#[test]
fn invalid_paths_and_values() {
    let p = project();
    let unknown = Operation::SetArgument {
        instance: path("Main.nope"),
        param: "value".into(),
        value_text: "1".into(),
    };
    assert_eq!(refused(&p, unknown), "ops.unknown_path");
    let unknown_component = Operation::SetArgument {
        instance: path("Nope.r1"),
        param: "value".into(),
        value_text: "1".into(),
    };
    assert_eq!(refused(&p, unknown_component), "ops.unknown_path");
    let indirect = Operation::SetArgument {
        instance: path("Main.r1.a"),
        param: "value".into(),
        value_text: "1".into(),
    };
    assert_eq!(refused(&p, indirect), "ops.indirect_path");
    let bad_value = Operation::SetArgument {
        instance: path("Main.r1"),
        param: "value".into(),
        value_text: "1 +".into(),
    };
    assert_eq!(refused(&p, bad_value), "ops.invalid_value");
}

#[test]
fn override_note_and_todo() {
    let ov = Operation::AddOverride {
        path: path("Main.r1"),
        field: "value".into(),
        value_text: "5".into(),
    };
    let p = applied(&project(), ov);
    let with_override = MAIN.replace(
        "  connect r1.b, gnd\n",
        "  connect r1.b, gnd\n\n  override r1 { value: 5 }\n",
    );
    assert_eq!(p.text(&vp("main.zap")).unwrap(), with_override);
    // A second field of the same target goes into the same override.
    let again = Operation::AddOverride {
        path: path("Main.r1"),
        field: "fitted".into(),
        value_text: "false".into(),
    };
    assert_eq!(
        applied(&p, again).text(&vp("main.zap")).unwrap(),
        with_override.replace("{ value: 5 }", "{ value: 5, fitted: false }")
    );
    let note = Operation::AddNote {
        anchor: path("Main.r1"),
        text: "check \"value\"".into(),
    };
    assert_eq!(
        main_after(note),
        with_design("note").replace(
            "  let r1 = R(value: 1)\n",
            "  let r1 = R(value: 1)\n  note(r1, \"check \\\"value\\\"\")\n"
        )
    );
    let todo = Operation::AddTodo {
        anchor: path("Main.r1"),
        assignee: "charlie".into(),
        due: Some("2027-01-15".into()),
        text: "recheck".into(),
    };
    assert_eq!(
        main_after(todo),
        with_design("todo").replace(
            "  let r1 = R(value: 1)\n",
            "  let r1 = R(value: 1)\n  todo(r1, \"recheck\", who: \"charlie\", due: 2027-01-15)\n"
        )
    );
    let unknown = Operation::AddNote {
        anchor: path("Main.nope"),
        text: "x".into(),
    };
    assert_eq!(refused(&project(), unknown), "ops.unknown_path");
}

/// `MAIN` with the import an annotation needs.
fn with_design(function: &str) -> String {
    MAIN.replace(
        "use std::electrical::Net\n",
        &format!("use std::electrical::Net\nuse std::design::{function}\n"),
    )
}

const LIB: &str = "\
use std::electrical::Net

/// A resistor.
component Res() {
  port a: Net
  port b: Net
}
";

const USER: &str = "\
use std::electrical::Net
use ./lib::Res

module Main() {
  port p: Net

  // the only part
  let r = Res() { b: nc }

  connect r.a, p
}
";

fn two_files() -> Project {
    designs::project(&[("main.zap", USER), ("lib.zap", LIB)])
}

#[test]
fn rename_across_two_files() {
    let p = two_files();
    assert!(!designs::built(&p).diagnostics.has_errors());
    let op = Operation::RenameDeclaration {
        path: path("Res"),
        new_name: "Resistor".into(),
    };
    let after = applied(&p, op);
    assert_eq!(
        after.text(&vp("lib.zap")).unwrap(),
        LIB.replace("component Res", "component Resistor")
    );
    assert_eq!(
        after.text(&vp("main.zap")).unwrap(),
        USER.replace("lib::Res", "lib::Resistor")
            .replace("Res()", "Resistor()")
    );
}

/// The new name is free where `Res` is declared but taken in a module that imports it.
#[test]
fn rename_refuses_a_name_taken_in_an_importer() {
    let op = Operation::RenameDeclaration {
        path: path("Res"),
        new_name: "Main".into(),
    };
    assert_eq!(refused(&two_files(), op), "ops.name_taken");
}

#[test]
fn rename_a_port_and_an_instance() {
    let p = two_files();
    let port = Operation::RenameDeclaration {
        path: path("Res.a"),
        new_name: "pin1".into(),
    };
    let after = applied(&p, port);
    assert_eq!(
        after.text(&vp("lib.zap")).unwrap(),
        LIB.replace("port a:", "port pin1:")
            .replace("  port b: Net\n}", "  port b: Net\n\n  moved a -> pin1\n}")
    );
    assert_eq!(
        after.text(&vp("main.zap")).unwrap(),
        USER.replace("connect r.a, p", "connect r.pin1, p")
    );

    let instance = Operation::RenameDeclaration {
        path: path("Main.r"),
        new_name: "r_top".into(),
    };
    assert_eq!(
        applied(&p, instance).text(&vp("main.zap")).unwrap(),
        USER.replace("let r = ", "let r_top = ").replace(
            "  connect r.a, p\n",
            "  connect r_top.a, p\n\n  moved r -> r_top\n"
        )
    );
    let taken = Operation::RenameDeclaration {
        path: path("Main.r"),
        new_name: "p".into(),
    };
    assert_eq!(refused(&p, taken), "ops.name_taken");
}

/// A rename writes `moved old -> new` (spec section 8.12); a second rename before the next save rewrites
/// its new side like any reference and adds none, and renaming back deletes it.
#[test]
fn rename_writes_a_moved_statement() {
    let rename = |p: &Project, from: &str, to: &str| {
        applied(
            p,
            Operation::RenameDeclaration {
                path: path(from),
                new_name: to.into(),
            },
        )
    };
    let once = rename(&two_files(), "Main.r", "r_top");
    let twice = rename(&once, "Main.r_top", "r_in");
    assert_eq!(
        twice.text(&vp("main.zap")).unwrap(),
        USER.replace("let r = ", "let r_in = ")
            .replace("  connect r.a, p\n", "  connect r_in.a, p\n\n  moved r -> r_in\n")
    );
    assert!(!designs::built(&twice).diagnostics.has_errors());
    let back = rename(&once, "Main.r_top", "r");
    assert_eq!(back.text(&vp("main.zap")).unwrap(), USER);
}

const ADD_R9: &str = "  let r9 = R(value: 9)\n";

fn rename_op(from: &str, to: &str) -> Operation {
    Operation::RenameDeclaration {
        path: path(from),
        new_name: to.into(),
    }
}

fn add_r9() -> Operation {
    Operation::AddInstance {
        component: "R".into(),
        name: "r9".into(),
        args: vec![("value".into(), "9".into())],
        in_component: Some("Main".into()),
    }
}

/// The `moved` statements of the main file.
fn moves(p: &Project) -> Vec<String> {
    let text = p.text(&vp("main.zap")).unwrap();
    let lines = text.lines().map(str::trim);
    lines
        .filter(|l| l.starts_with("moved "))
        .map(str::to_owned)
        .collect()
}

/// Nobody else ever saw a part added since the last save: its renames leave no `moved`, one by one or in
/// one transaction. Two such parts that had the same automatic name do not contradict each other.
#[test]
fn a_new_part_is_renamed_without_a_moved() {
    let once = applied(&applied(&project(), add_r9()), rename_op("Main.r9", "r_top"));
    let twice = applied(&applied(&once, add_r9()), rename_op("Main.r9", "r_bottom"));
    assert_eq!(moves(&twice), [""; 0]);
    let text = twice.text(&vp("main.zap")).unwrap();
    assert!(
        text.contains("let r_top = ") && text.contains("let r_bottom = "),
        "{text}"
    );

    let ops = [add_r9(), rename_op("Main.r9", "r_top")];
    let edits = apply_transaction(&project(), &ops).unwrap();
    assert_eq!(moves(&project().with_edits(&edits).unwrap()), [""; 0]);
}

/// Once committed, the old name is known: by the commit, also after an undo took the source back behind it.
#[test]
fn a_committed_part_is_renamed_with_a_moved() {
    let main = vp("main.zap");
    let mut p = applied(&project(), add_r9());
    let text = p.text(&main).unwrap();
    assert!(text.contains(ADD_R9), "{text}");
    p.mark_committed();
    let mut top = applied(&p, rename_op("Main.r9", "r_top"));
    assert_eq!(moves(&top), ["moved r9 -> r_top"]);

    // Committed again under the new name: both names are known now.
    top.mark_committed();
    let again = applied(&top, rename_op("Main.r_top", "r_in"));
    assert_eq!(moves(&again), ["moved r9 -> r_in", "moved r_top -> r_in"]);

    // The source as before the first rename, the committed one with `moved r9 -> r_top`.
    let renamed = top.text(&main).unwrap();
    let back = zap_session::ops::TextEdits {
        files: vec![zap_session::ops::FileEdit {
            path: main,
            change: FileChange::Edit(zap_base::diag::edits::replace_all(&renamed, &text)),
        }],
    };
    top.apply(&back).unwrap();
    assert_eq!(
        moves(&applied(&top, rename_op("Main.r9", "r_x"))),
        ["moved r9 -> r_x"]
    );
}

/// A new part under a name that already moved on: the `moved` that is there keeps telling where the old one went.
#[test]
fn a_reused_name_does_not_move_twice() {
    let p = applied(&project(), rename_op("Main.r1", "r_top"));
    let text = p.text(&vp("main.zap")).unwrap();
    let mut with_r1 = project();
    let new = text.replace("  let f1 = F()\n", "  let f1 = F()\n  let r1 = R(value: 3)\n");
    let edits = zap_session::ops::TextEdits {
        files: vec![zap_session::ops::FileEdit {
            path: vp("main.zap"),
            change: FileChange::Edit(zap_base::diag::edits::replace_all(MAIN, &new)),
        }],
    };
    with_r1.apply(&edits).unwrap();
    let renamed = applied(&with_r1, rename_op("Main.r1", "r_bottom"));
    assert_eq!(moves(&renamed), ["moved r1 -> r_top"]);
}

/// The component was renamed since the project was opened: its parts are still the ones others know.
#[test]
fn a_part_of_a_renamed_component_keeps_its_moved() {
    let p = applied(&project(), rename_op("F", "Fibre"));
    let after = applied(&p, rename_op("Fibre.f", "end"));
    assert_eq!(moves(&after), ["moved f -> end"]);
}

/// `zap.lock` records something for a path the opened source does not have; unreadable, it may.
#[test]
fn a_path_the_lock_records_is_renamed_with_a_moved() {
    let locked = |lock: &str| {
        let files = [("main.zap", MAIN), ("zap.lock/designators/Main.print.toml", lock)];
        let p = designs::project(&files);
        moves(&applied(&applied(&p, add_r9()), rename_op("Main.r9", "r_top")))
    };
    let lock = |key: &str| {
        format!(
            "solver = \"designators\"\nversion = 1\n\n[[pinned]]\nused_by = [\"Default\"]\ninputs = \"0\"\n\n\
             [pinned.items]\n\"{key}\" = {{ asked = \"R\", result = \"R9\" }}\n"
        )
    };
    assert_eq!(locked(&lock("r9")), ["moved r9 -> r_top"]);
    assert_eq!(locked(&lock("r9[0]")), ["moved r9 -> r_top"]);
    assert_eq!(locked(&lock("bar.r9")), [""; 0]);
    assert_eq!(locked(&lock("r8")), [""; 0]);
    assert_eq!(locked("not a lock"), ["moved r9 -> r_top"]);
}
fn place(instance: &str, x_nm: i64, y_nm: i64, rot_udeg: i64, side: Side) -> Operation {
    Operation::SetPlacement {
        instance: path(instance),
        x_nm,
        y_nm,
        rot_udeg,
        side,
        locked: false,
    }
}

#[test]
fn place_writes_rotation_side_and_lock_in_order() {
    let op = Operation::SetPlacement {
        instance: path("Main.r1"),
        x_nm: 12_500_000,
        y_nm: 3_000_000,
        rot_udeg: 90_000_000,
        side: Side::Bottom,
        locked: true,
    };
    let p = applied(&project(), op);
    assert_eq!(
        p.text(&vp("main.pcb.zap")).unwrap(),
        "place(r1, at: (12.5mm, 3mm), rot: 90deg, side: bottom, locked: true)\n"
    );
}

#[test]
fn waiver_with_reason_and_expiry() {
    let op = Operation::AddWaiver {
        code: "connect.unmatched".into(),
        anchor: path("Main.r1"),
        reason: "unused input, tied internally".into(),
        until: Some("2027-03-01".into()),
    };
    assert_eq!(
        main_after(op),
        with_design("waive").replace(
            "  connect r1.b, gnd\n",
            "  connect r1.b, gnd\n\n  waive(\"connect.unmatched\", at: r1, because: \"unused input, tied internally\", until: 2027-03-01)\n"
        )
    );
    let bad = Operation::AddWaiver {
        code: "unconnected".into(),
        anchor: path("Main.r1"),
        reason: "x".into(),
        until: None,
    };
    assert_eq!(refused(&project(), bad), "ops.invalid_value");
}

#[test]
fn moving_a_placement_keeps_what_the_operation_does_not_say() {
    let layout = "place(r1, at: (0mm, 0mm), mirror: x) // keep\n";
    let p = designs::project(&[("main.zap", MAIN), ("main.pcb.zap", layout)]);
    let moved = applied(&p, place("Main.r1", 2_000_000, 1_000_000, 0, Side::Top));
    assert_eq!(
        moved.text(&vp("main.pcb.zap")).unwrap(),
        "place(r1, at: (2mm, 1mm), mirror: x) // keep\n"
    );
}

#[test]
fn a_due_date_is_a_date() {
    let todo = Operation::AddTodo {
        anchor: path("Main.r1"),
        assignee: "charlie".into(),
        due: Some("next week".into()),
        text: "recheck".into(),
    };
    assert_eq!(refused(&project(), todo), "ops.invalid_value");
}

#[test]
fn place_into_a_new_layout_file() {
    let p = project();
    let first = place("Main.r1", 12_500_000, 3_000_000, 90_000_000, Side::Top);
    let edits = apply(&p, &first).unwrap();
    assert_eq!(edits.file(&vp("main.zap")), None);
    let p = p.with_edits(&edits).unwrap();
    assert_eq!(
        p.text(&vp("main.pcb.zap")).unwrap(),
        "place(r1, at: (12.5mm, 3mm), rot: 90deg)\n"
    );
    let p = applied(&p, place("Main.r2", -1_000_000, 0, 0, Side::Bottom));
    let p = applied(&p, place("Main.f1", 250_000, 1, 0, Side::Top));
    let p = applied(&p, place("Main.r1", 0, 0, 0, Side::Top));
    assert_eq!(
        p.text(&vp("main.pcb.zap")).unwrap(),
        "place(r1, at: (0mm, 0mm))\nplace(r2, at: (-1mm, 0mm), side: bottom)\nplace(f1, at: (0.25mm, 0.000001mm))\n"
    );
    assert_eq!(p.text(&vp("main.zap")).unwrap(), MAIN);

    // Removing an instance removes its placement; renaming renames it.
    let renamed = applied(
        &p,
        Operation::RenameDeclaration {
            path: path("Main.r2"),
            new_name: "r_two".into(),
        },
    );
    assert!(
        renamed
            .text(&vp("main.pcb.zap"))
            .unwrap()
            .contains("place(r_two, at: (-1mm, 0mm), side: bottom)")
    );
    let removed = applied(
        &p,
        Operation::RemoveInstance {
            instance: path("Main.f1"),
        },
    );
    assert_eq!(
        removed.text(&vp("main.pcb.zap")).unwrap(),
        "place(r1, at: (0mm, 0mm))\nplace(r2, at: (-1mm, 0mm), side: bottom)\n"
    );
}

#[test]
fn transaction_is_one_edit_set() {
    let p = project();
    let ops = [
        Operation::AddInstance {
            component: "R".into(),
            name: "r3".into(),
            args: vec![("value".into(), "3".into())],
            in_component: Some("Main".into()),
        },
        Operation::Connect {
            a: "r3.a".into(),
            b: "vin".into(),
            in_component: Some("Main".into()),
        },
        Operation::SetArgument {
            instance: path("Main.r3"),
            param: "value".into(),
            value_text: "4".into(),
        },
    ];
    let edits = apply_transaction(&p, &ops).unwrap();
    let Some(FileChange::Edit(e)) = edits.file(&vp("main.zap")) else {
        panic!("{edits:?}")
    };
    assert_eq!(e.len(), 2, "{e:?}");
    assert_eq!(
        p.with_edits(&edits).unwrap().text(&vp("main.zap")).unwrap(),
        MAIN.replace("  let f1 = F()\n", "  let f1 = F()\n  let r3 = R(value: 4)\n")
            .replace(
                "  connect r1.b, gnd\n",
                "  connect r1.b, gnd\n  connect r3.a, vin\n"
            )
    );
}

#[test]
fn undo_redo_round_trip_gives_the_exact_bytes() {
    let me = Actor::person("charlie");
    let mut s = Session::new(project());
    s.execute(
        &me,
        &[Operation::AddInstance {
            component: "R".into(),
            name: "r3".into(),
            args: vec![("value".into(), "3".into())],
            in_component: Some("Main".into()),
        }],
    )
    .unwrap();
    s.execute(
        &me,
        &[Operation::SetArgument {
            instance: path("Main.r3"),
            param: "value".into(),
            value_text: "30".into(),
        }],
    )
    .unwrap();
    s.execute(&me, &[place("Main.r3", 1_000_000, 2_000_000, 0, Side::Top)])
        .unwrap();
    let main_done = s.project().text(&vp("main.zap")).unwrap();
    let layout_done = s.project().text(&vp("main.pcb.zap")).unwrap();
    assert!(main_done.contains("let r3 = R(value: 30)"));

    for _ in 0..3 {
        s.undo(&me).unwrap();
    }
    assert_eq!(s.project().text(&vp("main.zap")).unwrap(), MAIN);
    assert_eq!(s.project().text(&vp("main.pcb.zap")), None);
    assert_eq!(s.undo(&me).unwrap_err().code.as_str(), "ops.nothing_to_undo");

    for _ in 0..3 {
        s.redo(&me).unwrap();
    }
    assert_eq!(s.project().text(&vp("main.zap")).unwrap(), main_done);
    assert_eq!(s.project().text(&vp("main.pcb.zap")).unwrap(), layout_done);
    assert_eq!(s.redo(&me).unwrap_err().code.as_str(), "ops.nothing_to_redo");
}

#[test]
fn undo_is_per_participant() {
    let a = Actor::person("a");
    let b = Actor::person("b");
    let set = |v: &str| Operation::SetArgument {
        instance: path("Main.r1"),
        param: "value".into(),
        value_text: v.into(),
    };
    let mut s = Session::new(project());
    s.execute(&a, &[set("10")]).unwrap();
    s.execute(
        &b,
        &[Operation::Connect {
            a: "r2.b".into(),
            b: "gnd".into(),
            in_component: Some("Main".into()),
        }],
    )
    .unwrap();
    // A's change is undone; B's connection, written after it, stays.
    s.undo(&a).unwrap();
    assert_eq!(
        s.project().text(&vp("main.zap")).unwrap(),
        MAIN.replace(
            "  connect r1.b, gnd\n",
            "  connect r1.b, gnd\n  connect r2.b, gnd\n"
        )
    );
    s.undo(&b).unwrap();
    assert_eq!(s.project().text(&vp("main.zap")).unwrap(), MAIN);

    // B overwrites the same value: A can no longer undo without losing B's work.
    s.execute(&a, &[set("10")]).unwrap();
    s.execute(&b, &[set("20")]).unwrap();
    let Outcome::Proposed(undo) = s.undo(&a).unwrap() else {
        panic!("undone over B's change");
    };
    let proposal = s.proposals().pop().unwrap();
    assert_eq!((proposal.id, proposal.reason), (undo, ProposalReason::Undo));
    assert_eq!(proposal.conflicts[0].current.as_deref(), Some("value: 20"));
    s.undo(&b).unwrap();
    assert_eq!(
        s.project().text(&vp("main.zap")).unwrap(),
        MAIN.replace("R(value: 1)", "R(value: 10)")
    );
}

fn text_step(path: &str, start: u32, end: u32, insert: &str) -> zap_session::ops::TextEdits {
    let mut edits = zap_session::ops::TextEdits::new();
    edits
        .push_edits(
            &vp(path),
            vec![zap_base::diag::TextEdit {
                start,
                end,
                insert: insert.to_owned(),
            }],
        )
        .unwrap();
    edits
}

#[test]
fn an_undo_that_would_break_someone_elses_text_is_proposed() {
    let p = designs::project(&[("main.zap", "let a = 1\n")]);
    let mut s = Session::new(p);
    let a = Actor::person("a");
    let b = Actor::person("b");
    // `a` opens a parenthesis, `b` closes it; undoing `a` alone would leave `1)`, a new syntax error.
    s.apply_text(&a, text_step("main.zap", 8, 9, "(1")).unwrap();
    s.apply_text(&b, text_step("main.zap", 10, 10, ")")).unwrap();
    assert_eq!(s.project().text(&vp("main.zap")).unwrap(), "let a = (1)\n");
    assert!(matches!(s.undo(&a).unwrap(), Outcome::Proposed(_)));
    assert_eq!(s.project().text(&vp("main.zap")).unwrap(), "let a = (1)\n");
    assert!(!s.can_undo(&a.id) && s.can_undo(&b.id));
}

#[test]
fn two_participants_inserting_at_one_offset_undo_cleanly() {
    let p = designs::project(&[("main.zap", "let a = 1\n")]);
    let mut s = Session::new(p);
    let a = Actor::person("a");
    let b = Actor::person("b");
    s.apply_text(&a, text_step("main.zap", 10, 10, "let x = 2\n"))
        .unwrap();
    // `b` inserts at the same offset `a` inserted at (before `a`'s line).
    s.apply_text(&b, text_step("main.zap", 10, 10, "let y = 3\n"))
        .unwrap();
    assert_eq!(
        s.project().text(&vp("main.zap")).unwrap(),
        "let a = 1\nlet y = 3\nlet x = 2\n"
    );
    s.undo(&a).unwrap();
    assert_eq!(
        s.project().text(&vp("main.zap")).unwrap(),
        "let a = 1\nlet y = 3\n"
    );
    s.undo(&b).unwrap();
    assert_eq!(s.project().text(&vp("main.zap")).unwrap(), "let a = 1\n");
}

const PARTS: &str = "\
use std::electrical::Net

component R(value: Int = 0) {
  port a: Net
  port b: Net
}
";

/// A design built from an empty `Main` by operations only, the way a hand user or an agent makes it:
/// imports first, then ports, instances, values and connections, each group separated by a blank line.
#[test]
fn a_design_from_nothing_by_operations() {
    let mut p = designs::project(&[("main.zap", "module Main() {}\n"), ("parts.zap", PARTS)]);
    let main = Some("Main".to_owned());
    let ops = vec![
        Operation::AddImport {
            path: "std::electrical::Net".into(),
            in_component: None,
        },
        Operation::AddImport {
            path: "./parts::R".into(),
            in_component: None,
        },
        Operation::AddPort {
            name: "vin".into(),
            type_text: "Net".into(),
            net: false,
            in_component: main.clone(),
        },
        Operation::AddPort {
            name: "gnd".into(),
            type_text: "Net".into(),
            net: false,
            in_component: main.clone(),
        },
        Operation::AddInstance {
            component: "R".into(),
            name: "r1".into(),
            args: vec![],
            in_component: main.clone(),
        },
        Operation::SetArgument {
            instance: path("Main.r1"),
            param: "value".into(),
            value_text: "1".into(),
        },
        Operation::AddPort {
            name: "mid".into(),
            type_text: "Net".into(),
            net: true,
            in_component: main.clone(),
        },
        Operation::Connect {
            a: "vin".into(),
            b: "r1.a".into(),
            in_component: main.clone(),
        },
        Operation::Connect {
            a: "r1.b".into(),
            b: "gnd".into(),
            in_component: main.clone(),
        },
        Operation::AddAssert {
            condition: "r1.value  >=  1".into(),
            in_component: main.clone(),
        },
    ];
    for op in ops {
        p = applied(&p, op);
    }
    assert_eq!(
        p.text(&vp("main.zap")).unwrap(),
        "\
use std::electrical::Net
use ./parts::R

module Main() {
  port vin: Net
  port gnd: Net
  net mid: Net

  let r1 = R(value: 1)
  connect vin, r1.a
  connect r1.b, gnd

  assert r1.value >= 1
}
"
    );
}

/// The style is changed where it is decided: in the context in force, else in what it extends, else in the root module.
#[test]
fn the_symbol_style_is_set_where_it_is_decided() {
    const STYLED: &str = "\
use std::passive::Resistor
use std::electrical::Net
use std::units::*

module Main() {
  port vin: Net
  port gnd: Net

  let r1 = Resistor(value: 1kΩ) { a: vin, b: gnd }
}

context Default { root: Main() }

context Europe extends Default {}
";
    let set = |p: &Project, style: &str| applied(p, Operation::SetSymbolStyle { style: style.into() });
    let text = |p: &Project| p.text(&vp("main.zap")).unwrap();
    let p = designs::project(&[("main.zap", STYLED)]);
    let first = set(&p, "iec");
    let in_root = STYLED
        .replace(
            "use std::units::*\n",
            "use std::units::*\nuse std::symbol::Symbol\n",
        )
        .replace("b: gnd }\n}", "b: gnd }\n\n  default Symbol(style: iec)\n}");
    assert_eq!(text(&first), in_root);
    assert_eq!(text(&set(&first, "ansi")), in_root.replace("iec", "ansi"));

    // The parent of the context in force states one: it decides, not the root module.
    let parent = in_root.replace(
        "context Default { root: Main() }",
        "context Default {\n  root: Main()\n  default Symbol(style: ansi)\n}",
    );
    let mut p = designs::project(&[("main.zap", &parent)]);
    p.set_context(Some("Europe".to_owned()));
    assert_eq!(text(&set(&p, "iec")), parent.replace("ansi", "iec"));

    let wrong = apply(&p, &Operation::SetSymbolStyle { style: "din".into() }).unwrap_err();
    assert_eq!(wrong.code.as_str(), "ops.invalid_value");
}

#[test]
fn add_import_and_port_refusals() {
    let p = project();
    let again = Operation::AddImport {
        path: "./parts::R".into(),
        in_component: None,
    };
    let with = designs::project(&[
        ("main.zap", "use ./parts::R\n\nmodule Main() {}\n"),
        ("parts.zap", PARTS),
    ]);
    assert_eq!(refused(&with, again), "ops.already_imported");
    assert_eq!(
        refused(
            &p,
            Operation::AddImport {
                path: "parts R".into(),
                in_component: None,
            }
        ),
        "ops.invalid_value"
    );
    assert_eq!(
        refused(
            &p,
            Operation::AddImport {
                path: "./nothing::X".into(),
                in_component: None,
            }
        ),
        "ops.rejected"
    );
    let taken = Operation::AddPort {
        name: "vin".into(),
        type_text: "Net".into(),
        net: false,
        in_component: Some("Main".into()),
    };
    assert_eq!(refused(&p, taken), "ops.name_taken");
    let port = Operation::AddPort {
        name: "vout".into(),
        type_text: "Net".into(),
        net: false,
        in_component: Some("Main".into()),
    };
    assert_eq!(
        main_after(port),
        MAIN.replace("  port gnd: Net\n", "  port gnd: Net\n  port vout: Net\n")
    );
}

#[test]
fn ports_before_instances_get_their_own_group() {
    let text = "use ./parts::R\n\nmodule Main() {\n  let r1 = R(value: 1)\n}\n";
    let p = designs::project(&[("main.zap", text), ("parts.zap", PARTS)]);
    let p = applied(
        &p,
        Operation::AddImport {
            path: "std::electrical::Net".into(),
            in_component: None,
        },
    );
    let p = applied(
        &p,
        Operation::AddPort {
            name: "a".into(),
            type_text: "Net".into(),
            net: false,
            in_component: Some("Main".into()),
        },
    );
    assert_eq!(
        p.text(&vp("main.zap")).unwrap(),
        "use ./parts::R\nuse std::electrical::Net\n\nmodule Main() {\n  port a: Net\n\n  let r1 = R(value: 1)\n}\n"
    );
}

fn place_symbol(instance: &str, x_mm: i64, y_mm: i64, rot_deg: i64) -> Operation {
    Operation::SetSymbolPlacement {
        instance: path(instance),
        x_nm: x_mm * 1_000_000,
        y_nm: y_mm * 1_000_000,
        rot_udeg: (rot_deg != 0).then_some(rot_deg * 1_000_000),
        mirror: false,
    }
}

/// The schematic position elaboration reads back for `instance`, in whole mm and degrees.
fn stated_symbol(p: &Project, instance: &str) -> Option<(i64, i64, i64)> {
    let elaborated = designs::elaborated(p);
    let placed = elaborated
        .schematic
        .placements
        .get(&zap_model::Path::parse(instance)?)?;
    Some((
        placed.position.x.0 / 1_000_000,
        placed.position.y.0 / 1_000_000,
        placed.rotation.0 / 1_000_000,
    ))
}

#[test]
fn place_symbol_creates_the_schematic_file_and_reads_back() {
    let p = applied(&project(), place_symbol("Main.r1", 20, 30, 90));
    assert_eq!(
        p.text(&vp("main.sch.zap")).unwrap(),
        "place(r1, at: (20mm, 30mm), rot: 90deg)\n"
    );
    assert_eq!(p.text(&vp("main.zap")).unwrap(), MAIN);
    assert_eq!(stated_symbol(&p, "r1"), Some((20, 30, 90)));
    // Moving it again rewrites the statement in place; a second symbol is added after it.
    let p = applied(&p, place_symbol("Main.r1", 25, 30, 0));
    let p = applied(&p, place_symbol("Main.r2", 40, 30, 0));
    assert_eq!(
        p.text(&vp("main.sch.zap")).unwrap(),
        "place(r1, at: (25mm, 30mm))\nplace(r2, at: (40mm, 30mm))\n"
    );
    assert_eq!(stated_symbol(&p, "r1"), Some((25, 30, 0)));
    assert_eq!(stated_symbol(&p, "r2"), Some((40, 30, 0)));
    // A turn of nothing is one, too: the symbol lies as it is drawn, whatever its nets are.
    let lying = Operation::SetSymbolPlacement {
        instance: ObjectPath::parse("Main.r2"),
        x_nm: 40_000_000,
        y_nm: 30_000_000,
        rot_udeg: Some(0),
        mirror: false,
    };
    let p = applied(&p, lying);
    assert_eq!(
        p.text(&vp("main.sch.zap")).unwrap(),
        "place(r1, at: (25mm, 30mm))\nplace(r2, at: (40mm, 30mm), rot: 0deg)\n"
    );
}

#[test]
fn place_symbol_replaces_near_and_keeps_the_rest() {
    let sch = "// presentation\nnear(r1, r2.a)\nlabel(vin, style: input)\n";
    let p = designs::project(&[("main.zap", MAIN), ("main.sch.zap", sch)]);
    let p = applied(&p, place_symbol("Main.r1", 10, 5, 180));
    assert_eq!(
        p.text(&vp("main.sch.zap")).unwrap(),
        sch.replace("near(r1, r2.a)", "place(r1, at: (10mm, 5mm), rot: 180deg)")
    );
    assert_eq!(stated_symbol(&p, "r1"), Some((10, 5, 180)));
}

#[test]
fn place_symbol_refusals() {
    assert_eq!(
        refused(&project(), place_symbol("Main.r1", 0, 0, 45)),
        "ops.invalid_value"
    );
    assert_eq!(
        refused(&project(), place_symbol("Main.nope", 0, 0, 0)),
        "ops.unknown_path"
    );
}
fn add_track(name: &str, vertices: Vec<(i64, i64)>) -> Operation {
    Operation::AddTrack {
        in_component: Some("Main".into()),
        name: name.into(),
        from: "r1.a".into(),
        to: "r2.a".into(),
        vertices_nm: vertices,
        width_nm: Some(300_000),
        layer: None,
        vias: Vec::new(),
    }
}

#[test]
fn track_operations_round_trip_through_the_layout_file() {
    let p = applied(
        &project(),
        add_track("t", vec![(5_000_000, 2_000_000), (7_500_000, 2_000_000)]),
    );
    assert_eq!(
        p.text(&vp("main.pcb.zap")).unwrap(),
        "let t = track([r1.a, r2.a], width: 0.3mm, path: [node(id: \"n1\", at: (5mm, 2mm)), node(id: \"n2\", at: (7.5mm, 2mm))])\n"
    );
    // A second track goes into the same file; the same name is refused.
    let p = applied(&p, add_track("u", Vec::new()));
    assert!(
        p.text(&vp("main.pcb.zap"))
            .unwrap()
            .ends_with("\nlet u = track([r1.a, r2.a], width: 0.3mm)\n")
    );
    assert_eq!(refused(&p, add_track("t", Vec::new())), "ops.name_taken");
    // Move a node, insert one after a pad, remove a track.
    let moved = applied(
        &p,
        Operation::SetTrackNode {
            in_component: Some("Main".into()),
            track: "t".into(),
            node: "n2".into(),
            x_nm: 8_000_000,
            y_nm: -1_250_000,
        },
    );
    assert!(
        moved
            .text(&vp("main.pcb.zap"))
            .unwrap()
            .contains("node(id: \"n2\", at: (8mm, -1.25mm))])")
    );
    let inserted = applied(
        &moved,
        Operation::AddTrackNode {
            in_component: Some("Main".into()),
            track: "u".into(),
            after: "r1.a".into(),
            node: "k".into(),
            x_nm: 1_000_000,
            y_nm: 0,
        },
    );
    assert!(
        inserted
            .text(&vp("main.pcb.zap"))
            .unwrap()
            .contains("let u = track([r1.a, r2.a], width: 0.3mm, path: [node(id: \"k\", at: (1mm, 0mm))])")
    );
    let removed = applied(
        &inserted,
        Operation::RemoveTrack {
            in_component: Some("Main".into()),
            track: "t".into(),
        },
    );
    assert_eq!(
        removed.text(&vp("main.pcb.zap")).unwrap(),
        "let u = track([r1.a, r2.a], width: 0.3mm, path: [node(id: \"k\", at: (1mm, 0mm))])\n"
    );
    assert_eq!(
        refused(
            &removed,
            Operation::RemoveTrack {
                in_component: Some("Main".into()),
                track: "t".into(),
            }
        ),
        "ops.unknown_path"
    );
}
