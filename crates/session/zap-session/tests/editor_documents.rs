// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The files of the project's directory that are no sources, through the editor core: listed, opened on
//! request, edited, undone, written, followed on disk, and drawn when they are fabrication files.

use zap_protocol::scene::PickKind;
use zap_protocol::{
    Cause, Change, ClientMessage, Delta, EditText, FileChange, Hello, Query, QueryResult, Reply, Request,
    RequestId, Role, ServerMessage, Subscription, TextRange, ViewKey,
};
use zap_session::editor::{ClientId, DiskChange, DocumentChange, Editor, Input, Output, ProjectFiles, codes};
use zap_session::rights::Authority;

const MAIN: &str = "module Main() {}\n";
const CSV: &str = "part,quantity\nR1,3\n";
const COPPER: &str =
    include_str!("../../../io/zap-io/tests/fixtures/projects/scart/gerbers/scart_12v_mega2-F_Cu.gbr");

const WRITER: ClientId = ClientId(1);
const VIEWER: ClientId = ClientId(2);

struct Harness {
    editor: Editor,
    next: u64,
}

impl Harness {
    /// A project with a CSV file, a Gerber file of an export and a picture in its directory.
    fn new() -> Harness {
        let mut editor = Editor::open(ProjectFiles {
            name: "p".to_owned(),
            root: "src/main.zap".to_owned(),
            files: vec![
                ("zap.toml".to_owned(), "[package]\nname = \"p\"\n".to_owned()),
                ("src/main.zap".to_owned(), MAIN.to_owned()),
            ],
            std: zap_lang::project::stdlib::embedded(),
            ..ProjectFiles::default()
        })
        .unwrap();
        let documents = [("data/stock.csv", 19), ("out/fab/top.gbr", 100), ("photo.png", 5)];
        let changes = documents.map(|(path, bytes)| DocumentChange {
            path: path.to_owned(),
            bytes: Some(bytes),
        });
        assert_eq!(editor.handle(Input::Documents(changes.to_vec())), Vec::new());
        Harness { editor, next: 0 }
    }

    fn send(&mut self, client: ClientId, request: Request) -> Vec<Output> {
        self.next += 1;
        let id = RequestId(self.next);
        self.editor
            .handle(Input::Message(client, ClientMessage { id, request }))
    }

    fn join(&mut self, client: ClientId, role: Role) -> Vec<ServerMessage> {
        self.editor.handle(Input::Connect(client, Authority::Owner));
        self.send(client, Request::Hello(Hello::new(format!("{client:?}"), role)));
        to(
            &self.send(client, Request::Subscribe(Subscription::all(Vec::new()))),
            client,
        )
    }

    /// Opens `path` as an adapter would: reads `text` when the core asks for it.
    fn open(&mut self, client: ClientId, path: &str, text: &str) -> Vec<ServerMessage> {
        let out = self.send(
            client,
            Request::Open {
                path: path.to_owned(),
            },
        );
        if out
            == [Output::Read {
                path: path.to_owned(),
            }]
        {
            let read = Input::Read {
                path: path.to_owned(),
                text: Ok(text.to_owned()),
            };
            return to(&self.editor.handle(read), client);
        }
        to(&out, client)
    }

    /// Replaces the first `old` of the file by `new`.
    fn edit(&mut self, client: ClientId, path: &str, text: &str, old: &str, new: &str) -> Vec<Output> {
        let start = u32::try_from(text.find(old).unwrap()).unwrap();
        let end = start + u32::try_from(old.len()).unwrap();
        let base = self.editor.revision();
        self.send(
            client,
            Request::EditText(EditText {
                base,
                files: vec![FileChange {
                    path: path.to_owned(),
                    change: Change::Edit {
                        edits: vec![TextRange {
                            start,
                            end,
                            insert: new.to_owned(),
                        }],
                    },
                }],
                live: false,
                propose: false,
                dry_run: false,
                intent: None,
            }),
        )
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

fn deltas(out: &[Output], client: ClientId) -> Vec<Delta> {
    to(out, client)
        .into_iter()
        .filter_map(|m| match m {
            ServerMessage::Delta(d) => Some(d),
            _ => None,
        })
        .collect()
}

fn written(out: &[Output]) -> Vec<(&str, Option<&str>)> {
    out.iter()
        .filter_map(|o| match o {
            Output::Write(writes) => Some(writes),
            _ => None,
        })
        .flatten()
        .map(|w| (w.path.as_str(), w.text.as_deref()))
        .collect()
}

fn opened_text(messages: &[ServerMessage]) -> Option<String> {
    messages.iter().find_map(|m| match m {
        ServerMessage::Opened { file, .. } => Some(file.text.clone()),
        _ => None,
    })
}

fn failure(messages: &[ServerMessage]) -> Option<String> {
    messages.iter().find_map(|m| match m {
        ServerMessage::Reply {
            reply: Reply::Failed { code, .. },
            ..
        } => Some(code.clone()),
        _ => None,
    })
}

#[test]
fn documents_are_listed_and_only_sources_are_sent() {
    let mut h = Harness::new();
    let messages = h.join(WRITER, Role::Writer);
    let listed: Vec<String> = messages
        .iter()
        .find_map(|m| match m {
            ServerMessage::Documents { documents } => {
                Some(documents.iter().map(|d| d.path.clone()).collect())
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(listed, ["data/stock.csv", "out/fab/top.gbr", "photo.png"]);
    let sent: Vec<String> = messages
        .iter()
        .find_map(|m| match m {
            ServerMessage::Snapshot { snapshot, .. } => snapshot.files.clone(),
            _ => None,
        })
        .unwrap()
        .into_iter()
        .map(|f| f.path)
        .collect();
    assert_eq!(sent, ["src/main.zap", "zap.toml"]);
}

#[test]
fn an_opened_document_is_edited_undone_and_written_and_others_do_not_hear_of_it() {
    let mut h = Harness::new();
    h.join(WRITER, Role::Writer);
    h.join(VIEWER, Role::Viewer);
    let revision = h.editor.revision();
    assert_eq!(
        opened_text(&h.open(WRITER, "data/stock.csv", CSV)).as_deref(),
        Some(CSV)
    );
    assert_eq!(h.editor.revision(), revision, "opening changes nothing");

    let out = h.edit(WRITER, "data/stock.csv", CSV, "3", "4,5");
    let delta = deltas(&out, WRITER).remove(0);
    assert_eq!(delta.files.len(), 1);
    assert!(delta.findings.is_none());
    assert!(deltas(&out, VIEWER).iter().all(|d| d.files.is_empty()));
    assert_eq!(
        written(&out),
        [("data/stock.csv", Some("part,quantity\nR1,4,5\n"))]
    );

    // Not Zap, so undoing must not mind what Zap's parser thinks of it.
    let out = h.send(WRITER, Request::Undo);
    assert_eq!(deltas(&out, WRITER).len(), 1, "{out:?}");
    assert_eq!(written(&out), [("data/stock.csv", Some(CSV))]);
    let out = h.send(WRITER, Request::Redo);
    assert_eq!(deltas(&out, WRITER).len(), 1, "{out:?}");

    assert_eq!(
        written(&out),
        [("data/stock.csv", Some("part,quantity\nR1,4,5\n"))]
    );
    assert!(!h.editor.is_pending());

    // What the watcher tells of our own write is no news.
    let out = h.editor.handle(Input::Read {
        path: "data/stock.csv".to_owned(),
        text: Ok("part,quantity\nR1,4,5\n".to_owned()),
    });
    assert_eq!(out, Vec::new());
}

#[test]
fn a_viewer_opens_documents_but_does_not_change_them() {
    let mut h = Harness::new();
    h.join(WRITER, Role::Writer);
    h.join(VIEWER, Role::Viewer);
    assert!(opened_text(&h.open(VIEWER, "data/stock.csv", CSV)).is_some());
    let out = h.edit(VIEWER, "data/stock.csv", CSV, "3", "4");
    assert_eq!(failure(&to(&out, VIEWER)).as_deref(), Some(codes::READ_ONLY));
}

#[test]
fn what_an_export_wrote_is_shown_and_not_edited() {
    let mut h = Harness::new();
    h.join(WRITER, Role::Writer);
    h.open(WRITER, "out/fab/top.gbr", COPPER);
    let out = h.edit(WRITER, "out/fab/top.gbr", COPPER, "G04", "G05");
    assert!(failure(&to(&out, WRITER)).is_some(), "{out:?}");
}

#[test]
fn a_file_of_std_is_opened_without_being_listed() {
    let mut h = Harness::new();
    h.join(WRITER, Role::Writer);
    let text = opened_text(&h.open(WRITER, "std/passive.zap", "not from the disk"));
    assert!(text.unwrap().contains("Resistor"));
    assert!(h.editor.documents().iter().all(|d| !d.path.starts_with("std/")));
    let missing = h.open(WRITER, "std/no_such.zap", "");
    assert_eq!(failure(&missing).as_deref(), Some(codes::UNREADABLE));
}

#[test]
fn a_file_that_cannot_be_read_is_a_failure_with_the_reason() {
    let mut h = Harness::new();
    h.join(WRITER, Role::Writer);
    let missing = h.open(WRITER, "no/such.csv", "");
    assert_eq!(failure(&missing).as_deref(), Some(codes::UNREADABLE));
    h.send(
        WRITER,
        Request::Open {
            path: "photo.png".to_owned(),
        },
    );
    let out = h.editor.handle(Input::Read {
        path: "photo.png".to_owned(),
        text: Err("it is not a text file".to_owned()),
    });
    assert_eq!(failure(&to(&out, WRITER)).as_deref(), Some(codes::UNREADABLE));
}

#[test]
fn an_opened_document_follows_the_disk() {
    let mut h = Harness::new();
    h.join(WRITER, Role::Writer);
    h.open(WRITER, "data/stock.csv", CSV);
    let changed = |bytes| {
        Input::Documents(vec![DocumentChange {
            path: "data/stock.csv".to_owned(),
            bytes,
        }])
    };
    let out = h.editor.handle(changed(Some(4)));
    assert!(out.contains(&Output::Read {
        path: "data/stock.csv".to_owned()
    }));
    let out = h.editor.handle(Input::Read {
        path: "data/stock.csv".to_owned(),
        text: Ok("a,b\n".to_owned()),
    });
    let delta = deltas(&out, WRITER).remove(0);
    assert_eq!(delta.cause, Cause::Disk);
    assert_eq!(written(&out), []);

    let out = h.editor.handle(changed(None));
    let delta = deltas(&out, WRITER).remove(0);
    assert_eq!(delta.files[0].change, Change::Delete);
    assert!(h.editor.documents().iter().all(|d| d.path != "data/stock.csv"));
    // A source that changes on disk goes on as before.
    let out = h.editor.handle(Input::Disk(vec![DiskChange {
        path: "src/main.zap".to_owned(),
        text: Some("module Main() {}\n// more\n".to_owned()),
    }]));
    assert_eq!(deltas(&out, WRITER).len(), 1);
}

#[test]
fn a_gerber_file_is_drawn_with_its_nets() {
    let mut h = Harness::new();
    h.join(WRITER, Role::Writer);
    let view = ViewKey::File {
        path: "out/fab/top.gbr".to_owned(),
    };
    let subscribe = Request::Subscribe(Subscription::all(vec![view.clone()]));
    // Not before it is open.
    let out = h.send(WRITER, subscribe.clone());
    assert_eq!(failure(&to(&out, WRITER)).as_deref(), Some(codes::UNKNOWN_VIEW));
    h.open(WRITER, "out/fab/top.gbr", COPPER);
    let out = h.send(WRITER, subscribe);
    let scene = to(&out, WRITER)
        .into_iter()
        .find_map(|m| match m {
            ServerMessage::Snapshot { snapshot, .. } => snapshot.scenes.into_iter().find(|s| s.view == view),
            _ => None,
        })
        .unwrap();
    assert_eq!(scene.layers.len(), 1);
    assert!(
        scene
            .picks
            .iter()
            .any(|(_, p)| p.kind == PickKind::Net && p.name.eq_ignore_ascii_case("gnd")),
        "{:?}",
        scene.picks.iter().take(5).collect::<Vec<_>>()
    );
}

#[test]
fn the_manifest_schema_is_there_without_a_design() {
    let mut h = Harness::new();
    h.join(WRITER, Role::Writer);
    let out = h.send(WRITER, Request::Query(Query::ManifestSchema));
    let schema = to(&out, WRITER)
        .into_iter()
        .find_map(|m| match m {
            ServerMessage::Answer { answer, .. } => match answer.result {
                QueryResult::ManifestSchema(text) => Some(text),
                _ => None,
            },
            _ => None,
        })
        .unwrap();
    assert!(schema.contains("drc.clearance"), "{schema}");
}
