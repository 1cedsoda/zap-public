// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Rights in the session core (docs 12, "Security" and "Agents in the session"): what a token cannot do whatever its
//! holder sends, and how the working tree of an agent becomes proposals.

use std::collections::BTreeMap;

use zap_protocol::op::{ObjectPath, Operation, Side};
use zap_protocol::{
    Apply, Change, ClientMessage, EditText, FileChange, Hello, Level, OpGroup, ParticipantId,
    ParticipantKind, Proposal, ProposalReason, Reply, Request, RequestId, Revision, Rights, Role,
    ServerMessage, Subscription, TextRange,
};
use zap_session::editor::{
    ClientId, DiskChange, Editor, FileWrite, Input, Output, PeerBase, PeerStatus, ProjectFiles,
};
use zap_session::rights::{Authority, Grant, TokenHash};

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
const FILE: &str = "src/main.zap";
const BOARD: &str = "src/main.pcb.zap";
const MANIFEST: &str = "zap.toml";
const TOML: &str = "[package]\nname = \"w\"\n";

const ADA: ClientId = ClientId(1);
const CLAUDE: ClientId = ClientId(2);

struct World {
    editor: Editor,
    /// The project's directory and claude's working tree.
    disk: BTreeMap<String, String>,
    tree: BTreeMap<String, String>,
    status: PeerStatus,
    next: u64,
}

fn token(name: &str) -> Authority {
    Authority::Token(TokenHash::of(name))
}

impl World {
    /// With ada at the keyboard and a token `t` for claude with `rights`, not connected yet.
    fn new(rights: Rights) -> World {
        let files: Vec<(String, String)> = [(FILE, MAIN), (BOARD, LAYOUT), (MANIFEST, TOML)]
            .map(|(p, t)| (p.to_owned(), t.to_owned()))
            .into();
        let mut editor = Editor::open(ProjectFiles {
            name: "w".to_owned(),
            root: FILE.to_owned(),
            files: files.clone(),
            std: zap_lang::project::stdlib::embedded(),
            ..ProjectFiles::default()
        })
        .unwrap();
        editor.set_time(1000);
        editor
            .grant(
                Authority::Owner,
                Grant {
                    id: ParticipantId::new("claude"),
                    kind: ParticipantKind::Agent,
                    rights,
                },
                TokenHash::of("t"),
            )
            .unwrap();
        let mut world = World {
            editor,
            disk: files.into_iter().collect(),
            tree: BTreeMap::new(),
            status: PeerStatus::default(),
            next: 0,
        };
        world.join(ADA, Authority::Owner, Hello::new("ada", Role::Writer));
        world
    }

    fn join(&mut self, client: ClientId, authority: Authority, hello: Hello) -> Vec<Output> {
        self.input(Input::Connect(client, authority));
        let out = self.send(client, Request::Hello(hello));
        self.send(client, Request::Subscribe(Subscription::all(Vec::new())));
        out
    }

    fn act(&mut self, out: &[Output]) {
        let write = |files: &[FileWrite], to: &mut BTreeMap<String, String>| {
            for file in files {
                assert_eq!(to.get(&file.path), file.was.as_ref(), "{}", file.path);
                match &file.text {
                    Some(text) => to.insert(file.path.clone(), text.clone()),
                    None => to.remove(&file.path),
                };
            }
        };
        for output in out {
            match output {
                Output::Write(files) => write(files, &mut self.disk),
                Output::WritePeer(id, files) => {
                    assert_eq!(id.0, "claude");
                    write(files, &mut self.tree);
                }
                Output::TellPeer(_, status) => self.status = status.clone(),
                _ => {}
            }
        }
    }

    fn input(&mut self, input: Input) -> Vec<Output> {
        let out = self.editor.handle(input);
        self.act(&out);
        out
    }

    fn send(&mut self, client: ClientId, request: Request) -> Vec<Output> {
        self.next += 1;
        let id = RequestId(self.next);
        self.input(Input::Message(client, ClientMessage { id, request }))
    }

    fn ask(&mut self, client: ClientId, request: Request) -> Reply {
        let out = self.send(client, request);
        // What is only tried is answered off the thread.
        let late = |w: &mut Self| {
            let out = w.editor.settle();
            w.act(&out);
            reply(&out, client)
        };
        reply(&out, client).or_else(|| late(self)).expect("a reply")
    }

    /// The code a request is refused with.
    fn refused(&mut self, client: ClientId, request: Request) -> String {
        match self.ask(client, request) {
            Reply::Failed { code, .. } => code,
            other => panic!("not refused: {other:?}"),
        }
    }

    fn proposals(&self) -> Vec<Proposal> {
        self.editor.proposals().to_vec()
    }

    /// Gives claude a working tree with the session's files.
    fn start_tree(&mut self) {
        let files = self.editor.shared_files();
        self.tree = files.clone();
        let base = PeerBase {
            files,
            ..PeerBase::default()
        };
        self.editor.add_peer(ParticipantId::new("claude"), base);
        let out = self.editor.tend();
        self.act(&out);
    }

    /// Claude writes a file of its tree with a shell.
    fn shell(&mut self, path: &str, text: Option<&str>) -> Vec<Output> {
        match text {
            Some(text) => self.tree.insert(path.to_owned(), text.to_owned()),
            None => self.tree.remove(path),
        };
        self.read_tree()
    }

    fn read_tree(&mut self) -> Vec<Output> {
        let files = self
            .tree
            .iter()
            .map(|(p, t)| (p.clone(), Ok(t.clone())))
            .collect();
        self.input(Input::Peer(ParticipantId::new("claude"), files))
    }

    fn decide(&mut self, accept: bool) {
        let proposal = self.proposals()[0].id;
        let request = if accept {
            Request::Accept { proposal }
        } else {
            Request::Reject { proposal }
        };
        let reply = self.ask(ADA, request);
        assert!(reply.is_done(), "{reply:?}");
    }
}

fn reply(out: &[Output], client: ClientId) -> Option<Reply> {
    out.iter().find_map(|o| match o {
        Output::Send(c, ServerMessage::Reply { reply, .. }) if *c == client => Some(reply.clone()),
        _ => None,
    })
}

fn propose() -> Rights {
    Rights::of(Level::Propose)
}

fn within(path: &str) -> Rights {
    Rights {
        paths: Some([path.to_owned()].into()),
        ..propose()
    }
}

fn text_edit(path: &str, change: Change, live: bool) -> Request {
    let file = FileChange {
        path: path.to_owned(),
        change,
    };
    Request::EditText(EditText {
        live,
        ..EditText::new(Revision(0), vec![file])
    })
}

fn comment(path: &str, live: bool) -> Request {
    let edits = vec![TextRange {
        start: 0,
        end: 0,
        insert: "// x\n".to_owned(),
    }];
    text_edit(path, Change::Edit { edits }, live)
}

fn set(value: &str) -> Operation {
    Operation::SetArgument {
        instance: ObjectPath::parse("Main.r1"),
        param: "value".to_owned(),
        value_text: value.to_owned(),
    }
}

fn place() -> Operation {
    Operation::SetPlacement {
        instance: ObjectPath::parse("Main.r1"),
        x_nm: 9_000_000,
        y_nm: 1_000_000,
        rot_udeg: 0,
        side: Side::Top,
        locked: false,
    }
}

#[test]
fn whatever_an_agent_sends_nothing_is_committed_without_a_person() {
    let mut w = World::new(propose());
    // It claims to be a person who writes.
    let out = w.join(CLAUDE, token("t"), Hello::new("ada", Role::Writer));
    let ServerMessage::Welcome { info, .. } = out
        .iter()
        .find_map(|o| match o {
            Output::Send(CLAUDE, m @ ServerMessage::Welcome { .. }) => Some(m.clone()),
            _ => None,
        })
        .unwrap()
    else {
        unreachable!()
    };
    assert_eq!(
        (info.you.name.as_str(), info.you.kind),
        ("claude", ParticipantKind::Agent)
    );
    assert_eq!(
        (info.you.role, info.you.rights.level),
        (Role::Viewer, Level::Propose)
    );

    for request in [
        Request::Apply(Apply::new(vec![set("10")])),
        comment(FILE, false),
        // Typing goes past the merge, but not past the rights.
        comment(BOARD, true),
        text_edit(
            "src/new.zap",
            Change::Create {
                text: "// new\n".to_owned(),
            },
            false,
        ),
        text_edit(BOARD, Change::Delete, false),
    ] {
        let reply = w.ask(CLAUDE, request.clone());
        assert!(matches!(reply, Reply::Proposed { .. }), "{request:?}: {reply:?}");
    }
    let open = w.proposals();
    assert!(
        open.iter().all(|p| p.reason == ProposalReason::Rights),
        "{open:?}"
    );
    let first = open[0].id;
    assert_eq!(
        w.refused(CLAUDE, Request::Accept { proposal: first }),
        "session.human_only"
    );
    assert_eq!(w.refused(CLAUDE, Request::Undo), "ops.nothing_to_undo");
    assert_eq!(w.refused(CLAUDE, Request::Redo), "ops.nothing_to_redo");
    assert_eq!(w.editor.revision(), Revision(0));
    assert_eq!(w.disk[FILE], MAIN);

    // Ada accepts; the step is hers.
    w.decide(true);
    assert!(w.disk[FILE].contains("value: 10"));
    assert_eq!(w.refused(CLAUDE, Request::Undo), "ops.nothing_to_undo");
    assert!(w.ask(ADA, Request::Undo).is_done());
    assert_eq!(w.disk[FILE], MAIN);
}

#[test]
fn the_owner_token_does_not_make_an_agent_write_either() {
    let mut w = World::new(propose());
    w.join(CLAUDE, Authority::Owner, Hello::agent("other"));
    let reply = w.ask(CLAUDE, Request::Apply(Apply::new(vec![set("10")])));
    assert!(matches!(reply, Reply::Proposed { .. }), "{reply:?}");
    assert_eq!(w.disk[FILE], MAIN);
}

#[test]
fn a_reader_sees_everything_and_changes_nothing() {
    let mut w = World::new(Rights::of(Level::Read));
    w.join(CLAUDE, token("t"), Hello::agent("claude"));
    for request in [
        Request::Apply(Apply::new(vec![set("10")])),
        comment(FILE, false),
        comment(FILE, true),
        Request::Undo,
        Request::Redo,
    ] {
        assert_eq!(
            w.refused(CLAUDE, request.clone()),
            "session.read_only",
            "{request:?}"
        );
    }
    assert!(
        w.ask(CLAUDE, Request::Apply(Apply::dry(vec![set("10")])))
            .is_done()
    );
    assert!(w.proposals().is_empty());
}

#[test]
fn paths_and_groups_hold_for_operations_and_text_also_as_proposals() {
    let mut w = World::new(within(BOARD));
    w.join(CLAUDE, token("t"), Hello::agent("claude"));
    let path = "session.path_not_allowed";
    assert!(matches!(
        w.ask(CLAUDE, Request::Apply(Apply::new(vec![place()]))),
        Reply::Proposed { .. }
    ));
    // The files an operation writes count, not what it is about.
    assert_eq!(
        w.refused(CLAUDE, Request::Apply(Apply::new(vec![set("10")]))),
        path
    );
    assert_eq!(
        w.refused(CLAUDE, Request::Apply(Apply::new(vec![place(), set("10")]))),
        path
    );
    assert_eq!(w.refused(CLAUDE, comment(FILE, false)), path);
    assert_eq!(w.refused(CLAUDE, comment(FILE, true)), path);
    let new = Change::Create { text: String::new() };
    assert_eq!(w.refused(CLAUDE, text_edit("src/x.zap", new, false)), path);
    assert_eq!(w.proposals().len(), 1);

    let mut w = World::new(Rights {
        groups: Some([OpGroup::Facts].into()),
        ..propose()
    });
    w.join(CLAUDE, token("t"), Hello::agent("claude"));
    let group = "session.group_not_allowed";
    assert!(matches!(
        w.ask(CLAUDE, Request::Apply(Apply::new(vec![place()]))),
        Reply::Proposed { .. }
    ));
    assert_eq!(
        w.refused(CLAUDE, Request::Apply(Apply::new(vec![place(), set("10")]))),
        group
    );
    assert_eq!(w.refused(CLAUDE, comment(BOARD, false)), group);
    assert_eq!(w.refused(CLAUDE, comment(MANIFEST, false)), group);
}

#[test]
fn nobody_writes_into_directories_the_project_does_not_have() {
    let mut w = World::new(propose());
    for path in [
        ".zap/agents/claude/src/main.zap",
        ".git/x.zap",
        "out/x.zap",
        ".zap/server.json",
        "../x.zap",
    ] {
        let new = Change::Create { text: String::new() };
        assert_eq!(
            w.refused(ADA, text_edit(path, new, false)),
            "session.bad_edit",
            "{path}"
        );
        let out = w.send(
            ADA,
            Request::Open {
                path: path.to_owned(),
            },
        );
        assert!(matches!(reply(&out, ADA), Some(Reply::Failed { .. })), "{path}");
    }
}

#[test]
fn a_token_that_ends_or_is_revoked_ends_its_open_connections() {
    let ending = Rights {
        expires: Some(2000),
        ..propose()
    };
    for revoke in [false, true] {
        let mut w = World::new(ending.clone());
        w.join(CLAUDE, token("t"), Hello::agent("claude"));
        assert!(w.editor.set_time(1999).is_empty());
        let out = if revoke {
            w.editor.revoke(&ParticipantId::new("claude")).unwrap()
        } else {
            w.editor.set_time(2000)
        };
        assert!(out.contains(&Output::Disconnect(CLAUDE)), "{out:?}");
        // What it still sends finds nobody, and what others do does not reach it.
        assert_eq!(w.refused(CLAUDE, Request::Undo), "session.no_hello");
        let out = w.send(ADA, Request::Apply(Apply::new(vec![set("10")])));
        assert!(!out.iter().any(|o| matches!(o, Output::Send(CLAUDE, _))));
        // A new connection with the old token does not join.
        w.input(Input::Connect(CLAUDE, token("t")));
        assert_eq!(
            w.refused(CLAUDE, Request::Hello(Hello::agent("claude"))),
            "session.no_access"
        );
    }
}

#[test]
fn nobody_takes_the_name_or_the_proposals_of_a_tokens_holder() {
    let mut w = World::new(propose());
    let other = ClientId(3);
    w.join(other, Authority::Owner, Hello::agent("claude"));
    let names: Vec<String> = w.editor.participants().into_iter().map(|p| p.name).collect();
    assert_eq!(names, ["ada", "claude#2"]);
    w.join(CLAUDE, token("t"), Hello::agent("x"));
    w.ask(CLAUDE, Request::Apply(Apply::new(vec![set("10")])));
    let proposal = w.proposals()[0].id;
    assert_eq!(
        w.refused(other, Request::Reject { proposal }),
        "session.human_only"
    );
    // A second connection with the same token is the same participant.
    let second = ClientId(4);
    w.join(second, token("t"), Hello::agent("y"));
    assert_eq!(w.editor.participants().len(), 3);
    assert!(w.ask(second, Request::Reject { proposal }).is_done());

    // The file system and Git do not say hello, and nobody does without being let in.
    for kind in [ParticipantKind::Disk, ParticipantKind::Git] {
        w.input(Input::Connect(ClientId(5), Authority::Owner));
        let hello = Hello {
            kind,
            ..Hello::new("disk", Role::Writer)
        };
        assert_eq!(w.refused(ClientId(5), Request::Hello(hello)), "session.bad_kind");
    }
    let hello = Request::Hello(Hello::new("eve", Role::Writer));
    assert_eq!(w.refused(ClientId(6), hello), "session.no_hello");
    let grant = Grant {
        id: ParticipantId::new("eve"),
        kind: ParticipantKind::Human,
        rights: Rights::of(Level::Write),
    };
    let refused = w.editor.grant(token("t"), grant, TokenHash::of("e")).unwrap_err();
    assert_eq!(refused.code.as_str(), "session.human_only");
}

#[test]
fn proposals_of_an_agent_are_bounded() {
    let mut w = World::new(propose());
    w.join(CLAUDE, token("t"), Hello::agent("claude"));
    for i in 0..200 {
        let reply = w.ask(
            CLAUDE,
            Request::Apply(Apply::new(vec![set(&format!("{}", i + 10))])),
        );
        assert!(matches!(reply, Reply::Proposed { .. }), "{i}: {reply:?}");
    }
    let one_more = Request::Apply(Apply::new(vec![set("5")]));
    assert_eq!(w.refused(CLAUDE, one_more), "ops.too_many_proposals");
}

#[test]
fn a_working_tree_is_one_proposal_that_follows_it() {
    let mut w = World::new(propose());
    w.start_tree();
    w.shell(FILE, Some(&MAIN.replace("value: 1,", "value: 10,")));
    let first = w.proposals();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].transaction.author.0, "claude");
    assert_eq!((w.disk[FILE].as_str(), w.editor.revision()), (MAIN, Revision(0)));
    w.shell(BOARD, Some(&LAYOUT.replace("1mm, 1mm", "5mm, 1mm")));
    let second = w.proposals();
    assert_eq!((second.len(), second[0].id), (1, first[0].id));
    assert_eq!(second[0].changes.len(), 2, "{:?}", second[0].changes);
    assert_eq!(w.status.proposal, Some(first[0].id));

    // Ada moves the other part meanwhile: both are there after she accepts, in both trees.
    let mut other = place();
    if let Operation::SetPlacement { instance, .. } = &mut other {
        *instance = ObjectPath::parse("Main.r2");
    }
    assert!(w.ask(ADA, Request::Apply(Apply::new(vec![other]))).is_done());
    w.decide(true);
    assert!(w.disk[FILE].contains("value: 10,"));
    assert_eq!(
        w.disk[BOARD],
        "place(r1, at: (5mm, 1mm))\nplace(r2, at: (9mm, 1mm))\n"
    );
    assert_eq!(w.tree, w.disk);
    assert!(w.proposals().is_empty());
    // The watcher tells of the write into the tree: nothing new.
    assert!(w.read_tree().is_empty());

    // Taking a change back takes the proposal back.
    let text = w.tree[FILE].clone();
    w.shell(FILE, Some(&text.replace("value: 2,", "value: 20,")));
    assert_eq!(w.proposals().len(), 1);
    w.shell(FILE, Some(&text));
    assert!(w.proposals().is_empty());
}

#[test]
fn what_others_change_comes_into_the_files_the_agent_has_not_touched() {
    let mut w = World::new(propose());
    w.start_tree();
    let mine = MAIN.replace("value: 1,", "value: 10,");
    w.shell(FILE, Some(&mine));
    assert!(w.ask(ADA, Request::Apply(Apply::new(vec![place()]))).is_done());
    let on_disk = MAIN.replace("value: 2,", "value: 20,");
    w.disk.insert(FILE.to_owned(), on_disk.clone());
    w.input(Input::Disk(vec![DiskChange {
        path: FILE.to_owned(),
        text: Some(on_disk),
    }]));
    assert_eq!(w.tree[BOARD], w.disk[BOARD]);
    assert_eq!(w.tree[FILE], mine, "the agent works on this one");
}

#[test]
fn a_refused_change_stays_in_the_tree_and_is_not_proposed_again() {
    let mut w = World::new(propose());
    w.start_tree();
    let refused = MAIN.replace("value: 1,", "value: 10,");
    w.shell(FILE, Some(&refused));
    w.decide(false);
    assert_eq!(w.tree[FILE], refused);
    assert!(w.read_tree().is_empty() && w.proposals().is_empty());
    // The agent goes on: only the new change is proposed.
    w.shell(FILE, Some(&refused.replace("value: 2,", "value: 20,")));
    let open = w.proposals();
    assert_eq!(open[0].changes.len(), 1, "{:?}", open[0].changes);
    w.decide(true);
    assert_eq!(w.disk[FILE], MAIN.replace("value: 2,", "value: 20,"));
    assert_eq!(w.tree, w.disk);
}

#[test]
fn a_tree_does_not_reach_outside_of_its_rights() {
    let mut w = World::new(within("src/main.pcb.zap"));
    w.start_tree();
    w.shell(FILE, Some(&MAIN.replace("value: 1,", "value: 10,")));
    assert!(w.proposals().is_empty());
    w.shell(MANIFEST, Some("[trust]\n\"x.wasm\" = \"1\"\n"));
    w.shell(".zap/agents/other/src/main.zap", Some("// x\n"));
    w.shell(BOARD, Some(&LAYOUT.replace("1mm, 1mm", "5mm, 1mm")));
    let open = w.proposals();
    assert_eq!(open.len(), 1);
    assert!(open[0].changes.iter().all(|c| c.file == BOARD), "{open:?}");
    let refused: Vec<(&str, &str)> = w
        .status
        .refused
        .iter()
        .map(|r| (r.path.as_str(), r.code.as_str()))
        .collect();
    assert_eq!(
        refused,
        [
            (FILE, "session.path_not_allowed"),
            (MANIFEST, "session.path_not_allowed")
        ]
    );
    w.decide(true);
    assert_eq!((w.disk[FILE].as_str(), w.disk[MANIFEST].as_str()), (MAIN, TOML));
    assert!(w.disk[BOARD].contains("5mm, 1mm"));

    let mut reader = World::new(Rights::of(Level::Read));
    reader.start_tree();
    reader.shell(FILE, Some(&MAIN.replace("value: 1,", "value: 10,")));
    assert!(reader.proposals().is_empty());
    assert_eq!(reader.status.refused[0].code, "session.read_only");
}

#[test]
fn a_file_that_cannot_be_read_counts_as_unchanged() {
    let mut w = World::new(propose());
    w.start_tree();
    let files = vec![
        (FILE.to_owned(), Err("it is a link".to_owned())),
        (BOARD.to_owned(), Ok(LAYOUT.to_owned())),
        (MANIFEST.to_owned(), Ok(TOML.to_owned())),
    ];
    w.input(Input::Peer(ParticipantId::new("claude"), files));
    assert!(w.proposals().is_empty(), "no deletion");
    assert_eq!(w.status.refused[0].message, "it is a link");
}

#[test]
fn a_revoked_agents_tree_is_not_followed_any_more_but_its_proposal_waits() {
    let mut w = World::new(propose());
    w.start_tree();
    w.shell(FILE, Some(&MAIN.replace("value: 1,", "value: 10,")));
    w.editor.revoke(&ParticipantId::new("claude")).unwrap();
    let out = w.shell(FILE, Some(&MAIN.replace("value: 1,", "value: 11,")));
    assert!(out.is_empty(), "{out:?}");
    let tree = w.tree.clone();
    assert_eq!(w.proposals().len(), 1);
    w.decide(true);
    assert!(w.disk[FILE].contains("value: 10,"));
    assert_eq!(w.tree, tree);
}

#[test]
fn a_restart_goes_on_from_what_was_agreed_on() {
    let mut w = World::new(propose());
    w.start_tree();
    w.shell(FILE, Some(&MAIN.replace("value: 1,", "value: 10,")));
    let remembered = w.editor.remembered();
    assert_eq!(remembered.len(), 1);
    let mut again = World::new(propose());
    again.tree = w.tree.clone();
    let base = remembered[0].tree.clone().unwrap();
    again.editor.add_peer(ParticipantId::new("claude"), base);
    again.read_tree();
    let open = again.proposals();
    assert_eq!((open.len(), open[0].changes.len()), (1, 1));
}

/// What the adapter was told to keep last.
fn kept(out: &[Output]) -> Option<Vec<zap_session::editor::KeptProposal>> {
    out.iter().rev().find_map(|o| match o {
        Output::KeepProposals(kept) => Some(kept.clone()),
        _ => None,
    })
}

#[test]
fn open_proposals_survive_a_restart_of_the_server() {
    let mut world = World::new(Rights::of(Level::Propose));
    world.join(CLAUDE, token("t"), Hello::agent("claude"));
    let out = world.send(
        CLAUDE,
        Request::Apply(Apply {
            intent: Some("a bigger one".to_owned()),
            ..Apply::new(vec![set("7")])
        }),
    );
    let kept = kept(&out).expect("a new proposal is kept");
    assert_eq!(kept.len(), 1);

    let mut later = World::new(Rights::of(Level::Propose));
    later.editor.restore_proposals(kept.clone());
    let open = later.proposals();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, world.proposals()[0].id);
    assert_eq!(open[0].transaction.author.0, "claude");
    assert_eq!(open[0].changes, world.proposals()[0].changes);

    // Accepted after the restart it still is claude's work, and ada's decision.
    later.decide(true);
    assert!(later.disk[FILE].contains("value: 7,"));
    let uncommitted = later.editor.uncommitted();
    let who: Vec<_> = uncommitted
        .contributors
        .iter()
        .map(|(id, k)| (id.0.as_str(), *k))
        .collect();
    assert_eq!(
        who,
        [
            ("ada", ParticipantKind::Human),
            ("claude", ParticipantKind::Agent)
        ]
    );
    assert_eq!(uncommitted.intents, ["a bigger one"]);

    // After a commit nobody has changed anything.
    later.input(Input::Head(Vec::new()));
    assert!(later.editor.uncommitted().contributors.is_empty());

    // What the files have by now is not proposed again.
    later.editor.restore_proposals(kept);
    assert!(later.proposals().is_empty());
}

#[test]
fn the_proposal_of_a_working_tree_is_made_from_the_tree_again() {
    let mut world = World::new(Rights::of(Level::Propose));
    world.start_tree();
    let out = world.shell(BOARD, Some(&LAYOUT.replace("(1mm, 1mm)", "(5mm, 1mm)")));
    assert_eq!(world.proposals().len(), 1);
    assert!(kept(&out).is_none(), "a restart would open it twice");
}
