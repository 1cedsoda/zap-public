// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The file system, agents and people editing one project (docs 12, "Transactions and the journal" and "Merging on
//! the syntax tree"; docs 19, "The file system is a peer"): what merges, what becomes a proposal, what an unparseable
//! file stops, and whose steps an undo takes back.

use zap_protocol::op::{ObjectPath, Operation, Side};
use zap_protocol::{
    Apply, Cause, Change, ClientMessage, Delta, EditText, FileChange, Hello, ParticipantKind, Proposal,
    ProposalReason, Reply, Request, RequestId, Revision, Role, ServerMessage, Subscription, TextRange,
};
use zap_session::editor::{ClientId, DiskChange, Editor, FileWrite, Input, Output, ProjectFiles, codes};
use zap_session::ops::{Outcome, ParticipantId, Project, Session, Taken};
use zap_session::rights::Actor;
use zap_session::rights::Authority;

const MAIN: &str = "\
use std::electrical::Net

component R(value: Int, size: Int = 1) {
  port a: Net
  port b: Net
}

module Main() {
  port vin: Net
  net gnd: Net

  let r1 = R(value: 1, size: 1) { a: vin, b: gnd }
  let r2 = R(value: 2, size: 1) { a: vin, b: gnd }
}
";
const LAYOUT: &str = "place(r1, at: (1mm, 1mm))\nplace(r2, at: (2mm, 1mm))\n";
const MANIFEST: &str = "[package]\n";
const FILE: &str = "src/main.zap";
const BOARD: &str = "src/main.pcb.zap";

const ADA: ClientId = ClientId(1);
const CLAUDE: ClientId = ClientId(2);
/// A command attached to the session: it commits next to the person, as no agent does.
const TOOL: ClientId = ClientId(3);
/// A second person who writes.
const BOB: ClientId = ClientId(4);

/// An editor, a disk that does what it is told, a person and an agent.
struct World {
    editor: Editor,
    disk: std::collections::BTreeMap<String, String>,
    groups: Vec<Vec<FileWrite>>,
    next: u64,
}

impl World {
    fn new() -> World {
        let files = vec![
            (FILE.to_owned(), MAIN.to_owned()),
            (BOARD.to_owned(), LAYOUT.to_owned()),
            ("zap.toml".to_owned(), MANIFEST.to_owned()),
        ];
        let editor = Editor::open(ProjectFiles {
            name: "w".to_owned(),
            root: FILE.to_owned(),
            files: files.clone(),
            std: zap_lang::project::stdlib::embedded(),
            ..ProjectFiles::default()
        })
        .unwrap();
        let mut world = World {
            editor,
            disk: files.into_iter().collect(),
            groups: Vec::new(),
            next: 0,
        };
        world.input(Input::Connect(ADA, Authority::Owner));
        world.input(Input::Connect(CLAUDE, Authority::Owner));
        world.send(ADA, Request::Hello(Hello::new("ada", Role::Writer)));
        world.send(CLAUDE, Request::Hello(Hello::agent("claude")));
        world.input(Input::Connect(TOOL, Authority::Owner));
        let tool = Hello {
            kind: ParticipantKind::Cli,
            ..Hello::new("tool", Role::Writer)
        };
        world.send(TOOL, Request::Hello(tool));
        world.input(Input::Connect(BOB, Authority::Owner));
        world.send(BOB, Request::Hello(Hello::new("bob", Role::Writer)));
        world.send(ADA, Request::Subscribe(Subscription::all(Vec::new())));
        world
    }

    fn input(&mut self, input: Input) -> Vec<Output> {
        let out = self.editor.handle(input);
        for output in &out {
            if let Output::Write(files) = output {
                for file in files {
                    assert_eq!(self.disk.get(&file.path), file.was.as_ref(), "{}", file.path);
                    match &file.text {
                        Some(text) => self.disk.insert(file.path.clone(), text.clone()),
                        None => self.disk.remove(&file.path),
                    };
                }
                self.groups.push(files.clone());
            }
        }
        out
    }

    fn send(&mut self, client: ClientId, request: Request) -> Vec<Output> {
        self.next += 1;
        self.input(Input::Message(
            client,
            ClientMessage {
                id: RequestId(self.next),
                request,
            },
        ))
    }

    /// Sends a request and returns the reply.
    fn ask(&mut self, client: ClientId, request: Request) -> Reply {
        self.send(client, request)
            .into_iter()
            .find_map(|o| match o {
                Output::Send(c, ServerMessage::Reply { reply, .. }) if c == client => Some(reply),
                _ => None,
            })
            .expect("a reply")
    }

    /// Another tool writes files; the watcher tells of all of them at once.
    fn external(&mut self, files: &[(&str, &str)]) -> Vec<Delta> {
        let changes = files
            .iter()
            .map(|(path, text)| {
                self.disk.insert((*path).to_owned(), (*text).to_owned());
                DiskChange {
                    path: (*path).to_owned(),
                    text: Some((*text).to_owned()),
                }
            })
            .collect();
        let out = self.input(Input::Disk(changes));
        deltas(&out)
    }

    fn text(&self, path: &str) -> String {
        self.editor.text(path).unwrap()
    }

    fn revision(&self) -> Revision {
        self.editor.revision()
    }

    fn proposals(&mut self) -> Vec<Proposal> {
        let out = self.send(ADA, Request::Subscribe(Subscription::all(Vec::new())));
        out.into_iter()
            .find_map(|o| match o {
                Output::Send(_, ServerMessage::Snapshot { snapshot, .. }) => Some(snapshot.proposals),
                _ => None,
            })
            .unwrap()
    }
}

fn deltas(out: &[Output]) -> Vec<Delta> {
    out.iter()
        .filter_map(|o| match o {
            Output::Send(ADA, ServerMessage::Delta(d)) => Some(d.clone()),
            _ => None,
        })
        .collect()
}

/// `from` replaced by `to` in `text` (the file as the author saw it, at `base`).
fn edit(text: &str, from: &str, to: &str, base: Revision) -> EditText {
    let start = text.find(from).unwrap() as u32;
    EditText::new(
        base,
        vec![FileChange {
            path: FILE.to_owned(),
            change: Change::Edit {
                edits: vec![TextRange {
                    start,
                    end: start + from.len() as u32,
                    insert: to.to_owned(),
                }],
            },
        }],
    )
}

fn set(instance: &str, param: &str, value: &str) -> Operation {
    Operation::SetArgument {
        instance: ObjectPath::parse(instance),
        param: param.to_owned(),
        value_text: value.to_owned(),
    }
}

fn place(instance: &str, x_mm: i64) -> Operation {
    Operation::SetPlacement {
        instance: ObjectPath::parse(instance),
        x_nm: x_mm * 1_000_000,
        y_nm: 1_000_000,
        rot_udeg: 0,
        side: Side::Top,
        locked: false,
    }
}

fn apply(ops: Vec<Operation>, base: Option<Revision>) -> Request {
    Request::Apply(Apply {
        base,
        ..Apply::new(ops)
    })
}

#[test]
fn edits_of_three_participants_to_one_statement_merge_by_property() {
    let mut w = World::new();
    // All three saw revision 0: ada sets the value on the schematic, claude rewires in the text, an external
    // editor changes the size of the same `r1`.
    assert!(
        w.ask(ADA, apply(vec![set("Main.r1", "value", "10")], Some(Revision(0))))
            .is_done()
    );
    let rewired = edit(MAIN, "{ a: vin, b: gnd }", "{ a: gnd, b: gnd }", Revision(0));
    assert!(w.ask(TOOL, Request::EditText(rewired)).is_done());
    let on_disk = w.disk[FILE].replacen("size: 1", "size: 5", 1);
    let seen = w.external(&[(FILE, &on_disk)]);
    assert_eq!(seen.last().unwrap().cause, Cause::Disk);

    let expected = MAIN.replacen(
        "R(value: 1, size: 1) { a: vin, b: gnd }",
        "R(value: 10, size: 5) { a: gnd, b: gnd }",
        1,
    );
    assert_eq!(w.text(FILE), expected);
    assert_eq!(w.disk[FILE], expected);
    assert!(w.proposals().is_empty());
}

#[test]
fn the_same_property_goes_to_who_committed_first_and_the_other_change_is_proposed() {
    let mut w = World::new();
    assert!(
        w.ask(ADA, apply(vec![set("Main.r1", "value", "10")], Some(Revision(0))))
            .is_done()
    );
    // The agent's text, against what it saw.
    let reply = w.ask(
        CLAUDE,
        Request::EditText(edit(MAIN, "value: 1,", "value: 7,", Revision(0))),
    );
    let Reply::Proposed { proposal, .. } = reply else {
        panic!("{reply:?}");
    };
    // An operation against the same old state.
    let reply = w.ask(
        CLAUDE,
        apply(vec![set("Main.r1", "value", "8")], Some(Revision(0))),
    );
    assert!(matches!(reply, Reply::Proposed { .. }), "{reply:?}");
    assert!(w.text(FILE).contains("R(value: 10, size: 1)"));
    assert_eq!(w.text(FILE), w.disk[FILE]);

    let open = w.proposals();
    assert_eq!(open.len(), 2);
    assert_eq!((open[0].id, open[0].reason), (proposal, ProposalReason::Conflict));
    assert_eq!(open[0].transaction.author.0, "claude");
    let conflict = &open[0].conflicts[0];
    assert_eq!(conflict.path, "Main.r1");
    assert_eq!(
        [&conflict.base, &conflict.current, &conflict.proposed].map(|t| t.as_deref().unwrap()),
        ["value: 1", "value: 10", "value: 7"]
    );

    // Only a person accepts; the step is hers to undo.
    let accept = Request::Accept { proposal };
    let Reply::Failed { code, .. } = w.ask(CLAUDE, accept.clone()) else {
        panic!("an agent accepted");
    };
    assert_eq!(code, codes::HUMAN_ONLY);
    assert!(w.ask(ADA, accept).is_done());
    assert!(w.disk[FILE].contains("R(value: 7, size: 1)"));
    assert!(w.ask(ADA, Request::Undo).is_done());
    assert!(w.disk[FILE].contains("R(value: 10, size: 1)"));

    // The author withdraws the other one.
    let id = w.proposals()[0].id;
    assert!(w.ask(CLAUDE, Request::Reject { proposal: id }).is_done());
    assert!(w.proposals().is_empty());
}

#[test]
fn a_change_on_disk_conflicts_with_what_was_not_written_yet() {
    let mut w = World::new();
    // Ada is in the middle of a statement: it does not parse and is not written.
    let typed = MAIN.replacen("value: 1,", "value: 3,", 1).replacen(
        "  net gnd: Net\n",
        "  net gnd: Net\n  let r3 = R(\n",
        1,
    );
    let start = MAIN.find("  net gnd").unwrap() as u32;
    let mut request = edit(MAIN, "value: 1,", "value: 3,", Revision(0));
    let Change::Edit { edits } = &mut request.files[0].change else {
        unreachable!()
    };
    let at = start + "  net gnd: Net\n".len() as u32;
    edits.insert(
        0,
        TextRange {
            start: at,
            end: at,
            insert: "  let r3 = R(\n".to_owned(),
        },
    );
    request.live = true;
    assert!(w.ask(ADA, Request::EditText(request)).is_done());
    assert_eq!(w.text(FILE), typed);
    assert_eq!(w.disk[FILE], MAIN);
    assert!(w.editor.is_pending());

    // Meanwhile another tool sets the same value, and one more property.
    w.external(&[(
        FILE,
        &MAIN
            .replacen("value: 1,", "value: 9,", 1)
            .replacen("size: Int = 1", "size: Int = 2", 1),
    )]);
    let text = w.text(FILE);
    assert!(
        text.contains("value: 3,") && text.contains("size: Int = 2") && text.contains("let r3 = R("),
        "{text}"
    );
    let open = w.proposals();
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!(open[0].transaction.author, ParticipantId::disk());
    assert!(
        open[0].conflicts[0]
            .proposed
            .as_ref()
            .unwrap()
            .contains("value: 9")
    );

    // A pause writes the half statement too.
    w.input(Input::Idle);
    assert_eq!(w.disk[FILE], text);
    assert!(!w.editor.is_pending());
}

#[test]
fn an_unparseable_file_freezes_operations_on_that_file_only() {
    let mut w = World::new();
    let broken = MAIN.replacen("  net gnd: Net\n", "  net gnd: Net\n<<<<<<< HEAD\n", 1);
    w.external(&[(FILE, &broken)]);
    assert_eq!(w.text(FILE), broken);

    let Reply::Failed { code, .. } = w.ask(ADA, apply(vec![set("Main.r1", "value", "10")], None)) else {
        panic!("not frozen");
    };
    assert_eq!(code, "ops.frozen");
    let Reply::Failed { code, .. } = w.ask(
        ADA,
        Request::Apply(Apply::dry(vec![set("Main.r1", "value", "10")])),
    ) else {
        panic!("not frozen");
    };
    assert_eq!(code, "ops.frozen");
    // The board file parses: a part still moves.
    assert!(w.ask(ADA, apply(vec![place("Main.r1", 4)], None)).is_done());
    assert_eq!(w.disk[BOARD], LAYOUT.replace("(1mm, 1mm)", "(4mm, 1mm)"));
    // Text applies, and mends it.
    let mend = edit(&broken, "<<<<<<< HEAD\n", "", w.revision());
    assert!(w.ask(ADA, Request::EditText(mend)).is_done());
    assert!(
        w.ask(ADA, apply(vec![set("Main.r1", "value", "10")], None))
            .is_done()
    );
    assert!(w.disk[FILE].contains("value: 10"));
}

#[test]
fn what_was_pending_on_a_file_that_stops_to_parse_commits_once_it_parses_again() {
    let mut w = World::new();
    // The write of ada's change did not get through: another tool has the file.
    assert!(
        w.ask(ADA, apply(vec![set("Main.r1", "value", "10")], None))
            .is_done()
    );
    let failed = w.groups.pop().unwrap();
    w.disk.insert(FILE.to_owned(), MAIN.to_owned());
    w.input(Input::NotWritten(failed));
    assert!(w.editor.is_pending());

    let broken = MAIN.replacen("  net gnd: Net\n", "  net gnd: Net\n  let = \n", 1);
    w.external(&[(FILE, &broken)]);
    assert_eq!(w.text(FILE), broken, "the text on disk stands");
    let open = w.proposals();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].reason, ProposalReason::Unparseable);
    assert_eq!(open[0].transaction.author.0, "ada");

    let mended = MAIN.replacen("  net gnd: Net\n", "  net gnd: Net\n  net x: Net\n", 1);
    let seen = w.external(&[(FILE, &mended)]);
    assert_eq!(seen.len(), 2, "the disk's change, then ada's");
    assert!(w.proposals().is_empty());
    assert_eq!(w.text(FILE), mended.replacen("value: 1,", "value: 10,", 1));
    assert_eq!(w.disk[FILE], w.text(FILE));
}

#[test]
fn each_participants_undo_takes_back_its_own_transactions_only() {
    let mut w = World::new();
    assert!(
        w.ask(ADA, apply(vec![set("Main.r1", "value", "10")], None))
            .is_done()
    );
    assert!(
        w.ask(TOOL, apply(vec![set("Main.r1", "size", "4")], None))
            .is_done()
    );
    let disk = w.disk[FILE].replacen("value: 2", "value: 20", 1);
    w.external(&[(FILE, &disk)]);
    assert!(w.ask(TOOL, apply(vec![place("Main.r2", 9)], None)).is_done());

    let r1 = |w: &World| {
        w.text(FILE)
            .lines()
            .find(|l| l.contains("let r1"))
            .unwrap()
            .to_owned()
    };
    assert!(w.ask(ADA, Request::Undo).is_done());
    assert!(r1(&w).contains("R(value: 1, size: 4)"), "{}", r1(&w));
    assert!(w.ask(TOOL, Request::Undo).is_done());
    assert_eq!(w.text(BOARD), LAYOUT);
    assert!(w.ask(TOOL, Request::Undo).is_done());
    assert!(r1(&w).contains("R(value: 1, size: 1)"));
    assert!(w.text(FILE).contains("value: 20"), "the disk's change stays");
    let Reply::Failed { code, .. } = w.ask(ADA, Request::Undo) else {
        panic!("undone twice");
    };
    assert_eq!(code, "ops.nothing_to_undo");
    assert!(w.ask(ADA, Request::Redo).is_done());
    assert!(r1(&w).contains("R(value: 10, size: 1)"));
    assert_eq!(w.disk[FILE], w.text(FILE));
}

#[test]
fn an_undo_over_someone_elses_change_of_the_same_property_is_proposed() {
    let mut w = World::new();
    assert!(
        w.ask(ADA, apply(vec![set("Main.r1", "value", "10")], None))
            .is_done()
    );
    assert!(
        w.ask(TOOL, apply(vec![set("Main.r1", "value", "20")], None))
            .is_done()
    );
    let reply = w.ask(ADA, Request::Undo);
    assert!(matches!(reply, Reply::Proposed { .. }), "{reply:?}");
    assert!(w.text(FILE).contains("value: 20"));
    let open = w.proposals();
    assert_eq!(open[0].reason, ProposalReason::Undo);
    assert_eq!(open[0].transaction.intent.as_deref(), Some("undo set_argument"));
    // Claude takes its change back: what ada proposed is not there yet, her value is.
    assert!(w.ask(TOOL, Request::Undo).is_done());
    assert!(w.text(FILE).contains("value: 10"));
    // She gets what she wanted by hand: nothing is left to propose.
    assert!(
        w.ask(ADA, apply(vec![set("Main.r1", "value", "1")], None))
            .is_done()
    );
    assert!(w.proposals().is_empty(), "superseded");
}

#[test]
fn a_transaction_over_two_files_is_one_step_and_one_group_of_writes() {
    let mut w = World::new();
    let rename = Operation::RenameDeclaration {
        path: ObjectPath::parse("Main.r1"),
        new_name: "r_top".to_owned(),
    };
    assert!(
        w.ask(ADA, apply(vec![rename, place("Main.r_top", 7)], None))
            .is_done()
    );
    assert_eq!(w.groups.len(), 1);
    let paths: Vec<&str> = w.groups[0].iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, [BOARD, FILE]);
    assert_eq!(
        w.disk[BOARD],
        "place(r_top, at: (7mm, 1mm))\nplace(r2, at: (2mm, 1mm))\n"
    );
    assert_eq!(w.revision(), Revision(1));

    // Two files changed at once on disk are one transaction of `disk`.
    let main = w.disk[FILE].replacen("value: 2", "value: 5", 1);
    let seen = w.external(&[
        (FILE, &main),
        (BOARD, "place(r_top, at: (8mm, 1mm))\nplace(r2, at: (2mm, 1mm))\n"),
    ]);
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].files.len(), 2);

    // The undo of the rename leaves what the disk made of other statements, and proposes the position.
    let reply = w.ask(ADA, Request::Undo);
    assert!(
        matches!(reply, Reply::Proposed { .. }),
        "both moved `r1`: {reply:?}"
    );
}

#[test]
fn a_drag_against_an_older_state_follows_or_is_dropped() {
    let mut w = World::new();
    // Something else changed since the drag began.
    w.external(&[(BOARD, &LAYOUT.replace("(2mm, 1mm)", "(5mm, 1mm)"))]);
    assert!(
        w.ask(ADA, apply(vec![place("Main.r1", 3)], Some(Revision(0))))
            .is_done()
    );
    assert_eq!(
        w.disk[BOARD],
        "place(r1, at: (3mm, 1mm))\nplace(r2, at: (5mm, 1mm))\n"
    );
    // The same part, moved by the same person twice before the first answer: no conflict with oneself.
    assert!(
        w.ask(ADA, apply(vec![place("Main.r1", 4)], Some(Revision(1))))
            .is_done()
    );
    // The dragged part was deleted meanwhile.
    let line = MAIN.lines().find(|l| l.contains("let r1")).unwrap();
    let main = MAIN.replace(&format!("{line}\n"), "");
    let base = w.revision();
    w.external(&[(FILE, &main), (BOARD, "place(r2, at: (5mm, 1mm))\n")]);
    let reply = w.ask(ADA, apply(vec![place("Main.r1", 6)], Some(base)));
    assert!(matches!(reply, Reply::Failed { .. }), "{reply:?}");
}

#[test]
fn an_operation_against_an_older_state_follows_a_rename() {
    let mut w = World::new();
    let rename = |from: &str, to: &str| Operation::RenameDeclaration {
        path: ObjectPath::parse(from),
        new_name: to.to_owned(),
    };
    let base = w.revision();
    assert!(
        w.ask(BOB, apply(vec![rename("Main.r1", "r_top")], None))
            .is_done()
    );
    assert!(
        w.ask(BOB, apply(vec![rename("Main.r_top", "r_up")], None))
            .is_done()
    );
    let mine = vec![place("Main.r1", 3), set("Main.r1", "value", "7")];
    let reply = w.ask(ADA, apply(mine, Some(base)));
    assert!(reply.is_done(), "{reply:?}");
    assert_eq!(
        w.disk[BOARD],
        "place(r_up, at: (3mm, 1mm))\nplace(r2, at: (2mm, 1mm))\n"
    );
    assert_eq!(
        declared(&w.text(FILE), "r_up"),
        "let r_up = R(value: 7, size: 1) { a: vin, b: gnd }"
    );
    // It is another value of the same property, though both names differ from the one of now.
    let base = w.revision();
    assert!(
        w.ask(BOB, apply(vec![set("Main.r2", "value", "5")], None))
            .is_done()
    );
    assert!(
        w.ask(BOB, apply(vec![rename("Main.r2", "r_low")], None))
            .is_done()
    );
    proposed(w.ask(ADA, apply(vec![set("Main.r2", "value", "6")], Some(base))));
    let reply = w.ask(ADA, apply(vec![set("Main.r2", "size", "6")], Some(base)));
    assert!(reply.is_done(), "{reply:?}");
    // A component by its old name.
    let base = w.revision();
    assert!(w.ask(BOB, apply(vec![rename("R", "Part")], None)).is_done());
    let port = Operation::AddPort {
        name: "c".to_owned(),
        type_text: "Net".to_owned(),
        net: false,
        in_component: Some("R".to_owned()),
    };
    let reply = w.ask(ADA, apply(vec![port], Some(base)));
    assert!(reply.is_done(), "{reply:?}");
    assert!(w.text(FILE).contains("  port c: Net\n"), "{}", w.text(FILE));
    // Who saw the new state means what it says.
    let reply = w.ask(ADA, apply(vec![set("Main.r_top", "value", "9")], None));
    assert!(matches!(reply, Reply::Failed { .. }), "{reply:?}");
}
#[test]
fn a_checkout_closes_the_undo_histories() {
    let mut w = World::new();
    assert!(
        w.ask(ADA, apply(vec![set("Main.r1", "value", "10")], None))
            .is_done()
    );
    // Proposed on something the checkout leaves alone, and on what it changes.
    let propose = |op| {
        Request::Apply(Apply {
            propose: true,
            ..Apply::new(vec![op])
        })
    };
    assert!(matches!(
        w.ask(CLAUDE, propose(set("Main.r2", "size", "3"))),
        Reply::Proposed { .. }
    ));
    assert!(matches!(
        w.ask(CLAUDE, propose(set("Main.r1", "value", "3"))),
        Reply::Proposed { .. }
    ));
    w.disk.insert(FILE.to_owned(), MAIN.to_owned());
    let out = w.input(Input::Head(vec![DiskChange {
        path: FILE.to_owned(),
        text: Some(MAIN.to_owned()),
    }]));
    assert_eq!(deltas(&out)[0].cause, Cause::Git);
    assert_eq!(w.text(FILE), MAIN);
    assert!(matches!(w.ask(ADA, Request::Undo), Reply::Failed { .. }));
    let open = w.proposals();
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!(open[0].changes[0].path, "Main.r2");
}

#[test]
fn a_live_session_merges_the_same_way() {
    let main = "\
module Main() {
    port vin: Net
    let r1 = Resistor(10kΩ, package: Chip) { a: vin }
}
";
    let files = [("zap.toml", "[package]\n"), ("main.zap", main)];
    let mut s = Session::new(Project::from_files(&files, "main.zap").unwrap());
    let path = zap_base::world::VPath::new("main.zap").unwrap();
    let mut edits = zap_session::ops::TextEdits::new();
    let ours = main.replace("10kΩ", "12kΩ");
    edits
        .push_edits(&path, zap_session::merge::edits(main, &ours))
        .unwrap();
    let ada = Actor::person("ada");
    assert_eq!(
        s.apply_text(&ada, edits).unwrap(),
        Outcome::Committed(Revision(1))
    );
    let taken = |text: String| {
        vec![Taken {
            path: path.clone(),
            agreed: Some(main.to_owned()),
            since: Revision(0),
            text: Some(text),
        }]
    };
    s.take_in(&Actor::disk(), taken(main.replace("a: vin", "b: vin")))
        .unwrap();
    assert_eq!(s.project().text(&path).unwrap(), ours.replace("a: vin", "b: vin"));
    assert!(s.proposals().is_empty());
    s.take_in(&Actor::disk(), taken(main.replace("10kΩ", "15kΩ")))
        .unwrap();
    assert!(s.project().text(&path).unwrap().contains("12kΩ"));
    assert_eq!(s.proposals()[0].conflicts[0].path, "Main.r1");
    assert!(matches!(s.undo(&ada).unwrap(), Outcome::Committed(_)));
    assert_eq!(s.project().text(&path).unwrap(), main.replace("a: vin", "b: vin"));
}

#[test]
fn a_statement_half_deleted_and_retyped_keeps_its_key() {
    let mut w = World::new();
    let line = "  let r1 = R(value: 1, size: 1) { a: vin, b: gnd }\n";
    let seen = w.revision();
    // Ada takes the statement apart and writes it again with another value, as typing does.
    for (from, to) in [
        ("r1 = R(value: 1, size: 1) { a: vin, b: gnd }", "r1 = R(val"),
        ("r1 = R(val", "r1 = R(value: 7, size: 1) { a: vin, b: gnd }"),
    ] {
        let mut typed = edit(&w.text(FILE), from, to, w.revision());
        typed.live = true;
        assert!(w.ask(ADA, Request::EditText(typed)).is_done());
    }
    // Claude worked on the statement as it was before.
    let theirs = edit(MAIN, line, &line.replace("size: 1", "size: 3"), seen);
    let reply = w.ask(TOOL, Request::EditText(theirs));
    assert!(reply.is_done(), "{reply:?}");
    assert!(
        w.disk[FILE].contains("let r1 = R(value: 7, size: 3)"),
        "{}",
        w.disk[FILE]
    );
}

/// The numbers of docs 12, "Undo", against the budget of a transaction (docs 11): `cargo nextest run --release
/// -p zap-session --test journal --run-ignored only --no-capture`.
#[test]
#[ignore = "a measurement"]
#[allow(clippy::print_stdout)]
fn the_cost_of_a_rebase_on_a_large_layout_file() {
    use std::fmt::Write as _;
    use zap_session::merge::{Files, Prefer, merge, parses};
    for tracks in [1_000, 10_000] {
        let mut board = String::from("layout Board for Main {\n");
        for i in 0..tracks / 10 {
            writeln!(board, "    place(r{i}, at: ({i}mm, 1mm))").unwrap();
        }
        for i in 0..tracks {
            let (a, b) = (i / 10, i / 10 + 1);
            writeln!(
                board,
                "    let t{i} = track([r{a}.a, ({i}mm, 2mm), r{b}.b], width: 0.2mm, clearance: 0.15mm)"
            )
            .unwrap();
        }
        board.push_str("}\n");
        assert!(parses(BOARD, &board));
        let moved = |from: &str, to: &str| {
            let text = board.replacen(from, to, 1);
            assert_ne!(text, board);
            text
        };
        let files = |text: &str| Files::from([(BOARD.to_owned(), text.into())]);
        let base = files(&board);
        let ours = files(&moved("(1mm, 1mm)", "(3mm, 1mm)"));
        let theirs = files(&moved("(2mm, 1mm)", "(4mm, 1mm)"));
        let start = std::time::Instant::now();
        let merged = merge("Main", &base, &ours, &theirs, Prefer::Ours);
        let took = start.elapsed();
        assert!(merged.conflicts.is_empty());
        println!("{tracks} tracks, {} kB: {took:?}", board.len() / 1000);
        assert!(took < std::time::Duration::from_millis(50), "{took:?}");
    }
}

/// The line of `text` that declares `name`.
fn declared(text: &str, name: &str) -> String {
    let start = format!("let {name} ");
    let line = text.lines().find(|l| l.trim_start().starts_with(&start));
    line.unwrap_or_else(|| panic!("no `{name}` in\n{text}"))
        .trim()
        .to_owned()
}

fn proposed(reply: Reply) -> zap_protocol::ProposalId {
    let Reply::Proposed { proposal, .. } = reply else {
        panic!("not proposed: {reply:?}");
    };
    proposal
}

const R2: &str = "  let r2 = R(value: 2, size: 1) { a: vin, b: gnd }\n";

#[test]
fn two_writers_and_an_agent_edit_one_module_and_each_undo_takes_back_its_own() {
    let mut w = World::new();
    // All of it is made against revision 0: nobody has seen what the others do.
    let seen = Revision(0);
    let add = |name: &str| {
        let new = format!("{R2}  let {name} = R(value: 5) {{ a: vin, b: gnd }}\n");
        Request::EditText(edit(MAIN, R2, &new, seen))
    };
    assert!(
        w.ask(ADA, apply(vec![set("Main.r1", "value", "10")], Some(seen)))
            .is_done()
    );
    assert!(
        w.ask(BOB, apply(vec![set("Main.r1", "size", "4")], Some(seen)))
            .is_done()
    );
    let wired = edit(MAIN, "{ a: vin, b: gnd }", "{ a: gnd, b: gnd }", seen);
    let agents = proposed(w.ask(CLAUDE, Request::EditText(wired)));
    assert!(w.ask(ADA, add("r3")).is_done());
    assert!(w.ask(BOB, add("r4")).is_done());
    assert!(w.ask(BOB, Request::Accept { proposal: agents }).is_done());
    let rename = Operation::RenameDeclaration {
        path: ObjectPath::parse("Main.r1"),
        new_name: "r_top".to_owned(),
    };
    assert!(w.ask(ADA, apply(vec![rename], None)).is_done());
    assert!(
        w.ask(BOB, apply(vec![set("Main.r_top", "size", "6")], None))
            .is_done()
    );

    let text = w.text(FILE);
    assert_eq!(
        declared(&text, "r_top"),
        "let r_top = R(value: 10, size: 6) { a: gnd, b: gnd }"
    );
    assert!(text.contains("let r3 ") && text.contains("let r4 "));

    // Ada takes back all of hers; what bob did, and the agent's change he accepted, stays.
    for _ in 0..3 {
        assert!(w.ask(ADA, Request::Undo).is_done());
    }
    let text = w.text(FILE);
    assert_eq!(
        declared(&text, "r1"),
        "let r1 = R(value: 1, size: 6) { a: gnd, b: gnd }"
    );
    assert!(!text.contains("let r3 ") && text.contains("let r4 "), "{text}");
    assert!(matches!(w.ask(ADA, Request::Undo), Reply::Failed { .. }));

    // Bob's go one by one: his second size, the agent's change, his statement, his first size.
    assert!(w.ask(BOB, Request::Undo).is_done());
    assert_eq!(
        declared(&w.text(FILE), "r1"),
        "let r1 = R(value: 1, size: 4) { a: gnd, b: gnd }"
    );
    assert!(w.ask(BOB, Request::Undo).is_done());
    assert_eq!(
        declared(&w.text(FILE), "r1"),
        "let r1 = R(value: 1, size: 4) { a: vin, b: gnd }"
    );
    assert!(w.ask(BOB, Request::Undo).is_done());
    assert!(w.ask(BOB, Request::Undo).is_done());
    assert_eq!(w.text(FILE), MAIN);
    assert_eq!(w.text(BOARD), LAYOUT);
    // Ada's come back without bob's.
    for _ in 0..3 {
        assert!(w.ask(ADA, Request::Redo).is_done());
    }
    let text = w.text(FILE);
    assert_eq!(
        declared(&text, "r_top"),
        "let r_top = R(value: 10, size: 1) { a: vin, b: gnd }"
    );
    assert!(text.contains("let r3 ") && !text.contains("let r4 "));
    assert!(w.proposals().is_empty());
    assert_eq!(w.disk[FILE], w.text(FILE));
}

#[test]
fn an_undo_of_a_statement_somebody_else_works_on_is_proposed_and_loses_nothing() {
    // Ada adds a part and bob sets a value of it: her undo would remove his work with it.
    let new = format!("{R2}  let r3 = R(value: 5, size: 1) {{ a: vin, b: gnd }}\n");
    let mut w = World::new();
    assert!(
        w.ask(ADA, Request::EditText(edit(MAIN, R2, &new, Revision(0))))
            .is_done()
    );
    assert!(
        w.ask(BOB, apply(vec![set("Main.r3", "size", "9")], None))
            .is_done()
    );
    let id = proposed(w.ask(ADA, Request::Undo));
    assert_eq!(
        declared(&w.text(FILE), "r3"),
        "let r3 = R(value: 5, size: 9) { a: vin, b: gnd }"
    );
    let open = w.proposals();
    assert_eq!((open[0].id, open[0].reason), (id, ProposalReason::Undo));
    assert_eq!(open[0].conflicts[0].path, "Main.r3");
    // Bob may agree. It is his step then, and his undo brings the part back with his value.
    assert!(w.ask(BOB, Request::Accept { proposal: id }).is_done());
    assert_eq!(w.text(FILE), MAIN);
    assert!(w.ask(BOB, Request::Undo).is_done());
    assert_eq!(
        declared(&w.text(FILE), "r3"),
        "let r3 = R(value: 5, size: 9) { a: vin, b: gnd }"
    );

    // Ada sets a value of a part that bob then removes: her undo does not bring it back by itself.
    let mut w = World::new();
    assert!(
        w.ask(ADA, apply(vec![set("Main.r1", "value", "10")], None))
            .is_done()
    );
    let gone = format!("  {}\n", declared(&w.text(FILE), "r1"));
    let remove = edit(&w.text(FILE), &gone, "", w.revision());
    assert!(w.ask(BOB, Request::EditText(remove)).is_done());
    let without = w.text(FILE);
    proposed(w.ask(ADA, Request::Undo));
    assert_eq!(w.text(FILE), without);
    // Bob's undo has the part again as he found it.
    assert!(w.ask(BOB, Request::Undo).is_done());
    assert_eq!(
        declared(&w.text(FILE), "r1"),
        "let r1 = R(value: 10, size: 1) { a: vin, b: gnd }"
    );
}

#[test]
fn a_renamed_statement_that_changed_besides_is_still_the_same_one() {
    let mut w = World::new();
    let seen = Revision(0);
    let of_agent = edit(MAIN, "value: 1, size: 1) {", "value: 1, size: 3) {", seen);
    let agents = proposed(w.ask(CLAUDE, Request::EditText(of_agent)));
    // Bob renames `r1` by typing and gives it another value: by the text alone it is another part now.
    for (from, to) in [
        ("let r1", "let "),
        ("let  =", "let q ="),
        ("let q", "let q1"),
        ("value: 1,", "value: 8,"),
    ] {
        let mut typed = edit(&w.text(FILE), from, to, w.revision());
        typed.live = true;
        assert!(w.ask(BOB, Request::EditText(typed)).is_done(), "{from}");
    }
    // What ada and the agent made of the old state still finds it.
    let of_ada = edit(MAIN, "{ a: vin, b: gnd }", "{ a: gnd, b: gnd }", seen);
    assert!(w.ask(ADA, Request::EditText(of_ada)).is_done());
    assert!(w.ask(ADA, Request::Accept { proposal: agents }).is_done());
    assert_eq!(
        declared(&w.text(FILE), "q1"),
        "let q1 = R(value: 8, size: 3) { a: gnd, b: gnd }"
    );
    assert!(!w.text(FILE).contains("let r1"));
    assert!(w.ask(ADA, Request::Undo).is_done());
    assert!(w.ask(ADA, Request::Undo).is_done());
    assert_eq!(
        declared(&w.text(FILE), "q1"),
        "let q1 = R(value: 8, size: 1) { a: vin, b: gnd }"
    );
}

#[test]
fn a_step_that_became_a_proposal_does_not_block_the_ones_before_it() {
    let mut w = World::new();
    assert!(
        w.ask(ADA, apply(vec![set("Main.r2", "value", "20")], None))
            .is_done()
    );
    assert!(
        w.ask(ADA, apply(vec![set("Main.r1", "value", "10")], None))
            .is_done()
    );
    assert!(
        w.ask(BOB, apply(vec![set("Main.r1", "value", "11")], None))
            .is_done()
    );
    proposed(w.ask(ADA, Request::Undo));
    assert!(w.ask(ADA, Request::Undo).is_done());
    let text = w.text(FILE);
    assert!(
        text.contains("r1 = R(value: 11,") && text.contains("r2 = R(value: 2,"),
        "{text}"
    );
    // A redo meets the same rule.
    assert!(
        w.ask(BOB, apply(vec![set("Main.r2", "value", "21")], None))
            .is_done()
    );
    proposed(w.ask(ADA, Request::Redo));
    assert!(w.text(FILE).contains("r2 = R(value: 21,"));
}

#[test]
fn two_people_type_in_one_file_at_once() {
    let mut w = World::new();
    let live = |from: &str, to: &str, text: &str, base| {
        let mut typed = edit(text, from, to, base);
        typed.live = true;
        Request::EditText(typed)
    };
    // Letter by letter in turns, each against the text before the other's last letter.
    let (mut value, mut size) = ("value: 1,".to_owned(), "2, size: 1".to_owned());
    let (mut seen, mut at) = (w.text(FILE), w.revision());
    for digit in ["2", "3", "4"] {
        let longer = value.replace(',', &format!("{digit},"));
        assert!(w.ask(ADA, live(&value, &longer, &seen, at)).is_done());
        value = longer;
        let longer = format!("{size}{digit}");
        assert!(w.ask(BOB, live(&size, &longer, &seen, at)).is_done());
        size = longer;
        (seen, at) = (w.text(FILE), w.revision());
    }
    assert!(
        seen.contains("r1 = R(value: 1234,") && seen.contains("value: 2, size: 1234)"),
        "{seen}"
    );
    for _ in 0..3 {
        assert!(w.ask(ADA, Request::Undo).is_done());
    }
    assert_eq!(
        w.text(FILE),
        MAIN.replacen("value: 2, size: 1", "value: 2, size: 1234", 1)
    );
    for _ in 0..3 {
        assert!(w.ask(BOB, Request::Undo).is_done());
    }
    assert_eq!(w.text(FILE), MAIN);
}

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % sides) as usize
    }
}

const PROPERTIES: [(&str, &str); 4] = [("r1", "value"), ("r1", "size"), ("r2", "value"), ("r2", "size")];

/// What [`PROPERTIES`] are.
fn values(w: &World) -> [usize; 4] {
    let text = w.text(FILE);
    PROPERTIES.map(|(name, param)| {
        let line = declared(&text, name);
        let rest = line.split_once(&format!("{param}: ")).unwrap().1;
        rest.split([',', ')']).next().unwrap().parse().unwrap()
    })
}

fn set_property(property: usize, value: usize) -> Request {
    let (part, param) = PROPERTIES[property];
    apply(
        vec![set(&format!("Main.{part}"), param, &value.to_string())],
        None,
    )
}

/// Where everyone keeps to properties of their own, the state is always what each one's own steps make of it,
/// however they interleave: a plain stack per person says the same as the journal.
#[test]
fn undo_and_redo_of_two_people_are_those_of_two_stacks() {
    for seed in 0..6 {
        let mut w = World::new();
        let mut dice = Dice(seed);
        let mut model = values(&w);
        // A step is a property with its value before and after.
        let mut done: [Vec<(usize, usize, usize)>; 2] = Default::default();
        let mut undone = done.clone();
        for step in 0..60 {
            let who = dice.roll(2);
            let client = [ADA, BOB][who];
            match dice.roll(5) {
                0 | 1 => {
                    // Ada has the value of `r1` and the size of `r2`, bob the others.
                    let property = [[0, 3], [1, 2]][who][dice.roll(2)];
                    let value = 100 + step;
                    assert!(w.ask(client, set_property(property, value)).is_done());
                    done[who].push((property, model[property], value));
                    undone[who].clear();
                    model[property] = value;
                }
                2 | 3 => {
                    let reply = w.ask(client, Request::Undo);
                    assert_eq!(reply.is_done(), !done[who].is_empty(), "{seed}/{step}: {reply:?}");
                    if let Some(last) = done[who].pop() {
                        model[last.0] = last.1;
                        undone[who].push(last);
                    }
                }
                _ => {
                    let reply = w.ask(client, Request::Redo);
                    assert_eq!(
                        reply.is_done(),
                        !undone[who].is_empty(),
                        "{seed}/{step}: {reply:?}"
                    );
                    if let Some(last) = undone[who].pop() {
                        model[last.0] = last.2;
                        done[who].push(last);
                    }
                }
            }
            assert_eq!(values(&w), model, "{seed}/{step}");
        }
        assert!(w.proposals().is_empty());
    }
}

/// Where they do not, no undo or redo takes a value from under somebody else: it changes only what stands there by
/// the person's own doing, else it is a proposal and the text stays.
#[test]
fn no_undo_changes_what_somebody_else_wrote_last() {
    for seed in 0..6 {
        let mut w = World::new();
        let mut dice = Dice(1000 + seed);
        // Every value set is another one, so it says who set it.
        let mut writer: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
        let mut proposals = 0;
        for step in 0..60 {
            let who = dice.roll(2);
            let client = [ADA, BOB][who];
            let before = values(&w);
            let sets = dice.roll(2) == 0;
            let redo = dice.roll(3) == 0;
            let request = match redo {
                _ if sets => set_property(dice.roll(4), 100 + step),
                true => Request::Redo,
                false => Request::Undo,
            };
            let reply = w.ask(client, request);
            let after = values(&w);
            if !reply.is_done() {
                proposals += usize::from(matches!(reply, Reply::Proposed { .. }));
                assert_eq!(before, after, "{seed}/{step}: {reply:?}");
            }
            for property in (0..4).filter(|p| before[*p] != after[*p]) {
                if sets {
                    writer.insert(after[property], who);
                }
                // An undo takes a value of one's own away, a redo brings one back.
                let own = if redo || sets {
                    after[property]
                } else {
                    before[property]
                };
                assert_eq!(
                    writer.get(&own),
                    Some(&who),
                    "{seed}/{step}: {before:?} to {after:?}"
                );
            }
        }
        assert!(proposals > 0, "seed {seed} never met");
    }
}
