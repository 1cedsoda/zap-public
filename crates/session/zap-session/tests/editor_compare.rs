// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Two states of a project compared in a session: the list, the pictures, and who gets them when.

use std::sync::Arc;

use zap_base::color::Rgba;
use zap_base::world::{Commit, CommitId, Date, MemoryWorld};
use zap_build::release::{NoRelease, Release, Releases};
use zap_lang::project::{ProjectLinks, ProjectWorld, stdlib};
use zap_protocol::compare::{ChangeNature, ChangeSubject, DiffKind, DiffReport, Look, Sides};
use zap_protocol::op::{ObjectPath, Operation};
use zap_protocol::scene::{PickKind, SceneSnapshot};
use zap_protocol::{
    Apply, ClientMessage, Hello, Query, QueryResult, Reply, Request, RequestId, Role, ServerMessage,
    Subscription, ViewKey,
};
use zap_scene::{Fill, Item, Shape};
use zap_session::editor::{ClientId, Editor, Input, Output, ProjectFiles, codes};
use zap_session::rights::Authority;

const MANIFEST: &str = "[package]\nname = \"pair\"\n";
const OLD: &str = "use std::units::*
use std::electrical::Net
use std::package::*
use std::passive::Resistor

module Main() {
  net a
  net b
  net c
  let r_value = Resistor(value: 1kΩ, package: Chip(I0603)) { a: a, b: b }
  let r_wire = Resistor(value: 2kΩ, package: Chip(I0603)) { a: a, b: b }
  let r_moved = Resistor(value: 4kΩ, package: Chip(I0603)) { a: b, b: c }
  let r_same = Resistor(value: 5kΩ, package: Chip(I0603)) { a: b, b: c }
  let r_gone = Resistor(value: 6kΩ, package: Chip(I0603)) { a: a, b: c }
}
";
const OLD_BOARD: &str = "place(r_value, at: (0mm, 0mm))
place(r_wire, at: (5mm, 0mm))
place(r_moved, at: (10mm, 0mm))
place(r_same, at: (15mm, 0mm))
place(r_gone, at: (20mm, 0mm))
";
const OLD_SHEET: &str = "place(r_value, at: (0mm, 0mm))
place(r_wire, at: (50.8mm, 0mm))
place(r_moved, at: (101.6mm, 0mm))
place(r_same, at: (152.4mm, 0mm))
place(r_gone, at: (203.2mm, 0mm))
";

fn new_main() -> String {
    OLD.replace("value: 1kΩ", "value: 3kΩ")
        .replace(
            "2kΩ, package: Chip(I0603)) { a: a, b: b }",
            "2kΩ, package: Chip(I0603)) { a: a, b: c }",
        )
        .replace("r_gone = Resistor(value: 6kΩ", "r_new = Resistor(value: 7kΩ")
}

fn new_board() -> String {
    OLD_BOARD
        .replace("(10mm, 0mm)", "(10mm, 8mm)")
        .replace("place(r_gone, at: (20mm, 0mm))", "place(r_new, at: (25mm, 0mm))")
}

fn new_sheet() -> String {
    OLD_SHEET.replace("(101.6mm, 0mm)", "(101.6mm, 50.8mm)").replace(
        "place(r_gone, at: (203.2mm, 0mm))",
        "place(r_new, at: (203.2mm, 0mm))",
    )
}

/// A repository with one commit, called `v1`.
#[derive(Debug)]
struct OneCommit(Arc<Release>);

impl Releases for OneCommit {
    fn release(&self, _: &str) -> Result<Arc<Release>, NoRelease> {
        Err(NoRelease::UnknownTag)
    }

    fn revision(&self, name: &str) -> Result<(Commit, Arc<Release>), NoRelease> {
        match name {
            "v1" | "HEAD" => Ok((commit(), Arc::clone(&self.0))),
            _ => Err(NoRelease::UnknownTag),
        }
    }

    fn history(&self, count: usize) -> Result<Vec<Commit>, NoRelease> {
        Ok(vec![commit(); count.min(1)])
    }
}

fn commit() -> Commit {
    Commit {
        id: CommitId::new("0123456789abcdef"),
        date: Date::new(2026, 3, 1).unwrap(),
        summary: "the first board".to_owned(),
    }
}

struct Session {
    editor: Editor,
    next: u64,
}

const CLIENT: ClientId = ClientId(1);

impl Session {
    fn new() -> Session {
        let world = MemoryWorld::builder()
            .file("zap.toml", MANIFEST)
            .file("src/main.zap", OLD)
            .file("src/main.pcb.zap", OLD_BOARD)
            .file("src/main.sch.zap", OLD_SHEET)
            .build()
            .unwrap();
        let world = ProjectWorld::new(world, stdlib::embedded());
        let release = Release::new(Arc::new(world), ProjectLinks::default(), "pair".to_owned());
        Session::with(
            &[
                ("zap.toml", MANIFEST),
                ("src/main.zap", &new_main()),
                ("src/main.pcb.zap", &new_board()),
                ("src/main.sch.zap", &new_sheet()),
            ],
            Some(Arc::new(OneCommit(Arc::new(release)))),
        )
    }

    fn with(files: &[(&str, &str)], releases: Option<Arc<dyn Releases>>) -> Session {
        let file = |(path, text): &(&str, &str)| ((*path).to_owned(), (*text).to_owned());
        let project = ProjectFiles {
            name: "pair".to_owned(),
            root: "src/main.zap".to_owned(),
            files: files.iter().map(file).collect(),
            std: stdlib::embedded(),
            releases,
            ..ProjectFiles::default()
        };
        let mut session = Session {
            editor: Editor::open(project).expect("a project"),
            next: 0,
        };
        session.editor.handle(Input::Connect(CLIENT, Authority::Owner));
        session.send(Request::Hello(Hello::new("Ada".to_owned(), Role::Writer)));
        session
    }

    fn send(&mut self, request: Request) -> Vec<ServerMessage> {
        self.next += 1;
        let id = RequestId(self.next);
        sent(
            self.editor
                .handle(Input::Message(CLIENT, ClientMessage { id, request })),
        )
    }

    fn settle(&mut self) -> Vec<ServerMessage> {
        sent(self.editor.settle())
    }

    fn compare(&mut self, query: Query) -> Result<DiffReport, String> {
        let mut out = self.send(Request::Query(query));
        out.extend(self.settle());
        let answer = out.into_iter().find_map(|m| match m {
            ServerMessage::Answer { answer, .. } => match answer.result {
                QueryResult::Diff(report) => Some(Ok(*report)),
                other => panic!("{other:?}"),
            },
            ServerMessage::Reply {
                reply: Reply::Failed { code, .. },
                ..
            } => Some(Err(code)),
            _ => None,
        });
        answer.expect("an answer")
    }

    fn picture(&mut self, sheet: Option<&str>, look: Look) -> SceneSnapshot {
        let view = ViewKey::Diff {
            sides: Sides::of(None, None, None, None),
            sheet: sheet.map(str::to_owned),
            look,
        };
        self.send(Request::Subscribe(Subscription::all(vec![view.clone()])));
        self.settle();
        self.editor.scene(&view).expect("a scene")
    }
}

fn sent(out: Vec<Output>) -> Vec<ServerMessage> {
    let sent = out.into_iter().filter_map(|o| match o {
        Output::Send(_, message) => Some(message),
        _ => None,
    });
    sent.collect()
}

fn diff(from: Option<&str>) -> Query {
    Query::Diff {
        from: from.map(str::to_owned),
        to: None,
        from_context: None,
        to_context: None,
    }
}

/// The items of the part or net `name`.
fn items(scene: &SceneSnapshot, kind: PickKind, name: &str) -> Vec<Item> {
    let layers = scene.to_scene().layers;
    let all = layers.into_values().flat_map(|layer| layer.items);
    let of = |item: &Item| {
        item.pick
            .and_then(|p| scene.pick(p))
            .is_some_and(|p| p.kind == kind && p.name == name)
    };
    all.filter(of).collect()
}

fn is_gray(c: Rgba) -> bool {
    c.r.abs_diff(c.g).max(c.g.abs_diff(c.b)) < 24
}

fn colors(items: &[Item]) -> Vec<Rgba> {
    items
        .iter()
        .filter_map(|i| i.style.color)
        .filter(|c| !is_gray(*c))
        .collect()
}

fn is_green(c: &Rgba) -> bool {
    c.g > c.r && c.g > c.b
}

fn is_red(c: &Rgba) -> bool {
    c.r > 180 && c.g < 100 && c.b < 100
}

fn is_amber(c: &Rgba) -> bool {
    c.r > c.g && c.g > c.b.saturating_add(40)
}

#[test]
fn the_list_tells_what_is_another_circuit_and_what_only_lies_elsewhere() {
    let mut s = Session::new();
    let report = s.compare(diff(Some("v1"))).unwrap();
    assert_eq!(report.from.commit.as_ref().unwrap().summary, "the first board");
    assert_eq!(report.to.revision, None);
    assert!(report.has_board);
    let of = |subject| -> Vec<(DiffKind, ChangeNature, &str)> {
        // Designators count along the board, so some parts are called something else.
        let all = report.changes.iter().filter(|c| c.nature != ChangeNature::Naming);
        let all = all.filter(|c| c.subject == subject);
        all.map(|c| (c.kind, c.nature, c.name())).collect()
    };
    assert_eq!(
        of(ChangeSubject::Part),
        [
            (DiffKind::Added, ChangeNature::Electrical, "r_new"),
            (DiffKind::Removed, ChangeNature::Electrical, "r_gone"),
            (DiffKind::Changed, ChangeNature::Electrical, "r_value"),
        ]
    );
    assert_eq!(
        of(ChangeSubject::Symbol),
        [(DiffKind::Moved, ChangeNature::Layout, "r_moved")]
    );
    assert_eq!(
        of(ChangeSubject::Placement),
        [(DiffKind::Moved, ChangeNature::Layout, "r_moved")]
    );
    let nets = of(ChangeSubject::Net);
    assert!(
        nets.contains(&(DiffKind::Changed, ChangeNature::Electrical, "b")),
        "{nets:?}"
    );
    assert!(of(ChangeSubject::Bom).len() >= 3);
    // Every part that changed can be looked at on the sheet and on the board.
    let value = report.changes.iter().find(|c| c.name() == "r_value").unwrap();
    let places: Vec<Option<&str>> = value.places.iter().map(|p| p.sheet.as_deref()).collect();
    assert_eq!(places, [Some(""), None]);
    // Nothing is said of the part nobody touched.
    let touched = report.changes.iter().filter(|c| c.subject != ChangeSubject::Bom);
    assert!(touched.into_iter().all(|c| c.name() != "r_same"));
}

#[test]
fn a_picture_marks_what_changed_and_grays_the_rest() {
    let mut s = Session::new();
    for sheet in [Some(""), None] {
        let scene = s.picture(sheet, Look::Overlay);
        let part = |name| items(&scene, PickKind::Instance, name);
        assert!(
            !part("r_same").is_empty() && colors(&part("r_same")).is_empty(),
            "{sheet:?}"
        );
        assert!(colors(&part("r_new")).iter().any(is_green), "{sheet:?}");
        assert!(colors(&part("r_value")).iter().any(is_amber), "{sheet:?}");
        // What is gone is drawn as an outline where it was, what moved in both places.
        let gone = part("r_gone");
        assert!(!gone.is_empty() && colors(&gone).iter().all(is_red), "{sheet:?}");
        let areas = gone
            .iter()
            .filter(|i| matches!(i.shape, Shape::Polygon(_) | Shape::Circle(_)));
        assert!(
            areas
                .into_iter()
                .all(|i| matches!(i.style.fill, Fill::Outline { .. })),
            "{sheet:?}"
        );
        let moved = colors(&part("r_moved"));
        assert!(
            moved.iter().any(is_green) && moved.iter().any(is_red),
            "{sheet:?}: {moved:?}"
        );
        // The arrow between them.
        assert!(scene.layers.iter().any(|l| l.info.name == "Moves"), "{sheet:?}");
    }
    let before = s.picture(Some(""), Look::Before);
    assert!(items(&before, PickKind::Instance, "r_new").is_empty());
    assert!(!items(&before, PickKind::Instance, "r_gone").is_empty());
    let after = s.picture(Some(""), Look::After);
    assert!(items(&after, PickKind::Instance, "r_gone").is_empty());
    assert!(!after.layers.iter().any(|l| l.info.name == "Moves"));
}

#[test]
fn the_picture_and_the_list_follow_an_edit() {
    let mut s = Session::new();
    let has = |scene: &SceneSnapshot| !colors(&items(scene, PickKind::Instance, "r_same")).is_empty();
    assert!(!has(&s.picture(Some(""), Look::Overlay)));
    let op = Operation::SetArgument {
        instance: ObjectPath::parse("Main.r_same"),
        param: "value".to_owned(),
        value_text: "8kΩ".to_owned(),
    };
    s.send(Request::Apply(Apply::new(vec![op])));
    let told = s.settle();
    let is_told = |m: &ServerMessage| matches!(m, ServerMessage::Delta(d) if !d.scenes.is_empty());
    assert!(
        told.iter().any(is_told),
        "whoever looks at the picture gets the new one"
    );
    let view = ViewKey::Diff {
        sides: Sides::of(None, None, None, None),
        sheet: Some(String::new()),
        look: Look::Overlay,
    };
    assert!(has(&s.editor.scene(&view).unwrap()));
    let report = s.compare(diff(None)).unwrap();
    assert!(report.changes.iter().any(|c| c.name() == "r_same"));
}

#[test]
fn two_contexts_are_compared_and_what_is_not_there_is_said() {
    let contexts = "use std::build::*
use ./main::Main
context Default { root: Main() }
context Proto extends Default { override r_same { fitted: false } }
";
    let mut s = Session::with(
        &[
            ("zap.toml", MANIFEST),
            ("src/main.zap", OLD),
            ("src/contexts.zap", contexts),
        ],
        None,
    );
    let between = |from: &str, to: &str| Query::Diff {
        from: None,
        to: None,
        from_context: Some(from.to_owned()),
        to_context: Some(to.to_owned()),
    };
    let report = s.compare(between("Default", "Proto")).unwrap();
    let parts = report.changes.iter().filter(|c| c.subject == ChangeSubject::Part);
    let parts: Vec<(&str, &str)> = parts.map(|c| (c.name(), c.details[0].what.as_str())).collect();
    assert_eq!(parts, [("r_same", "fitted")]);
    assert_eq!(
        s.compare(between("Default", "Nope")),
        Err(codes::NO_CONTEXT.to_owned())
    );
    assert_eq!(s.compare(diff(None)), Err(codes::NO_REPOSITORY.to_owned()));
    let mut s = Session::new();
    assert_eq!(
        s.compare(diff(Some("v9"))),
        Err(codes::UNKNOWN_REVISION.to_owned())
    );
}

#[test]
fn a_session_lists_the_commits_of_the_project() {
    let mut s = Session::new();
    let out = s.send(Request::Query(Query::Revisions { count: None }));
    let [ServerMessage::Answer { answer, .. }] = out.as_slice() else {
        panic!("{out:?}")
    };
    let QueryResult::Revisions(all) = &answer.result else {
        panic!("{answer:?}")
    };
    assert_eq!(all.len(), 1);
    assert_eq!(
        (all[0].date.as_str(), all[0].summary.as_str()),
        ("2026-03-01", "the first board")
    );
}
