// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What a session builds: one context for everybody in it, chosen by who writes.

use std::sync::Arc;

use zap_base::world::MemoryWorld;
use zap_build::release::{NoRelease, Release, Releases};
use zap_lang::project::{ProjectLinks, ProjectWorld, stdlib};
use zap_protocol::context::{ContextList, ModuleInfo};
use zap_protocol::op::{ObjectPath, Operation};
use zap_protocol::{
    Apply, Cause, Change, ClientMessage, DesignatorChoice, DesignatorRole, EditText, FileChange, Hello,
    ModuleName, Query, QueryResult, Reply, Request, RequestId, Role, ServerMessage, Shown, Subscription,
    TextRange, ViewKey,
};
use zap_session::editor::{ClientId, Editor, Input, Output, ProjectFiles, codes};
use zap_session::rights::Authority;

const MANIFEST: &str = "default_context = \"Proto\"\n[package]\nname = \"bar\"\n";
const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor
use ./cell::Cell
use ./spare::Spare

module Main(n: Int = 1) {
  net a
  net b
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let cell: [Cell; n] = Cell() { a: a, b: b }
  when false { let never = Spare() { a: a, b: b } }
}
";
const CELL: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Cell() {
  port a: Net
  port b: Net
  let r = Resistor(value: 2kΩ) { a: a, b: b }
}
";
const CONTEXTS: &str = "use std::build::*
use std::fab::*

use ./main::Main

context Default { root: Main() }
context Proto extends Default { override r { fitted: false } }
context Series extends Default {
  root: Main(n: 3)
  target: JlcpcbStandard2L
}
let both = campaign([Proto, Series])
";

struct Session {
    editor: Editor,
    next: u64,
}

const WRITER: ClientId = ClientId(1);
const VIEWER: ClientId = ClientId(2);

impl Session {
    fn new() -> Session {
        Session::with(CONTEXTS, None)
    }

    fn with(contexts: &str, releases: Option<Arc<dyn Releases>>) -> Session {
        let spare = CELL.replace("Cell", "Spare");
        Session::open(
            &[
                ("zap.toml", MANIFEST),
                ("src/main.zap", MAIN),
                ("src/cell.zap", CELL),
                ("src/spare.zap", &spare),
                ("src/contexts.zap", contexts),
            ],
            releases,
        )
    }

    fn open(files: &[(&str, &str)], releases: Option<Arc<dyn Releases>>) -> Session {
        let project = ProjectFiles {
            name: "bar".to_owned(),
            root: "src/main.zap".to_owned(),
            files: files
                .iter()
                .map(|(p, t)| ((*p).to_owned(), (*t).to_owned()))
                .collect(),
            std: zap_lang::project::stdlib::embedded(),
            releases,
            ..ProjectFiles::default()
        };
        let mut session = Session {
            editor: Editor::open(project).expect("a project"),
            next: 0,
        };
        for (client, role) in [(WRITER, Role::Writer), (VIEWER, Role::Viewer)] {
            session.editor.handle(Input::Connect(client, Authority::Owner));
            session.send(client, Request::Hello(Hello::new(format!("{role:?}"), role)));
            session.send(
                client,
                Request::Subscribe(Subscription::all(vec![ViewKey::root_sheet(), ViewKey::Board])),
            );
        }
        session
    }

    fn send(&mut self, client: ClientId, request: Request) -> Vec<(ClientId, ServerMessage)> {
        self.next += 1;
        let id = RequestId(self.next);
        let is_aside = match &request {
            Request::EditText(edit) => edit.dry_run,
            Request::Query(query) => query.context().is_some(),
            _ => false,
        };
        let mut out = self
            .editor
            .handle(Input::Message(client, ClientMessage { id, request }));
        if is_aside {
            out.extend(self.editor.settle());
        }
        let sent = out.into_iter().filter_map(|o| match o {
            Output::Send(to, message) => Some((to, message)),
            _ => None,
        });
        sent.collect()
    }

    fn show(&mut self, build: Shown) -> Vec<(ClientId, ServerMessage)> {
        self.send(WRITER, Request::Show { build })
    }

    fn ask(&mut self, query: Query) -> QueryResult {
        let out = self.send(VIEWER, Request::Query(query));
        let answer = out.into_iter().find_map(|(_, m)| match m {
            ServerMessage::Answer { answer, .. } => Some(answer.result),
            _ => None,
        });
        answer.expect("an answer")
    }

    fn paths(&mut self) -> Vec<String> {
        match self.ask(Query::Instances { prefix: None }) {
            QueryResult::Instances(all) => all.into_iter().map(|i| i.path).collect(),
            other => panic!("{other:?}"),
        }
    }

    fn bom(&mut self) -> Vec<String> {
        match self.ask(Query::Bom { context: None }) {
            QueryResult::Bom(lines) => lines.into_iter().flat_map(|l| l.references).collect(),
            other => panic!("{other:?}"),
        }
    }
}

fn told(out: &[(ClientId, ServerMessage)], client: ClientId) -> Option<&ContextList> {
    out.iter().find_map(|(to, m)| match m {
        ServerMessage::Contexts { state } if *to == client => Some(&**state),
        _ => None,
    })
}

fn module(file: &str, name: &str) -> ModuleName {
    ModuleName {
        file: file.to_owned(),
        name: name.to_owned(),
    }
}

#[test]
fn everybody_sees_the_context_the_writer_chose() {
    let mut s = Session::new();
    let list = s.editor.contexts().clone();
    assert_eq!(list.contexts, ["Default", "Proto", "Series"]);
    assert_eq!((list.context.as_deref(), list.chosen), (Some("Proto"), false));
    assert_eq!(
        (list.campaigns[0].name.as_str(), list.campaigns[0].contexts.len()),
        ("both", 2)
    );
    let cell = |instances: &[&str]| ModuleInfo {
        module: module("src/cell.zap", "Cell"),
        instances: instances.iter().map(|p| (*p).to_owned()).collect(),
    };
    assert!(list.modules.contains(&cell(&["cell[0]"])), "{:?}", list.modules);
    // `r` is not fitted in `Proto`; the instance is there all the same.
    assert_eq!(s.bom().len(), 1);
    assert_eq!(s.paths(), ["cell[0]", "cell[0].r", "r"]);

    let out = s.show(Shown::Context("Series".to_owned()));
    let news = told(&out, VIEWER).expect("the viewer is told");
    assert_eq!((news.context.as_deref(), news.chosen), (Some("Series"), true));
    assert!(news.modules.contains(&cell(&["cell[0]", "cell[1]", "cell[2]"])));
    let scenes = out.iter().any(|(to, m)| {
        matches!(m, ServerMessage::Delta(d)
            if *to == VIEWER && !d.scenes.is_empty() && matches!(&d.cause, Cause::Build { by } if by == "Writer"))
    });
    assert!(scenes, "{out:?}");
    assert_eq!(s.paths().len(), 7);
    assert_eq!(s.bom().len(), 4);

    let out = s.show(Shown::Default);
    assert_eq!(told(&out, WRITER).map(|l| l.chosen), Some(false));
    assert_eq!(s.paths().len(), 3);
}

#[test]
fn a_module_without_an_occurrence_is_built_on_its_own() {
    let mut s = Session::new();
    let spare = module("src/spare.zap", "Spare");
    let out = s.show(Shown::Module(spare.clone()));
    let news = told(&out, VIEWER).expect("the viewer is told");
    assert_eq!(
        (news.context.as_deref(), news.module.as_ref()),
        (None, Some(&spare))
    );
    assert_eq!(s.paths(), ["r"]);
    s.show(Shown::Context("Proto".to_owned()));
    assert_eq!(s.paths().len(), 3);
}

#[test]
fn the_rules_of_one_context_say_nothing_about_another() {
    let mut s = Session::new();
    let of_the_board = |s: &Session| s.editor.findings().iter().any(|f| f.code.starts_with("drc."));
    s.show(Shown::Context("Series".to_owned()));
    s.editor.settle();
    assert!(of_the_board(&s), "nothing is routed");
    // Neither has a fab target, so no newer rule findings take the place of the old ones.
    for build in [Shown::Default, Shown::Module(module("src/spare.zap", "Spare"))] {
        s.show(Shown::Context("Series".to_owned()));
        s.editor.settle();
        s.show(build);
        assert!(!of_the_board(&s));
    }
}

#[test]
fn a_viewer_and_an_unknown_name_are_refused() {
    let mut s = Session::new();
    let code = |out: Vec<(ClientId, ServerMessage)>| match out.first() {
        Some((
            _,
            ServerMessage::Reply {
                reply: Reply::Failed { code, .. },
                ..
            },
        )) => code.clone(),
        other => panic!("{other:?}"),
    };
    let build = Shown::Context("Series".to_owned());
    assert_eq!(code(s.send(VIEWER, Request::Show { build })), codes::READ_ONLY);
    assert_eq!(code(s.show(Shown::Context("Nope".to_owned()))), codes::NO_CONTEXT);
    let gone = Shown::Module(module("src/cell.zap", "Nope"));
    assert_eq!(code(s.show(gone)), codes::NO_CONTEXT);
    assert_eq!(s.editor.contexts().context.as_deref(), Some("Proto"));
}

#[test]
fn an_operation_in_a_chosen_context_changes_the_text_for_all() {
    let mut s = Session::new();
    s.show(Shown::Context("Series".to_owned()));
    let op = Operation::SetArgument {
        instance: ObjectPath::parse("Main.r"),
        param: "value".to_owned(),
        value_text: "4.7kΩ".to_owned(),
    };
    let out = s.send(WRITER, Request::Apply(Apply::new(vec![op])));
    assert!(
        out.iter()
            .any(|(_, m)| matches!(m, ServerMessage::Reply { reply, .. } if reply.is_done())),
        "{out:?}"
    );
    assert!(s.editor.text("src/main.zap").unwrap().contains("4.7kΩ"));
    assert_eq!(s.editor.contexts().context.as_deref(), Some("Series"));
}

/// A project of which every tag is a release with another resistor.
#[derive(Debug)]
struct Older(Arc<Release>);

impl Releases for Older {
    fn release(&self, _: &str) -> Result<Arc<Release>, NoRelease> {
        Ok(Arc::clone(&self.0))
    }
}

#[test]
fn a_session_compares_with_the_release_of_its_context() {
    let contexts = format!(
        "{CONTEXTS}context Frozen extends Default {{\n  base: release(\"v1\")\n  allow: Frozen\n}}\n"
    );
    let world = MemoryWorld::builder()
        .file("zap.toml", MANIFEST)
        .file("src/main.zap", MAIN.replace("value: 1kΩ", "value: 3kΩ"))
        .file("src/cell.zap", CELL)
        .file("src/spare.zap", CELL.replace("Cell", "Spare"))
        .file("src/contexts.zap", contexts.as_str())
        .build()
        .expect("a world");
    let world = ProjectWorld::new(world, stdlib::embedded());
    let release = Release::new(Arc::new(world), ProjectLinks::default(), "bar".to_owned());
    let mut s = Session::with(&contexts, Some(Arc::new(Older(Arc::new(release)))));
    let changes = |s: &Session| -> Vec<Option<String>> {
        let found = s.editor.findings().iter();
        let of = found.filter(|f| f.code == "change.class");
        of.map(|f| f.path.clone()).collect()
    };
    s.editor.settle();
    assert!(changes(&s).is_empty(), "`Proto` compares with nothing");
    s.show(Shown::Context("Frozen".to_owned()));
    s.editor.settle();
    assert_eq!(changes(&s), [Some("r".to_owned())]);
}

#[test]
fn designators_of_a_module_on_its_own_are_italic() {
    let mut s = Session::new();
    let texts = |out: &[(ClientId, ServerMessage)]| -> Vec<(String, bool)> {
        let scenes = out.iter().filter_map(|(to, m)| match m {
            ServerMessage::Snapshot { snapshot, .. } if *to == VIEWER => Some(&snapshot.scenes),
            _ => None,
        });
        let items = scenes.flatten().flat_map(|scene| scene.to_scene().layers);
        let items = items.flat_map(|(_, layer)| layer.items);
        let texts = items.filter_map(|item| match item.shape {
            zap_scene::Shape::Text(t) => Some((t.text, t.italic)),
            _ => None,
        });
        texts.collect()
    };
    let look = Request::Subscribe(Subscription::all(vec![ViewKey::root_sheet()]));
    let project = texts(&s.send(VIEWER, look.clone()));
    assert!(project.iter().any(|(t, _)| t == "R2"), "{project:?}");
    assert!(project.iter().all(|(_, italic)| !italic), "{project:?}");

    s.show(Shown::Module(module("src/spare.zap", "Spare")));
    let alone = texts(&s.send(VIEWER, look));
    let italic: Vec<&str> = alone
        .iter()
        .filter(|(_, i)| *i)
        .map(|(t, _)| t.as_str())
        .collect();
    assert_eq!(italic, ["R1"], "the designator alone: {alone:?}");
}
const BOARDS: &str = "use std::units::*
use std::geometry::grid
use std::package::*
use std::passive::Resistor

board Main() {
  net a
  net b
  let r = Resistor(value: 1kΩ, package: Chip(I0603)) { a: a, b: b }
}
board Tag() {
  net a
  net b
  let r = Resistor(value: 2kΩ, package: Chip(I0603)) { a: a, b: b }
}
panel Array(of: [module], array: (Int, Int)) {
  let board: {keys(grid(pitch: (1mm, 1mm), n: array)): module} = of[rem(index[0], of.len)]()
}
";
const RUNS: &str = "use std::build::*
use ./main::{Main, Tag, Array}
context Default { root: Main() }
context Other extends Default { root: Tag() }
context Run extends Default {
  root: Array(of: [Main, Tag], array: (2, 2))
  designators: Designators {
    print: scope(of: board),
    assembly: scope(of: panel, policy: prefix_board(\"{board}{copy}-{print}\")),
  }
}
";

fn boards() -> Session {
    Session::open(
        &[
            ("zap.toml", "[package]\nname = \"run\"\n"),
            ("src/main.zap", BOARDS),
            ("src/contexts.zap", RUNS),
        ],
        None,
    )
}

fn choice(role: DesignatorRole, context: Option<&str>, place: Option<&str>) -> DesignatorChoice {
    DesignatorChoice {
        role,
        context: context.map(str::to_owned),
        place: place.map(str::to_owned),
    }
}

/// What the view `view` calls the part at `path`: shown, printed where that is another text, in the assembly files.
fn called(s: &Session, view: &ViewKey, path: &str) -> [Option<String>; 3] {
    let scene = s.editor.scene(view).expect("a scene");
    let o = scene
        .objects
        .into_iter()
        .find(|o| o.path == path)
        .expect("a part");
    [o.designator, o.print_designator, o.assembly_designator]
}

fn some(texts: [&str; 3]) -> [Option<String>; 3] {
    texts.map(|t| (!t.is_empty()).then(|| t.to_owned()))
}

#[test]
fn every_view_shows_the_designators_somebody_chose() {
    let mut s = boards();
    let views = [ViewKey::root_sheet(), ViewKey::Board];
    let findings = |s: &mut Session| match s.ask(Query::Findings {
        severity: None,
        code: None,
        path: None,
        file: None,
        rendered: None,
        context: None,
    }) {
        QueryResult::Findings(list) => format!("{list:?}"),
        other => panic!("{other:?}"),
    };
    let before = findings(&mut s);
    let run = |place| choice(DesignatorRole::Assembly, Some("Run"), place);
    let out = s.send(
        WRITER,
        Request::ShowDesignators {
            designators: run(None),
        },
    );
    for view in &views {
        assert_eq!(called(&s, view, "r"), some(["A1-R1", "R1", ""]), "{view:?}");
    }
    // Everybody is told, with the choice and without a new build.
    let list = told(&out, VIEWER).expect("the choice");
    assert_eq!(list.designators, run(Some("board[(0, 0)]")));
    assert_eq!(list.designator_places, ["board[(0, 0)]", "board[(0, 1)]"]);
    let delta = out.iter().find_map(|(to, m)| match m {
        ServerMessage::Delta(d) if *to == VIEWER => Some(d),
        _ => None,
    });
    let delta = delta.expect("a delta");
    assert!(matches!(&delta.cause, Cause::Designators { by } if by == "Writer"));
    assert_eq!((delta.scenes.len(), &delta.findings), (2, &None));
    assert_eq!(findings(&mut s), before);

    s.send(
        WRITER,
        Request::ShowDesignators {
            designators: run(Some("board[(0, 1)]")),
        },
    );
    assert_eq!(called(&s, &views[1], "r"), some(["A2-R1", "R1", ""]));
    // The choice outlives an edit and a build of the run itself, whose own designators they are then.
    let edit = Operation::SetArgument {
        instance: ObjectPath::parse("Main.r"),
        param: "value".to_owned(),
        value_text: "3kΩ".to_owned(),
    };
    s.send(WRITER, Request::Apply(Apply::new(vec![edit])));
    assert_eq!(called(&s, &views[0], "r"), some(["A2-R1", "R1", ""]));
    s.show(Shown::Context("Run".to_owned()));
    assert_eq!(
        called(&s, &views[1], "board[(1, 1)].r"),
        some(["B2-R1", "R1", "B2-R1"])
    );
    assert_eq!(
        s.editor.contexts().designators,
        choice(DesignatorRole::Assembly, None, None)
    );
    assert!(s.editor.contexts().renumbers);
    let print = Request::ShowDesignators {
        designators: DesignatorChoice::default(),
    };
    s.send(WRITER, print);
    assert_eq!(
        called(&s, &views[1], "board[(1, 1)].r"),
        some(["R1", "", "B2-R1"])
    );
}

#[test]
fn a_module_alone_shows_its_designators_in_a_run() {
    let mut s = boards();
    s.show(Shown::Module(module("src/main.zap", "Tag")));
    let designators = choice(DesignatorRole::Assembly, Some("Run"), Some("board[(1, 1)]"));
    s.send(WRITER, Request::ShowDesignators { designators });
    assert_eq!(called(&s, &ViewKey::Board, "r"), some(["B2-R1", "R1", ""]));
    // The board that is built next is in no copy of that one: the first copy it is itself.
    s.show(Shown::Context("Default".to_owned()));
    assert_eq!(called(&s, &ViewKey::Board, "r"), some(["A1-R1", "R1", ""]));
}

#[test]
fn designators_that_are_not_there_are_refused() {
    let mut s = boards();
    let mut ask = |client, designators| {
        let out = s.send(client, Request::ShowDesignators { designators });
        out.into_iter().find_map(|(_, m)| match m {
            ServerMessage::Reply {
                reply: Reply::Failed { code, .. },
                ..
            } => Some(code),
            _ => None,
        })
    };
    let print = |context, place| choice(DesignatorRole::Print, context, place);
    assert_eq!(ask(VIEWER, print(None, None)).as_deref(), Some(codes::READ_ONLY));
    for context in ["Nope", "Other"] {
        assert_eq!(
            ask(WRITER, print(Some(context), None)).as_deref(),
            Some(codes::NO_CONTEXT)
        );
    }
    let not_there = print(Some("Run"), Some("board[(1, 1)]"));
    assert_eq!(ask(WRITER, not_there).as_deref(), Some(codes::UNKNOWN_PATH));
    assert_eq!(s.editor.contexts().designators, DesignatorChoice::default());
}

#[test]
fn a_question_about_another_context_leaves_what_everybody_sees() {
    let mut s = Session::new();
    let shown = s.editor.contexts().clone();
    let of = |context: &str| Some(context.to_owned());
    let parts = |s: &mut Session, context| match s.ask(Query::Bom { context }) {
        QueryResult::Bom(lines) => lines.iter().flat_map(|l| &l.references).count(),
        other => panic!("{other:?}"),
    };
    // Proto leaves `r` out, Series has three cells.
    assert_eq!(parts(&mut s, None), 1);
    assert_eq!(parts(&mut s, of("Proto")), 1);
    assert_eq!(parts(&mut s, of("Series")), 4);
    let ready = |s: &mut Session, context| match s.ask(Query::Ready { context }) {
        QueryResult::Ready(report) => report.context.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(ready(&mut s, of("Series")), "Series");
    assert_eq!(ready(&mut s, None), "Proto");
    let findings = |context| Query::Findings {
        severity: None,
        code: None,
        path: None,
        file: None,
        rendered: None,
        context,
    };
    assert!(matches!(s.ask(findings(of("Series"))), QueryResult::Findings(_)));
    assert_eq!(*s.editor.contexts(), shown);

    // After an edit it is about the new text.
    let at = CONTEXTS.find("n: 3").unwrap();
    let file = FileChange {
        path: "src/contexts.zap".to_owned(),
        change: Change::Edit {
            edits: vec![TextRange {
                start: u32::try_from(at).unwrap(),
                end: u32::try_from(at + 4).unwrap(),
                insert: "n: 2".to_owned(),
            }],
        },
    };
    let edit = EditText::new(s.editor.revision(), vec![file]);
    s.send(WRITER, Request::EditText(edit));
    assert_eq!(parts(&mut s, of("Series")), 3);

    let out = s.send(VIEWER, Request::Query(findings(of("Nope"))));
    let refused = out.iter().any(|(_, m)| {
        matches!(m, ServerMessage::Reply { reply: Reply::Failed { code, .. }, .. } if code == codes::NO_CONTEXT)
    });
    assert!(refused, "{out:?}");
}

#[test]
fn a_dry_run_of_a_text_says_what_is_new_and_changes_nothing() {
    let mut s = Session::new();
    let before = s.editor.revision();
    let mut dry = |text: &str| {
        let file = FileChange {
            path: "src/main.zap".to_owned(),
            change: Change::Edit {
                edits: vec![TextRange {
                    start: 0,
                    end: u32::try_from(MAIN.len()).unwrap(),
                    insert: text.to_owned(),
                }],
            },
        };
        let edit = EditText {
            dry_run: true,
            ..EditText::new(s.editor.revision(), vec![file])
        };
        let out = s.send(WRITER, Request::EditText(edit));
        assert!(
            !out.iter().any(|(_, m)| matches!(m, ServerMessage::Delta(_))),
            "{out:?}"
        );
        out.into_iter()
            .find_map(|(_, m)| match m {
                ServerMessage::Reply {
                    reply: Reply::Done { findings, .. },
                    ..
                } => Some(findings),
                _ => None,
            })
            .expect("a reply")
    };
    // What the project already has is not told again, wherever it is now.
    assert_eq!(dry(&format!("// A comment.\n{MAIN}")), []);
    let unknown = dry(&MAIN.replace("b: b }\n  let cell", "b: nowhere }\n  let cell"));
    assert!(
        unknown.iter().any(|f| f.message.contains("nowhere")),
        "{unknown:?}"
    );
    assert!(!dry(&MAIN.replace("module Main(", "module Main((")).is_empty());
    assert_eq!(s.editor.revision(), before);
}
