// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The editor server core driven headless: writer and viewers, text changes, operations with undo and
//! redo, files changed on disk, saving, roles and determinism.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Nm, Point2};

use zap_protocol::op::{ObjectPath, Operation, Side};
use zap_protocol::query::{InspectKind, Inspection, SectionKind};
use zap_protocol::{
    Answer, Apply, Cause, Change, ClientMessage, Delta, EditText, FileChange, Hello, Level, ParticipantKind,
    Query, QueryResult, Reply, Request, RequestId, Revision, Role, ServerMessage, SessionInfo, Snapshot,
    Subscription, TextRange, ViewKey,
};
use zap_session::editor::{ClientId, DiskChange, DocumentChange, Editor, Input, Output, ProjectFiles, codes};
use zap_session::rights::Authority;

use crate::designs;

const MAIN: &str = "\
// A voltage divider: half of the supply voltage at `out`.
use std::units::*
use std::electrical::Net
use std::iface::Power
use std::passive::Resistor

board Main() {
  port supply: Power
  port out: Net

  supply.voltage = 5V ± 5%

  let r_top = Resistor(value: 10kΩ ± 1%) { a: supply.vcc, b: out }
  let r_bottom = Resistor(value: 10kΩ ± 1%) { a: out, b: supply.gnd }

  assert r_bottom.value / (r_top.value + r_bottom.value) in 0.48..0.52
}
";

const WRITER: ClientId = ClientId(1);
const VIEWER: ClientId = ClientId(2);

fn project() -> ProjectFiles {
    opened(vec![("src/main.zap", MAIN)])
}

/// A project of `files`, with its manifest and the std.
fn opened(files: Vec<(&str, &str)>) -> ProjectFiles {
    let manifest = ("zap.toml", "[package]\nname = \"divider\"\n");
    let files = [manifest].into_iter().chain(files);
    ProjectFiles {
        name: "divider".to_owned(),
        root: "src/main.zap".to_owned(),
        files: files.map(|(p, t)| (p.to_owned(), t.to_owned())).collect(),
        std: zap_lang::project::stdlib::embedded(),
        ..ProjectFiles::default()
    }
}

struct Harness {
    editor: Editor,
    next: u64,
}

impl Harness {
    fn new() -> Harness {
        Harness {
            editor: Editor::open(project()).unwrap(),
            next: 100,
        }
    }

    fn send(&mut self, client: ClientId, request: Request) -> Vec<Output> {
        self.next += 1;
        let message = ClientMessage {
            id: RequestId(self.next),
            request,
        };
        self.editor.handle(Input::Message(client, message))
    }

    fn join(&mut self, client: ClientId, name: &str, role: Role) -> SessionInfo {
        self.editor.handle(Input::Connect(client, Authority::Owner));
        let out = self.send(client, Request::Hello(Hello::new(name, role)));
        let info = to(&out, client)
            .into_iter()
            .find_map(|m| match m {
                ServerMessage::Welcome { info, .. } => Some(info),
                _ => None,
            })
            .expect("welcome");
        let out = self.send(
            client,
            Request::Subscribe(Subscription::all(vec![ViewKey::root_sheet(), ViewKey::Board])),
        );
        let snapshot = snapshot(&out, client);
        assert_eq!(snapshot.scenes.len(), 2);
        *info
    }

    fn revision(&self) -> Revision {
        self.editor.revision()
    }
}

fn to(out: &[Output], client: ClientId) -> Vec<ServerMessage> {
    out.iter()
        .filter_map(|o| match o {
            Output::Send(c, m) if *c == client => Some(m.clone()),
            _ => None,
        })
        .collect()
}

fn snapshot(out: &[Output], client: ClientId) -> Snapshot {
    to(out, client)
        .into_iter()
        .find_map(|m| match m {
            ServerMessage::Snapshot { snapshot, .. } => Some(snapshot),
            _ => None,
        })
        .expect("snapshot")
}

fn deltas(out: &[Output], client: ClientId) -> Vec<Delta> {
    to(out, client)
        .into_iter()
        .filter_map(|m| match m {
            ServerMessage::Delta(d) => Some(d),
            _ => None,
        })
        .collect()
}

fn reply(out: &[Output], client: ClientId) -> Reply {
    to(out, client)
        .into_iter()
        .find_map(|m| match m {
            ServerMessage::Reply { reply, .. } => Some(reply),
            _ => None,
        })
        .expect("reply")
}

fn failed_code(reply: &Reply) -> &str {
    match reply {
        Reply::Failed { code, .. } => code,
        other => panic!("not refused: {other:?}"),
    }
}

/// Replaces the first `from` in `src/main.zap` with `to`, against `base`.
fn replace(text: &str, from: &str, to: &str, base: Revision) -> Request {
    let start = u32::try_from(text.find(from).expect("text")).unwrap();
    Request::EditText(EditText::new(
        base,
        vec![FileChange {
            path: "src/main.zap".to_owned(),
            change: Change::Edit {
                edits: vec![TextRange {
                    start,
                    end: start + u32::try_from(from.len()).unwrap(),
                    insert: to.to_owned(),
                }],
            },
        }],
    ))
}

fn place(x_nm: i64) -> Request {
    Request::Apply(Apply::new(vec![Operation::SetPlacement {
        instance: ObjectPath::parse("Main.r_top"),
        x_nm,
        y_nm: 2_000_000,
        rot_udeg: 0,
        side: Side::Top,
        locked: false,
    }]))
}

#[test]
fn the_project_opens_clean() {
    let h = Harness::new();
    assert!(
        h.editor
            .findings()
            .iter()
            .all(|r| r.severity != zap_base::diag::Severity::Error),
        "{:?}",
        h.editor.findings()
    );
    assert_eq!(h.revision(), Revision(0));
    assert!(!h.editor.is_pending());
}

#[test]
fn a_writers_text_change_reaches_the_viewer_as_findings_and_scene_changes() {
    let mut h = Harness::new();
    let writer = h.join(WRITER, "charlie", Role::Writer);
    let viewer = h.join(VIEWER, "watcher", Role::Viewer);
    assert_eq!(writer.you.role, Role::Writer);
    assert_eq!(viewer.you.role, Role::Viewer);
    assert_eq!(writer.root_component, "Main");

    // 47 kΩ on top breaks the divider's assertion and changes the value the symbol shows.
    let out = h.send(WRITER, replace(MAIN, "10kΩ ± 1%", "47kΩ ± 1%", Revision(0)));
    assert!(reply(&out, WRITER).is_done());
    let seen = deltas(&out, VIEWER);
    assert_eq!(seen.len(), 1);
    let delta = seen.first().unwrap();
    assert_eq!((delta.base, delta.revision), (Revision(0), Revision(1)));
    assert_eq!(
        delta.cause,
        Cause::Text {
            by: "charlie".to_owned()
        }
    );
    let findings = delta.findings.as_ref().expect("the findings changed");
    assert!(
        findings
            .iter()
            .any(|r| r.severity == zap_base::diag::Severity::Error),
        "{findings:?}"
    );
    assert!(
        delta.scenes.iter().any(|s| s.view == ViewKey::root_sheet()),
        "the schematic shows the new value"
    );
    assert_eq!(delta.files.len(), 1);
    assert!(h.editor.text("src/main.zap").unwrap().contains("47kΩ"));
    // Written through at once, before anyone is told.
    let Some(Output::Write(written)) = out.first() else {
        panic!("{out:?}");
    };
    assert_eq!(written.len(), 1);
    assert!(written[0].text.as_ref().unwrap().contains("47kΩ"));
    assert_eq!(written[0].was.as_deref(), Some(MAIN));
    assert!(!h.editor.is_pending());
}

#[test]
fn a_viewer_cannot_write_but_can_dry_run() {
    let mut h = Harness::new();
    h.join(WRITER, "charlie", Role::Writer);
    h.join(VIEWER, "watcher", Role::Viewer);
    let out = h.send(VIEWER, replace(MAIN, "10kΩ", "1kΩ", Revision(0)));
    assert_eq!(failed_code(&reply(&out, VIEWER)), codes::READ_ONLY);
    assert!(deltas(&out, WRITER).is_empty());
    for request in [
        Request::Undo,
        Request::Redo,
        Request::Accept {
            proposal: zap_protocol::ProposalId(1),
        },
        place(0),
    ] {
        let out = h.send(VIEWER, request);
        assert_eq!(failed_code(&reply(&out, VIEWER)), codes::READ_ONLY);
    }
    let Request::Apply(mut apply) = place(1_000_000) else {
        unreachable!()
    };
    apply.dry_run = true;
    // The rules have run, which is a revision of its own.
    h.editor.settle();
    let before = h.revision();
    // The board is laid out for the answer, off the editor's thread.
    let mut out = h.send(VIEWER, Request::Apply(apply));
    out.extend(h.editor.settle());
    assert!(reply(&out, VIEWER).is_done());
    assert_eq!(h.revision(), before);
}

#[test]
fn everyone_who_asks_to_write_writes() {
    let mut h = Harness::new();
    h.join(WRITER, "a", Role::Writer);
    let second = h.join(VIEWER, "a", Role::Writer);
    assert_eq!((second.you.role, second.you.name.as_str()), (Role::Writer, "a#2"));
    let third = h.join(ClientId(3), "c", Role::Writer);
    assert_eq!(third.you.role, Role::Writer);
    // Who only asks to look does not write.
    let watcher = h.join(ClientId(4), "d", Role::Viewer);
    assert_eq!(watcher.you.role, Role::Viewer);
}

#[test]
fn requests_before_hello_are_refused() {
    let mut h = Harness::new();
    h.editor.handle(Input::Connect(WRITER, Authority::Owner));
    let out = h.send(WRITER, Request::Undo);
    assert_eq!(failed_code(&reply(&out, WRITER)), codes::NO_HELLO);
    let mut old = Hello::new("x", Role::Writer);
    old.protocol = 0;
    let out = h.send(WRITER, Request::Hello(old));
    assert_eq!(failed_code(&reply(&out, WRITER)), codes::PROTOCOL);
}

#[test]
fn an_operation_is_undone_and_redone() {
    let mut h = Harness::new();
    h.join(WRITER, "charlie", Role::Writer);
    h.join(VIEWER, "watcher", Role::Viewer);
    let out = h.send(WRITER, place(5_000_000));
    assert!(reply(&out, WRITER).is_done(), "{:?}", reply(&out, WRITER));
    let delta = deltas(&out, VIEWER).pop().unwrap();
    assert_eq!(
        delta.cause,
        Cause::Operation {
            by: "charlie".to_owned(),
            names: vec!["place".to_owned()]
        }
    );
    assert!(
        delta.scenes.iter().any(|s| s.view == ViewKey::Board),
        "the part moved on the board"
    );
    let layout = h.editor.text("src/main.pcb.zap").expect("layout file");
    assert!(layout.contains("place(r_top, at: (5mm, 2mm))"), "{layout}");

    let out = h.send(WRITER, Request::Undo);
    assert!(reply(&out, WRITER).is_done());
    assert_eq!(h.editor.text("src/main.pcb.zap"), None);
    let undone = deltas(&out, VIEWER).pop().unwrap();
    assert_eq!(
        undone.cause,
        Cause::Undo {
            by: "charlie".to_owned()
        }
    );
    assert!(matches!(
        undone.files.first().map(|f| f.change.clone()),
        Some(Change::Delete)
    ));

    let out = h.send(WRITER, Request::Redo);
    assert!(reply(&out, WRITER).is_done());
    assert_eq!(
        h.editor.text("src/main.pcb.zap").as_deref(),
        Some(layout.as_str())
    );
    assert_eq!(h.revision(), Revision(3));

    let out = h.send(WRITER, Request::Redo);
    assert_eq!(failed_code(&reply(&out, WRITER)), "ops.nothing_to_redo");
}

/// A rename leaves a `moved` once the old name was committed. That it is on disk is not enough.
#[test]
fn a_rename_writes_moved_for_what_was_committed() {
    let mut h = Harness::new();
    h.join(WRITER, "charlie", Role::Writer);
    let mut run = |op: Option<Operation>| {
        match op {
            Some(op) => {
                let out = h.send(WRITER, Request::Apply(Apply::new(vec![op])));
                assert!(reply(&out, WRITER).is_done(), "{:?}", reply(&out, WRITER));
            }
            // A commit moves `HEAD` and changes no file.
            None => assert_eq!(h.editor.handle(Input::Head(Vec::new())), []),
        }
        h.editor.text("src/main.zap").unwrap()
    };
    let rename = |from: &str, to: &str| {
        Some(Operation::RenameDeclaration {
            path: ObjectPath::parse(from),
            new_name: to.to_owned(),
        })
    };
    run(Some(Operation::AddInstance {
        component: "Resistor".to_owned(),
        name: "r1".to_owned(),
        args: vec![("value".to_owned(), "1kΩ ± 1%".to_owned())],
        in_component: Some("Main".to_owned()),
    }));
    let text = run(rename("Main.r1", "r_new"));
    assert!(
        text.contains("let r_new = ") && !text.contains("moved "),
        "{text}"
    );
    run(None);
    let text = run(rename("Main.r_new", "r_load"));
    assert!(text.contains("  moved r_new -> r_load\n"), "{text}");
}

#[test]
fn a_file_changed_on_disk_is_taken_in_and_our_own_writes_are_not() {
    let mut h = Harness::new();
    h.join(WRITER, "charlie", Role::Writer);
    h.join(VIEWER, "watcher", Role::Viewer);
    let changed = MAIN.replace("5V ± 5%", "12V ± 5%");
    let out = h.editor.handle(Input::Disk(vec![DiskChange {
        path: "src/main.zap".to_owned(),
        text: Some(changed.clone()),
    }]));
    let delta = deltas(&out, VIEWER).pop().expect("delta");
    assert_eq!(delta.cause, Cause::Disk);
    assert_eq!(h.editor.text("src/main.zap").as_deref(), Some(changed.as_str()));
    assert!(!h.editor.is_pending());

    // The same text again, or a file that is not a project source, changes nothing.
    let out = h.editor.handle(Input::Disk(vec![
        DiskChange {
            path: "src/main.zap".to_owned(),
            text: Some(changed.clone()),
        },
        DiskChange {
            path: "out/x.svg".to_owned(),
            text: Some("<svg/>".to_owned()),
        },
    ]));
    assert!(out.is_empty());

    // A change is written; the watcher's echo of that write is ignored.
    let out = h.send(WRITER, replace(&changed, "12V", "9V", h.revision()));
    assert!(reply(&out, WRITER).is_done());
    let Some(Output::Write(written)) = out.first() else {
        panic!("{out:?}");
    };
    assert_eq!(written[0].path, "src/main.zap");
    let out = h.editor.handle(Input::Disk(vec![DiskChange {
        path: written[0].path.clone(),
        text: written[0].text.clone(),
    }]));
    assert!(out.is_empty());
    assert!(!h.editor.is_pending());
}

#[test]
fn edits_against_an_older_revision_are_moved_past_newer_changes() {
    let mut h = Harness::new();
    h.join(WRITER, "charlie", Role::Writer);
    // Someone changes the top of the file on disk; the writer still edits against revision 0.
    let changed = MAIN.replacen("// A voltage divider", "// A divider", 1);
    h.editor.handle(Input::Disk(vec![DiskChange {
        path: "src/main.zap".to_owned(),
        text: Some(changed),
    }]));
    let out = h.send(WRITER, replace(MAIN, "5V ± 5%", "3.3V ± 5%", Revision(0)));
    assert!(reply(&out, WRITER).is_done(), "{:?}", reply(&out, WRITER));
    let text = h.editor.text("src/main.zap").unwrap();
    assert!(
        text.starts_with("// A divider") && text.contains("3.3V ± 5%"),
        "{text}"
    );

    // An edit of the property the newer change touched becomes a proposal; typing is refused, the text editor
    // still has it.
    let edit = replace(MAIN, "// A voltage divider", "// B", Revision(0));
    let Request::EditText(mut typed) = edit.clone() else {
        unreachable!()
    };
    typed.live = true;
    let out = h.send(WRITER, Request::EditText(typed));
    assert_eq!(failed_code(&reply(&out, WRITER)), codes::STALE);
    let out = h.send(WRITER, edit);
    assert!(matches!(reply(&out, WRITER), Reply::Proposed { .. }), "{out:?}");
    assert_eq!(h.editor.text("src/main.zap").unwrap(), text);
}

#[test]
fn edits_outside_the_project_are_refused() {
    let mut h = Harness::new();
    h.join(WRITER, "charlie", Role::Writer);
    let out = h.send(
        WRITER,
        Request::EditText(EditText::new(
            Revision(0),
            vec![FileChange {
                path: "std/units.zap".to_owned(),
                change: Change::Delete,
            }],
        )),
    );
    assert_eq!(failed_code(&reply(&out, WRITER)), codes::BAD_EDIT);
}

#[test]
fn the_same_inputs_give_the_same_outputs() {
    let run = || {
        let mut h = Harness::new();
        h.join(WRITER, "charlie", Role::Writer);
        h.join(VIEWER, "watcher", Role::Viewer);
        let mut all = Vec::new();
        all.extend(h.send(WRITER, replace(MAIN, "10kΩ ± 1%", "22kΩ ± 1%", Revision(0))));
        all.extend(h.send(WRITER, place(3_000_000)));
        all.extend(h.send(WRITER, Request::Undo));
        all
    };
    assert_eq!(run(), run());
}

/// The incremental path gives the findings a cold analysis of the same files gives.
#[test]
fn findings_after_edits_equal_a_cold_analysis() {
    let mut h = Harness::new();
    h.join(WRITER, "charlie", Role::Writer);
    h.send(WRITER, replace(MAIN, "10kΩ ± 1%", "47kΩ ± 1%", Revision(0)));
    h.send(WRITER, place(4_000_000));
    let mut files: Vec<(String, Vec<u8>)> = h
        .editor
        .files()
        .into_iter()
        .map(|p| {
            let text = h.editor.text(&p).unwrap();
            (p, text.into_bytes())
        })
        .collect();
    files.extend(
        zap_lang::project::stdlib::embedded()
            .into_iter()
            .map(|(name, text)| (format!("std/{name}"), text.into_bytes())),
    );
    let world = zap_base::world::MemoryWorld::from_files(files).unwrap();
    let root = zap_base::world::World::resolve(
        &world,
        &zap_base::world::Root::Project,
        &zap_base::world::VPath::new("src/main.zap").unwrap(),
    )
    .unwrap();
    let build = zap_build::Build::new(
        std::sync::Arc::new(world),
        root,
        zap_build::BuildOptions::default(),
    );
    let cold = build.analysis(zap_build::Checks::Design);
    assert_eq!(h.editor.findings(), cold.reports.as_slice());
    assert!(!cold.reports.is_empty());
}

fn answer(out: &[Output], client: ClientId) -> Answer {
    to(out, client)
        .into_iter()
        .find_map(|m| match m {
            ServerMessage::Answer { answer, .. } => Some(*answer),
            _ => None,
        })
        .expect("answer")
}

#[test]
fn an_agent_proposes_next_to_the_person_and_is_shown_as_an_agent() {
    let mut h = Harness::new();
    h.join(WRITER, "charlie", Role::Writer);
    h.editor.handle(Input::Connect(VIEWER, Authority::Owner));
    let out = h.send(VIEWER, Request::Hello(Hello::agent("claude")));
    let ServerMessage::Welcome { info, .. } = to(&out, VIEWER).remove(0) else {
        panic!("welcome")
    };
    assert_eq!(
        (info.you.role, info.you.kind, info.you.rights.level),
        (Role::Viewer, ParticipantKind::Agent, Level::Propose)
    );
    // Another person writes too.
    let third = h.join(ClientId(3), "dora", Role::Writer);
    assert_eq!(third.you.role, Role::Writer);
    let agent = h
        .editor
        .participants()
        .into_iter()
        .find(|p| p.name == "claude")
        .unwrap();
    assert_eq!(agent.kind, ParticipantKind::Agent);
    // The agent's change waits for the person.
    let text = h.editor.text("src/main.zap").unwrap();
    let out = h.send(VIEWER, replace(&text, "10kΩ", "22kΩ", h.revision()));
    let Reply::Proposed { proposal, .. } = reply(&out, VIEWER) else {
        panic!("not proposed")
    };
    let told = &deltas(&out, WRITER)[0];
    assert_eq!((&told.cause, told.files.len()), (&Cause::Proposals, 0));
    assert_eq!(told.proposals.as_ref().unwrap()[0].id, proposal);
    let out = h.send(WRITER, Request::Accept { proposal });
    assert_eq!(
        deltas(&out, WRITER)[0].cause,
        Cause::Accept {
            by: "charlie".to_owned(),
            author: "claude".to_owned()
        }
    );
}

#[test]
fn queries_answer_from_the_elaborated_design() {
    let mut h = Harness::new();
    h.join(VIEWER, "watcher", Role::Viewer);
    let out = h.send(VIEWER, Request::Query(Query::Instances { prefix: None }));
    let QueryResult::Instances(instances) = answer(&out, VIEWER).result else {
        panic!("instances")
    };
    let names: Vec<&str> = instances.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(names, ["r_bottom", "r_top"]);
    assert_eq!(instances[0].component, "Resistor");
    assert!(
        instances[0].params.get("value").is_some_and(|v| v.contains("10")),
        "{instances:?}"
    );
    assert_eq!(instances[0].location.as_ref().unwrap().file, "src/main.zap");

    let out = h.send(
        VIEWER,
        Request::Query(Query::Explain {
            path: "r_top.value".to_owned(),
        }),
    );
    let answer_ = answer(&out, VIEWER);
    assert!(answer_.current);
    let QueryResult::Explain(explanation) = answer_.result else {
        panic!("explanation")
    };
    assert!(explanation.value.contains("10"), "{explanation:?}");
    let stated = explanation
        .bounds
        .iter()
        .find(|b| b.origin == "stated")
        .expect("the written value");
    assert_eq!(stated.location.as_ref().unwrap().file, "src/main.zap");
    assert!(
        stated.source.as_deref().is_some_and(|s| s.contains("10kΩ")),
        "{stated:?}"
    );

    let out = h.send(
        VIEWER,
        Request::Query(Query::Nets {
            prefix: Some("r_top".to_owned()),
        }),
    );
    let QueryResult::Nets(nets) = answer(&out, VIEWER).result else {
        panic!("nets")
    };
    assert!(
        nets.iter().all(|n| n.pins.iter().any(|p| p.starts_with("r_top"))),
        "{nets:?}"
    );
    let out = h.send(
        VIEWER,
        Request::Query(Query::Fields {
            prefix: Some("r_top".to_owned()),
        }),
    );
    let QueryResult::Fields(fields) = answer(&out, VIEWER).result else {
        panic!("fields")
    };
    assert!(fields.iter().any(|f| f.path == "r_top.value" && !f.empty));
    let out = h.send(VIEWER, Request::Query(Query::Netlist));
    assert!(matches!(answer(&out, VIEWER).result, QueryResult::Netlist(text) if text.contains("r_top")));

    let out = h.send(
        VIEWER,
        Request::Query(Query::Explain {
            path: "r_top.nothing".to_owned(),
        }),
    );
    assert_eq!(failed_code(&reply(&out, VIEWER)), codes::UNKNOWN_PATH);
}

/// The texts of values are shared between instances: each instance says what it says when asked for alone.
#[test]
fn all_instances_say_what_each_says_alone() {
    let design = zap_test::designs::blocks(&zap_test::designs::Shape {
        blocks: 5,
        files: 2,
        channels: 3,
    });
    let files: Vec<(String, String)> = design
        .files
        .into_iter()
        .map(|(path, text)| (format!("src/{path}"), text))
        .collect();
    let files = files.iter().map(|(path, text)| (path.as_str(), text.as_str()));
    let mut h = Harness {
        editor: Editor::open(opened(files.collect())).unwrap(),
        next: 100,
    };
    h.join(VIEWER, "watcher", Role::Viewer);
    let mut ask = |prefix: Option<String>| {
        let out = h.send(VIEWER, Request::Query(Query::Instances { prefix }));
        match answer(&out, VIEWER).result {
            QueryResult::Instances(instances) => instances,
            other => panic!("{other:?}"),
        }
    };
    let all = ask(None);
    assert!(all.len() > 100, "{}", all.len());
    for instance in &all {
        assert!(instance.location.is_some(), "{instance:?}");
        let alone = ask(Some(instance.path.clone()));
        assert_eq!(alone.iter().find(|i| i.path == instance.path), Some(instance));
    }
}

#[test]
fn inspecting_answers_a_tree_in_the_reader_language() {
    let mut h = Harness::new();
    h.join(VIEWER, "watcher", Role::Viewer);
    let mut inspect = |path: &str, language: &str| {
        let query = Query::Inspect {
            path: path.to_owned(),
            language: Some(language.to_owned()),
        };
        let out = h.send(VIEWER, Request::Query(query));
        let QueryResult::Inspect(inspection) = answer(&out, VIEWER).result else {
            panic!("inspection")
        };
        *inspection
    };
    let english = inspect("r_top", "en");
    let chinese = inspect("r_top", "zh");
    assert_eq!(english.component.as_deref(), Some("Resistor"));
    assert!(english.label.is_some());
    assert_ne!(english.label, chinese.label);
    let kinds: Vec<SectionKind> = english.sections.iter().map(|s| s.kind).collect();
    assert!(kinds.is_sorted(), "{kinds:?}");
    let node = |of: &Inspection, kind, name: &str| {
        let section = of.sections.iter().find(|s| s.kind == kind).expect("section");
        let found = section.nodes.iter().find(|n| n.name == name);
        found.unwrap_or_else(|| panic!("{name} in {section:?}")).clone()
    };
    let value = node(&english, SectionKind::Parameters, "value");
    assert_eq!(value.path, "r_top.value");
    assert!(value.value.is_some_and(|v| v.contains("10")));
    // The name is the source's in every language, the label the reader's.
    let (a, a_zh) = (
        node(&english, SectionKind::Ports, "a"),
        node(&chinese, SectionKind::Ports, "a"),
    );
    assert!(a.label.is_some() && a.label != a_zh.label, "{a:?} {a_zh:?}");
    assert!(
        a.children.iter().any(|c| c.kind == InspectKind::Connection),
        "{a:?}"
    );
    let net = inspect(
        &a.children
            .iter()
            .find(|c| c.kind == InspectKind::Connection)
            .unwrap()
            .path
            .clone(),
        "en",
    );
    assert_eq!(net.sections.len(), 1);
    let [on_net] = net.sections[0].nodes.as_slice() else {
        panic!("{net:?}")
    };
    assert!(
        on_net.children.iter().any(|c| c.kind == InspectKind::Field),
        "{on_net:?}"
    );

    let query = Query::Inspect {
        path: "nothing".to_owned(),
        language: None,
    };
    let out = h.send(VIEWER, Request::Query(query));
    assert_eq!(failed_code(&reply(&out, VIEWER)), codes::UNKNOWN_PATH);
}

#[test]
fn headlines_come_for_the_codes_that_have_one() {
    let mut h = Harness::new();
    h.join(VIEWER, "watcher", Role::Viewer);
    let query = Query::Headlines {
        codes: vec!["erc.no_driver".to_owned(), "no.such.code".to_owned()],
        language: "zh".to_owned(),
    };
    let out = h.send(VIEWER, Request::Query(query));
    let QueryResult::Headlines(headlines) = answer(&out, VIEWER).result else {
        panic!("headlines")
    };
    assert_eq!(headlines.keys().collect::<Vec<_>>(), ["erc.no_driver"]);

    let query = Query::Headlines {
        codes: vec!["ops.*".to_owned()],
        language: "zh".to_owned(),
    };
    let out = h.send(VIEWER, Request::Query(query));
    let QueryResult::Headlines(headlines) = answer(&out, VIEWER).result else {
        panic!("headlines")
    };
    assert!(headlines.contains_key("ops.locked"));
    assert!(
        headlines.keys().all(|code| code.starts_with("ops.")),
        "{headlines:?}"
    );
}

#[test]
fn the_component_catalog_is_answered_from_std() {
    let mut h = Harness::new();
    h.join(VIEWER, "watcher", Role::Viewer);
    let args = [("words", "capacitor"), ("source", "std")];
    let args = args.map(|(name, text)| (name.to_owned(), text.into())).into();
    let out = h.send(VIEWER, Request::Query(Query::read("parts", &args).unwrap()));
    let QueryResult::Parts(found) = answer(&out, VIEWER).result else {
        panic!("parts")
    };
    let items: Vec<_> = found.hits.iter().filter_map(|hit| hit.component()).collect();
    assert!(
        items.iter().any(|c| c.path == "std::passive::Capacitor"),
        "{items:?}"
    );
    assert!(items.iter().all(|c| !c.path.ends_with("::Resistor")));
}

/// A block's sheet offers its symbols for moving; a move is written in the block's schematic file and
/// shows on the block's sheet.
#[test]
fn a_symbol_on_a_block_sheet_moves_in_the_block_schematic_file() {
    let main = "use ./bar::Bar\n\nboard Main() {\n  let b = Bar()\n}\n";
    let bar = "\
use std::units::*
use std::passive::Resistor

module Bar() {
  let r1 = Resistor(value: 1kΩ)
}
";
    let files = opened(vec![("src/main.zap", main), ("src/bar.zap", bar)]);
    let mut h = Harness {
        editor: Editor::open(files).unwrap(),
        next: 100,
    };
    h.join(WRITER, "charlie", Role::Writer);
    let sheet = ViewKey::Schematic {
        sheet: "b".to_owned(),
    };
    let r1 = |h: &mut Harness| {
        let out = h.send(WRITER, Request::Subscribe(Subscription::all(vec![sheet.clone()])));
        let snapshot = snapshot(&out, WRITER);
        let scene = snapshot
            .scenes
            .iter()
            .find(|s| s.view == sheet)
            .expect("the block's sheet");
        scene
            .objects
            .iter()
            .find(|o| o.path == "b.r1")
            .expect("r1 on the block's sheet")
            .clone()
    };
    let before = r1(&mut h);
    assert_eq!(before.place_as.as_deref(), Some("Bar.r1"));

    let out = h.send(
        WRITER,
        Request::Apply(Apply::new(vec![Operation::SetSymbolPlacement {
            instance: ObjectPath::parse("Bar.r1"),
            x_nm: 20_320_000,
            y_nm: 10_160_000,
            rot_udeg: Some(90_000_000),
            mirror: false,
        }])),
    );
    assert!(
        matches!(reply(&out, WRITER), Reply::Done { .. }),
        "{:?}",
        reply(&out, WRITER)
    );
    let after = r1(&mut h);
    assert_eq!((after.at.x.0, after.at.y.0), (20_320_000, 10_160_000));
    assert_eq!(after.rotation.0, 90_000_000);
    assert_eq!(
        h.editor.text("src/bar.sch.zap").as_deref(),
        Some("place(r1, at: (20.32mm, 10.16mm), rot: 90deg)\n")
    );
    assert_eq!(h.editor.text("src/main.sch.zap"), None);
}

/// A block's sheet says which component it shows and the file that declares it (where a client's edits on
/// the sheet go); its names are design paths below the instance, the net through a port is the outer one.
#[test]
fn a_block_sheet_names_its_component_and_file() {
    let main =
        "use std::electrical::Net\nuse ./bar::Bar\n\nboard Main() {\n  net x\n  let b = Bar() { p: x }\n}\n";
    let bar = "\
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Bar() {
  port p: Net
  net mid
  let r1 = Resistor(value: 1kΩ)
  let r2 = Resistor(value: 1kΩ)
  connect p, r1.a
  connect r1.b, mid, r2.a
}
";
    let files = opened(vec![("src/main.zap", main), ("src/bar.zap", bar)]);
    let mut h = Harness {
        editor: Editor::open(files).unwrap(),
        next: 100,
    };
    h.join(WRITER, "charlie", Role::Writer);
    let sheet = ViewKey::Schematic {
        sheet: "b".to_owned(),
    };
    let out = h.send(
        WRITER,
        Request::Subscribe(Subscription::all(vec![ViewKey::root_sheet(), sheet.clone()])),
    );
    let snapshot = snapshot(&out, WRITER);
    let scene = |view: &ViewKey| snapshot.scenes.iter().find(|s| &s.view == view).unwrap();
    let block = scene(&sheet)
        .header
        .block
        .clone()
        .expect("the block of the sheet");
    assert_eq!(
        (block.component.as_str(), block.file.as_str()),
        ("Bar", "src/bar.zap")
    );
    assert_eq!(scene(&ViewKey::root_sheet()).header.block, None);
    let names: BTreeSet<(zap_protocol::scene::PickKind, &str)> = scene(&sheet)
        .picks
        .iter()
        .map(|(_, p)| (p.kind, p.name.as_str()))
        .collect();
    use zap_protocol::scene::PickKind;
    for expected in [
        (PickKind::Instance, "b.r1"),
        (PickKind::Pin, "b.r1.a"),
        (PickKind::Port, "b.p"),
        (PickKind::Net, "b.mid"),
        (PickKind::Net, "b.p"),
    ] {
        assert!(names.contains(&expected), "{expected:?} in {names:?}");
    }
    // The root's net `x` is `p` inside the block: picked by the port, as the block's body names it.
    assert!(!names.contains(&(PickKind::Net, "x")), "{names:?}");
}

/// The example `examples/sensor-node`, its sources (by path) changed by `edit`.
fn sensor_node(edit: impl FnOnce(&mut BTreeMap<String, String>)) -> zap_lang::outcome::Elaborated {
    let mut files: BTreeMap<String, String> = designs::example("sensor-node").into_iter().collect();
    edit(&mut files);
    designs::clean(&files.into_iter().collect::<Vec<_>>())
}

/// sensor-node with a net `drive0` declared in `LedBar` and labelled in its schematic file: the `bar` sheet draws it
/// with `output` labels at both its pins instead of a wire (as the root sheet does with its stated
/// `label(boot, style: input)`), and the nets that come into the block by its ports are picked by the port.
#[test]
fn a_block_sheet_draws_stated_labels_and_picks_port_nets_by_the_port() {
    let e = sensor_node(|files| {
        let block = files.get_mut("src/led_bar.zap").unwrap();
        *block = block
            .replace("  port data: [Net; n]\n", "  port data: [Net; n]\n  net drive0\n")
            .replace("  assert n *", "  connect drive0, led[0].anode\n  assert n *");
        assert!(block.contains("net drive0") && block.contains("connect drive0"));
        let label = "label(drive0, style: output)\n".to_owned();
        assert_eq!(files.insert("src/led_bar.sch.zap".to_owned(), label), None);
    });
    let options = zap_session::editor::views::schematic_options(&e, None);
    let labels = |sheet: &zap_model::Path| -> BTreeSet<(String, String, String)> {
        zap_session::schematic::realize(&e.design, sheet, &options)
            .labels
            .iter()
            .filter_map(|l| {
                Some((
                    l.net.clone(),
                    l.pin.as_ref()?.to_string(),
                    format!("{:?}", l.kind),
                ))
            })
            .collect()
    };
    let bar = zap_model::Path::parse("bar").unwrap();
    let on_bar = labels(&bar);
    for pin in ["bar.led[0].anode", "bar.r[0].b"] {
        let label = ("bar.drive0".to_owned(), pin.to_owned(), "Output".to_owned());
        assert!(on_bar.contains(&label), "{label:?} in {on_bar:?}");
    }
    let on_root = labels(&zap_model::Path::root());
    for pin in ["flash.cs", "mcu.qspi_ss"] {
        let label = ("boot".to_owned(), pin.to_owned(), "Input".to_owned());
        assert!(on_root.contains(&label), "{label:?} in {on_root:?}");
    }
    let nets: BTreeSet<String> = zap_session::schematic::realize(&e.design, &bar, &options)
        .picks
        .values()
        .filter_map(|t| match t {
            zap_scene::schematic::PickTarget::Net(n) => Some(n.clone()),
            _ => None,
        })
        .collect();
    for net in ["bar.rail.gnd", "bar.rail.vcc", "bar.drive0", "bar.data[0]"] {
        assert!(nets.contains(net), "{net} in {nets:?}");
    }
    assert!(!nets.contains("gnd") && !nets.contains("rail.vcc"), "{nets:?}");
}

/// A text and the corners of the box it covers.
type TextBox = (String, (i64, i64), (i64, i64));

/// The texts of a schematic scene and the boxes they cover ([`zap_scene::Text::bounds`]), shrunk by a
/// tenth of their height so texts that merely touch do not count. A text drawn twice in one place (its
/// glow under it) counts once.
fn text_boxes(scene: &zap_scene::Scene) -> Vec<TextBox> {
    scene
        .layers
        .values()
        .filter(|layer| layer.visible)
        .flat_map(|layer| &layer.items)
        .filter_map(|item| match &item.shape {
            zap_scene::Shape::Text(text) if !text.text.trim().is_empty() => {
                let (lo, hi) = text.bounds();
                let d = text.height.0.abs() / 10;
                Some((
                    text.text.clone(),
                    (lo.x.0 + d, lo.y.0 + d),
                    (hi.x.0 - d, hi.y.0 - d),
                ))
            }
            _ => None,
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// sensor-node's sheets as `zap view --schematic` draws them: no two texts overlap, a curated part shows
/// its part number (not its `PartId` record), a block's sheet names its own nets without the block's
/// path, and the drawing is no bigger than what is on it.
#[test]
fn the_sensor_node_schematic_has_no_overlapping_texts() {
    let e = sensor_node(|_| {});
    let options = zap_session::editor::views::schematic_options(&e, None);
    for sheet in ["", "bar"] {
        let path = zap_model::Path::parse(sheet).unwrap_or_else(zap_model::Path::root);
        let drawn = zap_session::schematic::realize(&e.design, &path, &options);
        let scene = drawn.scene;
        let boxes = text_boxes(&scene);
        let mut overlaps = Vec::new();
        for (i, a) in boxes.iter().enumerate() {
            for b in &boxes[i + 1..] {
                if a.1.0 < b.2.0 && b.1.0 < a.2.0 && a.1.1 < b.2.1 && b.1.1 < a.2.1 {
                    overlaps.push((a.0.clone(), b.0.clone()));
                }
            }
        }
        assert_eq!(overlaps, Vec::<(String, String)>::new(), "sheet `{sheet}`");
        let texts: BTreeSet<&str> = boxes.iter().map(|b| b.0.as_str()).collect();
        assert!(!texts.iter().any(|t| t.contains("PartId")), "{texts:?}");
        if sheet == "bar" {
            assert!(!texts.iter().any(|t| t.starts_with("bar.")), "{texts:?}");
        } else {
            assert!(texts.contains("ZHCS1000TA"), "{texts:?}");
        }
        // The extent is the drawing's: sensor-node's root sheet is about 32 cm by 23 cm, and what is open on it makes
        // it larger by no more than its own size.
        let (lo, hi) = scene.bounds_2d().unwrap();
        let open = |axis: fn(Point2) -> Nm| -> i64 {
            let sizes = drawn.open.iter().map(|o| axis(o.max).0 - axis(o.min).0);
            sizes.sum()
        };
        assert_eq!(drawn.open.len(), usize::from(sheet.is_empty()));
        assert!(
            hi.x.0 - lo.x.0 < 400_000_000 + open(|p| p.x) && hi.y.0 - lo.y.0 < 300_000_000 + open(|p| p.y),
            "{lo:?} {hi:?}"
        );
    }
}

#[test]
fn a_footprint_that_goes_missing_is_a_finding_until_it_is_back() {
    const FILE: &str = "footprints/Odd.kicad_mod";
    let land = "(footprint \"Odd\" (layer \"F.Cu\")
  (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\"))
  (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\")))\n";
    let mut files = project();
    files.files[1].1 = MAIN
        .replace("use std::units::*\n", "use std::units::*\nuse std::package::*\n")
        .replacen("1%)", "1%, package: Fixed(\"Odd\"))", 1);
    files.files.push((FILE.to_owned(), land.to_owned()));
    let mut editor = Editor::open(files).unwrap();
    let missing = |editor: &Editor| {
        let found = editor
            .findings()
            .iter()
            .filter(|r| r.code == "footprint.unknown_package");
        found.count()
    };
    assert_eq!(missing(&editor), 0);
    let listed = |bytes| {
        Input::Documents(vec![DocumentChange {
            path: FILE.to_owned(),
            bytes,
        }])
    };
    editor.handle(listed(None));
    assert_eq!(missing(&editor), 1);
    let out = editor.handle(listed(Some(land.len() as u64)));
    assert!(
        out.iter()
            .any(|o| matches!(o, Output::Read { path } if path == FILE))
    );
    editor.handle(Input::Read {
        path: FILE.to_owned(),
        text: Ok(land.to_owned()),
    });
    assert_eq!(missing(&editor), 0);
}
