// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Files that a design names, through the editor core: a drawing is read when a statement names it, followed on disk,
//! asked about, added from outside the project, and imported by an operation.

use std::collections::{BTreeMap, VecDeque};

use zap_base::diag::Report;
use zap_protocol::op::Operation;
use zap_protocol::{
    Apply, Cause, Change, ClientMessage, Delta, DrawingInfo, EditText, FileChange, FileData, Hello,
    ParticipantKind, Query, QueryResult, Reply, Request, RequestId, Role, ServerMessage, Subscription,
    TextRange, ViewKey,
};
use zap_session::editor::{ClientId, DocumentChange, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;

const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  net gnd
  let t = TestPoint() { p: gnd }
}
";
const LAYOUT: &str = "place(t, at: (5mm, 5mm))\n";
const ME: ClientId = ClientId(1);
const AGENT: ClientId = ClientId(2);

fn square(side: u32) -> Vec<u8> {
    format!("<svg xmlns='http://www.w3.org/2000/svg' width='{side}mm' height='{side}mm' viewBox='0 0 {side} {side}'><rect id='edge' width='{side}' height='{side}'/></svg>").into_bytes()
}

/// The editor and a directory of files that are no sources.
struct Harness {
    editor: Editor,
    disk: BTreeMap<String, Vec<u8>>,
    next: u64,
    loads: Vec<String>,
}

impl Harness {
    fn new(layout: &str, disk: &[(&str, Vec<u8>)]) -> Harness {
        let file = |path: &str, text: &str| (path.to_owned(), text.to_owned());
        let editor = Editor::open(ProjectFiles {
            releases: None,
            models: None,
            name: "p".to_owned(),
            root: "src/main.zap".to_owned(),
            files: vec![
                file("zap.toml", "[package]\nname = \"p\"\n"),
                file("src/main.zap", MAIN),
                file("src/main.pcb.zap", layout),
            ],
            std: zap_lang::project::stdlib::embedded(),
            dependencies: zap_session::editor::Dependencies::default(),
            modules: Vec::new(),
            libraries: None,
            code: zap_build::modules::Runtime::default(),
            date: zap_build::date::SessionDate::default(),
        })
        .unwrap();
        let disk: BTreeMap<_, _> = disk.iter().map(|(p, d)| ((*p).to_owned(), d.clone())).collect();
        let mut h = Harness {
            editor,
            disk,
            next: 0,
            loads: Vec::new(),
        };
        let paths: Vec<String> = h.disk.keys().cloned().collect();
        h.changed(&paths);
        h.editor.handle(Input::Connect(ME, Authority::Owner));
        h.send(ME, Request::Hello(Hello::new("ada", Role::Writer)));
        let view = Subscription::all(vec![ViewKey::Board]);
        h.send(ME, Request::Subscribe(view));
        h
    }

    /// Does what the core asks for, as the server does, and returns what it said to the clients.
    fn act(&mut self, outputs: Vec<Output>) -> Vec<(ClientId, ServerMessage)> {
        let mut outputs = VecDeque::from(outputs);
        let mut said = Vec::new();
        while let Some(output) = outputs.pop_front() {
            let answer = match output {
                Output::Send(client, message) => {
                    said.push((client, message));
                    continue;
                }
                Output::Load { path } => {
                    self.loads.push(path.clone());
                    let data = self
                        .disk
                        .get(&path)
                        .cloned()
                        .ok_or_else(|| "it is gone".to_owned());
                    Input::Asset { path, data }
                }
                Output::Create {
                    client,
                    id,
                    path,
                    data,
                } => {
                    let there = self.disk.entry(path.clone()).or_insert_with(|| data.clone());
                    let result = if *there == data {
                        Ok(data.len() as u64)
                    } else {
                        Err("another file".to_owned())
                    };
                    Input::Created {
                        client,
                        id,
                        path,
                        result,
                    }
                }
                _ => continue,
            };
            outputs.extend(self.editor.handle(answer));
        }
        said
    }

    fn send(&mut self, client: ClientId, request: Request) -> Vec<ServerMessage> {
        self.next += 1;
        let id = RequestId(self.next);
        let out = self
            .editor
            .handle(Input::Message(client, ClientMessage { id, request }));
        let said = self.act(out);
        said.into_iter()
            .filter(|(to, _)| *to == client)
            .map(|(_, m)| m)
            .collect()
    }

    fn changed(&mut self, paths: &[String]) -> Vec<(ClientId, ServerMessage)> {
        let changes = paths.iter().map(|path| DocumentChange {
            path: path.clone(),
            bytes: self.disk.get(path).map(|d| d.len() as u64),
        });
        let out = self.editor.handle(Input::Documents(changes.collect()));
        self.act(out)
    }

    fn put(&mut self, path: &str, data: Option<Vec<u8>>) -> Vec<(ClientId, ServerMessage)> {
        match data {
            Some(data) => self.disk.insert(path.to_owned(), data),
            None => self.disk.remove(path),
        };
        self.changed(&[path.to_owned()])
    }

    fn type_layout(&mut self, text: &str) -> Vec<ServerMessage> {
        let path = "src/main.pcb.zap".to_owned();
        let old = self.editor.text(&path).unwrap();
        let edits = vec![TextRange {
            start: 0,
            end: u32::try_from(old.len()).unwrap(),
            insert: text.to_owned(),
        }];
        self.send(
            ME,
            Request::EditText(EditText {
                base: self.editor.revision(),
                files: vec![FileChange {
                    path,
                    change: Change::Edit { edits },
                }],
                live: false,
                propose: false,
                dry_run: false,
                intent: None,
            }),
        )
    }

    /// The width of the board in millimetres.
    fn width(&self) -> i64 {
        let outer = &self.editor.build().unwrap().layout().board.outline.outer;
        let x = || outer.iter().map(|p| p.x.0);
        (x().max().unwrap() - x().min().unwrap()) / 1_000_000
    }

    fn missing(&self) -> bool {
        has_missing(self.editor.findings())
    }
}

fn has_missing(findings: &[Report]) -> bool {
    findings.iter().any(|f| f.code == "import.missing")
}

fn deltas(messages: &[ServerMessage]) -> Vec<&Delta> {
    let deltas = messages.iter().filter_map(|m| match m {
        ServerMessage::Delta(delta) => Some(delta),
        _ => None,
    });
    deltas.collect()
}

fn replied(messages: &[ServerMessage]) -> Result<(), String> {
    let reply = messages.iter().find_map(|m| match m {
        ServerMessage::Reply { reply, .. } => Some(reply),
        _ => None,
    });
    match reply.unwrap_or_else(|| panic!("no reply in {messages:?}")) {
        Reply::Failed { code, message, .. } => Err(format!("{code}: {message}")),
        _ => Ok(()),
    }
}

fn drawing(messages: &[ServerMessage]) -> DrawingInfo {
    let answer = messages.iter().find_map(|m| match m {
        ServerMessage::Answer { answer, .. } => Some(&answer.result),
        _ => None,
    });
    match answer {
        Some(QueryResult::Drawing(info)) => (**info).clone(),
        _ => panic!("no drawing in {messages:?}"),
    }
}

fn ask(path: Option<&str>, data: Option<Vec<u8>>, layer: Option<&str>) -> Request {
    Request::Query(Query::Drawing {
        path: path.map(str::to_owned),
        data: data.map(FileData),
        layer: layer.map(str::to_owned),
        block: None,
        unit_nm: None,
        fit_width_nm: None,
        fit_height_nm: None,
        width_nm: None,
        trace: None,
        threshold: None,
        invert: None,
        tolerance_nm: None,
        min_area_um2: None,
        pitch_nm: None,
        smallest_nm: None,
        angle: None,
    })
}

fn state(statement: &str) -> Request {
    Request::Apply(Apply::new(vec![Operation::SetFact {
        in_component: Some("Main".to_owned()),
        facet: Some("layout".to_owned()),
        statement: statement.to_owned(),
    }]))
}

const EDGE: &str = "board_outline(import_shape(\"/mech/edge.svg\").closed())\n";

#[test]
fn a_design_gets_the_file_it_names_and_follows_it() {
    let mut h = Harness::new(
        LAYOUT,
        &[("mech/edge.svg", square(30)), ("mech/other.svg", square(9))],
    );
    assert!(h.loads.is_empty(), "nobody names them");
    let said = h.type_layout(&format!("{LAYOUT}{EDGE}"));
    assert_eq!(h.loads, ["mech/edge.svg"]);
    assert_eq!(h.width(), 30);
    // Nobody hears that a file is missing that is only not read yet.
    let told = deltas(&said);
    assert!(
        told.iter()
            .all(|d| !d.findings.as_deref().is_some_and(has_missing)),
        "{told:#?}"
    );
    let last = told.last().unwrap();
    assert_eq!((&last.cause, last.base == last.revision), (&Cause::Asset, true));
    let revision = h.editor.revision();
    assert!(!h.editor.is_pending(), "a drawing is not written back");

    // Another program saves it, and the board changes without a change of the text.
    h.put("mech/edge.svg", Some(square(40)));
    assert_eq!((h.width(), h.editor.revision()), (40, revision));
    assert!(
        h.put("mech/other.svg", Some(square(8)))
            .iter()
            .all(|(_, m)| !matches!(m, ServerMessage::Delta(_)))
    );

    // Gone, it is missing; back again, it is not.
    h.put("mech/edge.svg", None);
    assert!(h.missing());
    h.put("mech/edge.svg", Some(square(20)));
    assert!(!h.missing());
    assert_eq!(h.width(), 20);

    // An undo takes back the text alone.
    h.send(ME, Request::Undo);
    assert_eq!(h.editor.text("src/main.pcb.zap").unwrap(), LAYOUT);
    h.send(ME, Request::Redo);
    assert_eq!(h.width(), 20);
}

#[test]
fn a_project_opens_with_its_drawing_and_an_open_document_is_the_drawing() {
    let mut h = Harness::new(&format!("{LAYOUT}{EDGE}"), &[("mech/edge.svg", square(30))]);
    assert!(!h.missing());
    assert_eq!(h.width(), 30);
    // Opened as text, the design follows what is typed there.
    let path = "mech/edge.svg".to_owned();
    h.next += 1;
    let message = ClientMessage {
        id: RequestId(h.next),
        request: Request::Open { path: path.clone() },
    };
    let out = h.editor.handle(Input::Message(ME, message));
    assert_eq!(out, [Output::Read { path: path.clone() }]);
    let text = String::from_utf8(square(30)).unwrap();
    let read = Input::Read {
        path: path.clone(),
        text: Ok(text.clone()),
    };
    let out = h.editor.handle(read);
    h.act(out);
    assert_eq!(h.width(), 30);
    let new = String::from_utf8(square(50)).unwrap();
    let edits = vec![TextRange {
        start: 0,
        end: u32::try_from(text.len()).unwrap(),
        insert: new,
    }];
    let edit = EditText {
        base: h.editor.revision(),
        files: vec![FileChange {
            path,
            change: Change::Edit { edits },
        }],
        live: false,
        propose: false,
        dry_run: false,
        intent: None,
    };
    replied(&h.send(ME, Request::EditText(edit))).unwrap();
    assert_eq!(h.width(), 50);
}

#[test]
fn a_drawing_is_shown_added_and_imported() {
    let mut h = Harness::new(LAYOUT, &[("mech/edge.svg", square(30))]);
    let info = drawing(&h.send(ME, ask(Some("mech/edge.svg"), None, None)));
    assert_eq!(
        (info.format.as_str(), info.min, info.max),
        ("svg", (0, 0), (30_000_000, 30_000_000))
    );
    assert_eq!(
        (info.lines.len(), info.painted.len(), &info.not_closed),
        (1, 1, &None)
    );
    assert!(info.layers.iter().any(|l| l.name == "edge"), "{:?}", info.layers);
    // The one from elsewhere is the same before it is in the project.
    assert_eq!(drawing(&h.send(ME, ask(None, Some(square(30)), None))), info);
    let no = replied(&h.send(ME, ask(Some("mech/edge.svg"), None, Some("top")))).unwrap_err();
    assert!(no.contains("no layer `top`"), "{no}");
    let no = replied(&h.send(ME, ask(Some("mech/none.svg"), None, None))).unwrap_err();
    assert!(no.contains("no file"), "{no}");

    let add = |path: &str, data: Vec<u8>| Request::AddFile {
        path: path.to_owned(),
        data: FileData(data),
    };
    replied(&h.send(ME, add("assets/new.svg", square(25)))).unwrap();
    replied(&h.send(ME, add("assets/new.svg", square(25)))).unwrap();
    assert!(
        replied(&h.send(ME, add("assets/new.svg", square(26)))).is_err(),
        "never over another file"
    );
    for path in [
        "src/a.zap",
        "zap.lock",
        "../a.svg",
        "/a.svg",
        "a/./b.svg",
        ".git/a.svg",
        "std/a.svg",
    ] {
        assert!(replied(&h.send(ME, add(path, square(1)))).is_err(), "{path}");
    }
    h.editor.handle(Input::Connect(AGENT, Authority::Owner));
    let mut hello = Hello::new("bot", Role::Writer);
    hello.kind = ParticipantKind::Agent;
    h.send(AGENT, Request::Hello(hello));
    assert!(
        replied(&h.send(AGENT, add("assets/bot.svg", square(1)))).is_err(),
        "who proposes adds no files"
    );

    // The operation is judged by the file, which nobody read before.
    h.loads.clear();
    replied(&h.send(
        ME,
        state("board_outline(import_shape(\"/assets/new.svg\").closed())"),
    ))
    .unwrap();
    assert_eq!(
        (h.width(), h.loads.as_slice()),
        (25, ["assets/new.svg".to_owned()].as_slice())
    );
    // A board has one outline: the next takes its place.
    replied(&h.send(
        ME,
        state("board_outline(import_shape(\"/mech/edge.svg\", unit: 2mm).closed())"),
    ))
    .unwrap();
    assert_eq!(h.width(), 60);
    let text = h.editor.text("src/main.pcb.zap").unwrap();
    assert_eq!(text.matches("board_outline").count(), 1, "{text}");
    // What the file does not have is refused.
    let no = replied(&h.send(
        ME,
        state(
            "let a = marking(on: silk(top), shape: import_shape(\"/mech/edge.svg\", layer: \"b\").painted())",
        ),
    ));
    assert!(no.is_err());
    assert_eq!(h.editor.text("src/main.pcb.zap").unwrap(), text);
}

#[test]
fn a_picture_is_answered_as_it_is_traced() {
    let fixtures = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../io/zap-io/tests/fixtures/drawings"
    );
    let logo = std::path::Path::new(fixtures).join("logo.png");
    let mut h = Harness::new(LAYOUT, &[("assets/logo.png", std::fs::read(logo).unwrap())]);
    let mut asked = |change: &dyn Fn(&mut Query)| {
        let mut request = ask(Some("assets/logo.png"), None, None);
        if let Request::Query(query) = &mut request {
            change(query);
        }
        h.send(ME, request)
    };
    let wide = |query: &mut Query, how: &str| {
        if let Query::Drawing {
            width_nm,
            trace,
            pitch_nm,
            ..
        } = query
        {
            (*width_nm, *trace, *pitch_nm) = (Some(20_000_000), Some(how.to_owned()), Some(500_000));
        }
    };
    let outline = drawing(&asked(&|q| wide(q, "outline")));
    assert_eq!(
        (outline.format.as_str(), outline.unit.as_str()),
        ("png", "0.05mm")
    );
    assert_eq!(
        (outline.painted.len(), outline.lines.len()),
        (7, 10),
        "holes are lines"
    );
    assert_eq!((outline.not_closed, outline.not_painted), (None, None));
    let middle = drawing(&asked(&|q| wide(q, "centerline")));
    assert!(middle.not_closed.is_some() && middle.not_painted.is_none());
    let dots = drawing(&asked(&|q| wide(q, "halftone")));
    assert!(dots.painted.len() > 200, "{}", dots.painted.len());
    // How wide it becomes is not in the file.
    let said = format!("{:?}", asked(&|_| {}));
    assert!(said.contains("a picture needs `width_nm`"), "{said}");
}
