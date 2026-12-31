// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! STEP files of a design in the editor: the board shows at once without them, a job imports them, and what is wrong
//! with a file reaches the findings.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use zap_base::num::Nm;
use zap_base::world::ContentHash;
use zap_build::{ImportedModel, ModelSource};
use zap_geom::cad::{CadError, EngineId, Model, ModelPart, SCHEMA};
use zap_protocol::scene::SceneSnapshot;
use zap_protocol::{
    Cause, ClientMessage, Delta, Hello, ParticipantId, Request, RequestId, Role, ServerMessage, Subscription,
    ViewKey,
};
use zap_session::editor::{ClientId, DiskChange, Editor, Input, Output, ProjectFiles, views};
use zap_session::rights::Authority;

const WRITER: ClientId = ClientId(1);

/// Takes a file that says `good` for a triangle, and refuses every other.
#[derive(Debug, Default)]
struct Triangles {
    known: Mutex<BTreeMap<ContentHash, ImportedModel>>,
    imports: Mutex<usize>,
}

impl ModelSource for Triangles {
    fn import(&self, content: ContentHash, step: &[u8]) -> ImportedModel {
        if let Some(known) = self.ready(content) {
            return known;
        }
        *self.imports.lock().unwrap() += 1;
        let made = if step.starts_with(b"good") {
            Ok((content, triangle()))
        } else {
            Err(Arc::new(CadError::bad_output("no shape".to_owned())))
        };
        self.known.lock().unwrap().insert(content, made.clone());
        made
    }

    fn ready(&self, content: ContentHash) -> Option<ImportedModel> {
        self.known.lock().unwrap().get(&content).cloned()
    }
}

fn triangle() -> Arc<Model> {
    let at = |x: i64, y: i64, z: i64| [Nm(x * 1_000_000), Nm(y * 1_000_000), Nm(z * 1_000_000)];
    Arc::new(Model {
        schema: SCHEMA,
        engine: EngineId {
            name: "test".into(),
            version: "1".into(),
            adapter: 1,
        },
        units: Vec::new(),
        parts: vec![ModelPart {
            name: String::new(),
            color: None,
            positions: vec![at(0, 0, 0), at(1, 2, 0), at(1, 0, 3)],
            indices: vec![0, 1, 2],
        }],
        planes: Vec::new(),
        notes: Vec::new(),
    })
}

struct Session {
    editor: Editor,
    source: Arc<Triangles>,
    board: SceneSnapshot,
}

fn open(step: &str) -> Session {
    let main = "use std::units::*
use std::electrical::Net
use std::package::Package

package Land() -> [layout, body] {
  pad(\"1\", shape: rect(1mm, 1mm), at: (0mm, 0mm))
  body(step(\"../part.step\"))
}
component Part(package: Package = Custom(Land())) {
  port a: Net
}
module Main() {
  net x
  let j = Part() { a: x }
  let k = Part() { a: x }
}
";
    let layout = "place(j, at: (0mm, 0mm))
place(k, at: (10mm, 0mm))
board_outline(rect(40mm, 20mm))
";
    let files = [
        ("zap.toml", "[package]\nname = \"p\"\n"),
        ("src/main.zap", main),
        ("src/main.pcb.zap", layout),
        ("part.step", step),
    ];
    let source = Arc::new(Triangles::default());
    let mut editor = Editor::open(ProjectFiles {
        models: Some(source.clone()),
        releases: None,
        name: "p".to_owned(),
        root: "src/main.zap".to_owned(),
        files: files.map(|(p, t)| (p.to_owned(), t.to_owned())).to_vec(),
        std: zap_lang::project::stdlib::embedded(),
        dependencies: zap_session::editor::Dependencies::default(),
        modules: Vec::new(),
        libraries: None,
        code: zap_build::modules::Runtime::default(),
        date: zap_build::date::SessionDate::default(),
    })
    .unwrap();
    editor.handle(Input::Connect(WRITER, Authority::Owner));
    let requests = [
        Request::Hello(Hello::new("test", Role::Writer)),
        Request::Solids,
        Request::Subscribe(Subscription::all(vec![ViewKey::Board])),
    ];
    let mut board = None;
    for (i, request) in (1..).zip(requests) {
        let id = RequestId(i);
        for out in editor.handle(Input::Message(WRITER, ClientMessage { id, request })) {
            match out {
                Output::Send(_, ServerMessage::Snapshot { snapshot, .. }) => {
                    board = snapshot.scenes.first().map(|s| (**s).clone());
                }
                Output::Send(_, ServerMessage::Solids { solids, .. }) => {
                    for (board, solids) in board.iter_mut().zip(solids) {
                        board.put_solids((*solids).clone());
                    }
                }
                _ => {}
            }
        }
    }
    Session {
        editor,
        source,
        board: board.expect("a snapshot of the board"),
    }
}

impl Session {
    fn take(&mut self, out: Vec<Output>) -> Vec<Delta> {
        let deltas = out.into_iter().filter_map(|o| match o {
            Output::Send(_, ServerMessage::Delta(delta)) => Some(delta),
            _ => None,
        });
        let deltas: Vec<Delta> = deltas.collect();
        for scene in deltas.iter().flat_map(|d| &d.scenes) {
            self.board.apply(scene);
        }
        deltas
    }

    fn exact(&self) -> SceneSnapshot {
        views::scene_of(&ViewKey::Board, self.editor.build().map(|b| &**b)).unwrap()
    }
}

#[test]
fn the_board_shows_at_once_and_gets_its_models_from_a_job() {
    let mut s = open("good");
    assert_eq!(
        *s.source.imports.lock().unwrap(),
        0,
        "opening waits for no import"
    );
    let without = s.board.clone();
    let out = s.editor.settle();
    let deltas = s.take(out);
    // The settled board is pinned with the numbers of its parts, and the rules run again over the text with the pins.
    let by = ParticipantId::SOLVER.to_owned();
    assert_eq!(
        deltas.iter().map(|d| &d.cause).collect::<Vec<_>>(),
        [&Cause::Rules, &Cause::Board, &Cause::Text { by }, &Cause::Board]
    );
    assert_ne!(s.board, without);
    assert_eq!(s.board, s.exact());
    assert_eq!(*s.source.imports.lock().unwrap(), 1, "two parts of one file");

    // The next edit has the model already: its own delta is exact.
    let text = s
        .editor
        .text("src/main.pcb.zap")
        .unwrap()
        .replace("(10mm, 0mm)", "(12mm, 0mm)");
    let change = DiskChange {
        path: "src/main.pcb.zap".to_owned(),
        text: Some(text),
    };
    let out = s.editor.handle(Input::Disk(vec![change]));
    s.take(out);
    assert_eq!(s.board, s.exact());
    let out = s.editor.settle();
    assert!(s.take(out).iter().all(|d| d.scenes.is_empty()));
    assert_eq!(*s.source.imports.lock().unwrap(), 1);
}

#[test]
fn a_dependency_that_changes_leaves_the_models() {
    use zap_base::world::{DependencyId, Root, RootedPath, VPath};
    let mut s = open("good");
    let out = s.editor.settle();
    s.take(out);
    let with = s.board.clone();
    let of = Root::Dependency(DependencyId::new("blocks"));
    let step = RootedPath::new(of, VPath::new("models/usb.step").unwrap());
    let now = zap_session::editor::Dependencies {
        files: vec![(step, vec![0xff, 0x00])],
        ..Default::default()
    };
    let out = s.editor.handle(Input::Dependencies(now));
    s.take(out);
    let out = s.editor.settle();
    s.take(out);
    assert_eq!(s.board, with);
}
#[test]
fn a_file_without_a_shape_is_a_finding() {
    let mut s = open("bad");
    let codes =
        |s: &Session| -> Vec<String> { s.editor.findings().iter().map(|f| f.code.to_string()).collect() };
    assert_eq!(codes(&s), Vec::<String>::new());
    let out = s.editor.settle();
    let deltas = s.take(out);
    assert_eq!(codes(&s), ["cad.bad_output"]);
    assert!(deltas.iter().any(|d| d.findings.is_some()));
}
