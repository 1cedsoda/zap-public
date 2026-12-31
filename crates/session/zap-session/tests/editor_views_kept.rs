// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What the views keep between two builds against views from scratch: random edits of the corpus and of a generated
//! design, and after each one the scenes, what the clients were sent of them and the statements behind the items are
//! those of the same text opened anew.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use zap_build::Build;
use zap_geom::stack::FoldState;
use zap_lang::project::stdlib::embedded;
use zap_protocol::query::ItemSource;
use zap_protocol::scene::{Provenance, SceneDelta, SceneSnapshot, Tool};
use zap_protocol::{
    ClientMessage, Hello, Query, QueryResult, Request, RequestId, Role, ServerMessage, Subscription, ViewKey,
};
use zap_scene::SourceId;
use zap_scene::board::mark_bodies;
use zap_session::editor::views::{colliding, draw, exists};
use zap_session::editor::{ClientId, DiskChange, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;
use zap_test::designs::{Shape, blocks, routed};
use zap_test::{CASE_PATH, discover};

const MANIFEST: &str = "[package]\nname = \"case\"\nversion = \"0.1.0\"\n";
/// Has a 3D view.
const CLIENT: ClientId = ClientId(1);
/// Has none.
const FLAT: ClientId = ClientId(2);

/// SplitMix64: equal seeds give equal edits on every platform.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let z = usize::try_from((z ^ (z >> 31)) >> 1).unwrap_or(0);
        z % n.max(1)
    }
}

/// `text` with one line changed, moved, removed or added.
fn edited(text: &str, random: &mut Random) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    if lines.is_empty() {
        return "// Something.\n".to_owned();
    }
    let digits: Vec<usize> = (0..lines.len())
        .filter(|i| lines[*i].contains(|c: char| c.is_ascii_digit()))
        .collect();
    let at = random.below(lines.len());
    match random.below(6) {
        0..=2 if !digits.is_empty() => {
            let line = &mut lines[digits[random.below(digits.len())]];
            let places: Vec<usize> = line
                .char_indices()
                .filter(|(_, c)| c.is_ascii_digit())
                .map(|(i, _)| i)
                .collect();
            let place = places[random.below(places.len())];
            let digit = ["1", "2", "4", "7", "10"][random.below(5)];
            line.replace_range(place..=place, digit);
        }
        3 => {
            lines.remove(at);
        }
        4 => {
            let line = lines[at].clone();
            lines.insert(at, line);
        }
        _ => lines.insert(at, "// A line more.".to_owned()),
    }
    lines.join("\n") + "\n"
}

struct Session {
    editor: Editor,
    replicas: BTreeMap<ViewKey, SceneSnapshot>,
    flat: BTreeMap<ViewKey, SceneSnapshot>,
    next: u64,
}

impl Session {
    fn open(root: &str, files: &BTreeMap<String, String>) -> Option<Session> {
        let mut files: Vec<(String, String)> = files.clone().into_iter().collect();
        if files.iter().all(|(path, _)| path != "zap.toml") {
            files.push(("zap.toml".to_owned(), MANIFEST.to_owned()));
        }
        let project = ProjectFiles {
            name: "case".to_owned(),
            root: root.to_owned(),
            files,
            std: embedded(),
            ..ProjectFiles::default()
        };
        let mut editor = Editor::open(project).unwrap();
        editor.handle(Input::Connect(CLIENT, Authority::Owner));
        let design = &editor.elaborated()?.design;
        let blocks = design.instances().iter().filter(|(path, instance)| {
            !path.is_root() && !design.component(&instance.def).is_some_and(|def| def.part)
        });
        let sheets = blocks.map(|(path, _)| path.to_string()).take(3);
        let views: Vec<ViewKey> = std::iter::once(String::new())
            .chain(sheets)
            .map(|sheet| ViewKey::Schematic { sheet })
            .chain([ViewKey::Board])
            .collect();
        let mut session = Session {
            editor,
            replicas: BTreeMap::new(),
            flat: BTreeMap::new(),
            next: 0,
        };
        session.send(Request::Hello(Hello::new("test", Role::Writer)));
        session.send(Request::Subscribe(Subscription::all(views.clone())));
        session.send(Request::Solids);
        session.editor.handle(Input::Connect(FLAT, Authority::Owner));
        session.send_as(FLAT, Request::Hello(Hello::new("flat", Role::Viewer)));
        session.send_as(FLAT, Request::Subscribe(Subscription::all(views)));
        session.settle();
        Some(session)
    }

    fn send(&mut self, request: Request) -> Option<QueryResult> {
        self.send_as(CLIENT, request)
    }

    fn send_as(&mut self, client: ClientId, request: Request) -> Option<QueryResult> {
        self.next += 1;
        let id = RequestId(self.next);
        let out = self
            .editor
            .handle(Input::Message(client, ClientMessage { id, request }));
        self.take(&out);
        out.into_iter().find_map(|o| match o {
            Output::Send(_, ServerMessage::Answer { answer, .. }) => Some(answer.result),
            _ => None,
        })
    }

    fn settle(&mut self) {
        let out = self.editor.settle();
        self.take(&out);
    }

    fn take(&mut self, out: &[Output]) {
        for o in out {
            let Output::Send(client, message) = o else {
                continue;
            };
            let replicas = match *client {
                FLAT => &mut self.flat,
                _ => &mut self.replicas,
            };
            match message {
                ServerMessage::Snapshot { snapshot, .. } => {
                    let scenes = snapshot.scenes.iter().map(|s| (**s).clone());
                    *replicas = scenes.map(|s| (s.view.clone(), s)).collect();
                }
                ServerMessage::Solids { solids, .. } => {
                    assert_eq!(*client, CLIENT);
                    for solids in solids {
                        let scene = replicas.get_mut(&solids.view).unwrap();
                        scene.put_solids((**solids).clone());
                    }
                }
                ServerMessage::Delta(delta) => {
                    for scene in &delta.scenes {
                        assert!(*client == CLIENT || scene.flat().as_ref() == Some(scene));
                        replicas.get_mut(&scene.view).unwrap().apply(scene);
                    }
                }
                _ => {}
            }
        }
    }

    /// Compares every view with one from scratch; `false` while the text has no design.
    fn compare(&mut self, of: &str, random: &mut Random) -> bool {
        let Some(build) = self.editor.build().cloned() else {
            return false;
        };
        if !build.elaborated().elaborated {
            return false;
        }
        let views: Vec<ViewKey> = self.replicas.keys().cloned().collect();
        // The editor's own build has the arrangements it was given from the one before.
        let scratch = Build::new(build.files().clone(), build.root(), build.options().clone());
        for view in views {
            let mut cold = draw(&view, Some(&scratch)).unwrap();
            if view == ViewKey::Board && scratch.checks_board() {
                // The editor has these from the background job, like the findings of the rules.
                let scene = Arc::make_mut(&mut cold.scene);
                mark_bodies(&mut scene.bodies, &colliding(&scratch, &FoldState::Flat));
            }
            assert!(
                self.editor.scene(&view).unwrap() == *cold.scene,
                "{of}: {view:?} is another one from scratch"
            );
            assert!(
                self.replicas[&view] == *cold.scene,
                "{of}: {view:?} is another one at the client"
            );
            assert!(
                self.flat[&view] == cold.scene.flat(),
                "{of}: {view:?} is another one at the client without 3D"
            );
            let sheet = view.sheet().unwrap();
            let traced = cold.trace(&build);
            // The instance is gone: its sheet is empty, and no question about it has an answer.
            if !exists(&view, Some(build.elaborated())) {
                continue;
            }
            let sources = self.send(Request::Query(Query::Sources { sheet: sheet.clone() }));
            assert_eq!(
                sources,
                Some(QueryResult::Sources(traced.sources(&build))),
                "{of}"
            );

            let all: BTreeMap<SourceId, Provenance> = traced.all(&build).into_iter().collect();
            let short = |(id, p): (&SourceId, &Provenance)| ItemSource {
                id: id.0,
                path: p.path.clone(),
                src: p.src(),
            };
            let Some(QueryResult::Sources(sources)) = sources else {
                unreachable!()
            };
            assert_eq!(sources, all.iter().map(short).collect::<Vec<_>>(), "{of}");
            let ids: Vec<&SourceId> = all.keys().collect();
            if ids.is_empty() {
                continue;
            }
            let id = *ids[random.below(ids.len())];
            let made = &all[&id];
            let asked = self.send(Request::Query(Query::Provenance {
                sheet: sheet.clone(),
                item: Some(id.0.to_string()),
                name: None,
            }));
            assert_eq!(asked, Some(QueryResult::Provenance(vec![made.clone()])), "{of}");
            let (file, byte) = (made.statement.file.clone(), made.statement.start_byte);
            let lit = Query::MadeBy {
                sheet,
                file: file.clone(),
                byte,
            };
            let lit = self.send(Request::Query(lit));
            assert_eq!(lit, Some(QueryResult::MadeBy(made_by(&all, &file, byte))), "{of}");
        }
        true
    }
}

/// What the innermost statement around a place made, item by item.
fn made_by(all: &BTreeMap<SourceId, Provenance>, file: &str, byte: u32) -> Vec<u64> {
    let size = |p: &Provenance| {
        let around = p
            .statements()
            .filter(|at| at.file == file && at.start_byte <= byte && byte <= at.end_byte);
        around.map(|at| at.end_byte - at.start_byte).min()
    };
    let stated = all.iter().filter(|(_, p)| p.tool != Some(Tool::Outline));
    let sizes: Vec<(u64, u32)> = stated.filter_map(|(id, p)| Some((id.0, size(p)?))).collect();
    let best = sizes.iter().map(|(_, size)| *size).min();
    let of_best = sizes.iter().filter(|(_, size)| Some(*size) == best);
    of_best.map(|(id, _)| *id).collect()
}

/// Edits `files` `steps` times, going back to the start when a text has no design. Returns how many states were compared.
fn edits(root: &str, files: &BTreeMap<String, String>, of: &str, steps: usize) -> usize {
    let Some(mut session) = Session::open(root, files) else {
        return 0;
    };
    let mut random = Random(of.bytes().fold(7, |h, b| h * 31 % 1_000_003 + u64::from(b)));
    let mut now = files.clone();
    let mut compared = usize::from(session.compare(of, &mut random));
    if compared == 0 {
        return 0;
    }
    let names: Vec<String> = files.keys().filter(|p| p.ends_with(".zap")).cloned().collect();
    for step in 0..steps {
        let name = &names[random.below(names.len())];
        let text = edited(&now[name], &mut random);
        let mut change = |session: &mut Session, text: &str| {
            let change = DiskChange {
                path: name.clone(),
                text: Some(text.to_owned()),
            };
            let out = session.editor.handle(Input::Disk(vec![change]));
            session.take(&out);
            session.settle();
            session.compare(&format!("{of}, edit {step} of {name}"), &mut random)
        };
        if change(&mut session, &text) {
            now.insert(name.clone(), text);
            compared += 1;
        } else {
            assert!(
                change(&mut session, &now[name]),
                "{of}: back at a text with a design"
            );
        }
    }
    compared
}

fn corpus(part: usize) -> usize {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let mut compared = 0;
    for (i, file) in discover(&spec).0.into_iter().enumerate() {
        // A test takes a part of the files, so they run beside each other.
        if i % 3 != part {
            continue;
        }
        let stem = file.stem().to_owned();
        for case in file.cases {
            let files = case.all_files().into_iter();
            let files = files.map(|(p, t)| (p.to_owned(), t.to_owned())).collect();
            compared += edits(CASE_PATH, &files, &format!("{stem}.{}", case.name), 3);
        }
    }
    compared
}

#[test]
fn views_of_the_corpus_are_as_from_scratch_0() {
    assert!(corpus(0) > 60);
}

#[test]
fn views_of_the_corpus_are_as_from_scratch_1() {
    assert!(corpus(1) > 60);
}

#[test]
fn views_of_the_corpus_are_as_from_scratch_2() {
    assert!(corpus(2) > 60);
}

#[test]
fn views_of_a_design_of_blocks_are_as_from_scratch() {
    let design = blocks(&Shape {
        blocks: 4,
        files: 2,
        channels: 2,
    });
    let files = design.files.iter().cloned().collect();
    assert!(edits(design.root, &files, "blocks", 25) > 10);
}

/// `g0` and its `lp` are drawn open on the root's sheet.
fn with_open_blocks() -> (&'static str, BTreeMap<String, String>) {
    let design = blocks(&Shape {
        blocks: 4,
        files: 2,
        channels: 2,
    });
    let mut files: BTreeMap<String, String> = design.files.into_iter().collect();
    for (path, text) in [
        (
            "main.sch.zap",
            "place(g0, at: (0mm, 0mm))\nplace(g1, at: (0mm, 60mm))\nexpand(g0)\n",
        ),
        ("group_0.sch.zap", "expand(lp)\nplace(sensor, at: (10mm, 5mm))\n"),
    ] {
        files.insert(path.to_owned(), text.to_owned());
    }
    (design.root, files)
}

#[test]
fn views_with_open_blocks_are_as_from_scratch() {
    let (root, files) = with_open_blocks();
    assert!(edits(root, &files, "open blocks", 25) > 10);
}

/// A sheet is drawn anew for what it shows of the sheets inside it, however deep, and for nothing else of them.
#[test]
fn a_value_inside_an_open_block_is_sent_with_the_sheet_around_it() {
    let (root, files) = with_open_blocks();
    let mut session = Session::open(root, &files).unwrap();
    let views = vec![ViewKey::root_sheet()];
    session.send(Request::Subscribe(Subscription::all(views)));
    session.editor.handle(Input::Disconnect(FLAT));
    for (path, was, is, sent) in [
        (
            "group_0.zap",
            "let c_dec = Capacitor(value: 100nF",
            "let c_dec = Capacitor(value: 220nF",
            true,
        ),
        (
            "parts.zap",
            "r_val: Resistance = 1.6k",
            "r_val: Resistance = 1.62k",
            true,
        ),
        (
            "group_1.zap",
            "let c_dec = Capacitor(value: 100nF",
            "let c_dec = Capacitor(value: 220nF",
            false,
        ),
    ] {
        let text = files[path].replacen(was, is, 1);
        assert_ne!(text, files[path], "{path}");
        let change = DiskChange {
            path: path.to_owned(),
            text: Some(text),
        };
        let out = session.editor.handle(Input::Disk(vec![change]));
        let deltas = out.iter().filter_map(|o| match o {
            Output::Send(_, ServerMessage::Delta(delta)) => Some(delta.scenes.len()),
            _ => None,
        });
        assert_eq!(deltas.sum::<usize>() > 0, sent, "{path}");
    }
}

#[test]
fn a_value_that_no_sheet_shows_sends_no_scene() {
    let design = blocks(&Shape {
        blocks: 4,
        files: 2,
        channels: 2,
    });
    let files = design.files.iter().cloned().collect();
    let mut session = Session::open(design.root, &files).unwrap();
    let views = vec![ViewKey::root_sheet()];
    session.send(Request::Subscribe(Subscription::all(views)));
    session.editor.handle(Input::Disconnect(FLAT));
    let change = DiskChange {
        path: design.edit.0.clone(),
        text: Some(design.edit.1.clone()),
    };
    let out = session.editor.handle(Input::Disk(vec![change]));
    let deltas = out.iter().filter_map(|o| match o {
        Output::Send(_, ServerMessage::Delta(delta)) => Some(&delta.scenes),
        _ => None,
    });
    let scenes: BTreeSet<ViewKey> = deltas.flatten().map(|s| s.view.clone()).collect();
    assert_eq!(scenes, BTreeSet::new());
}

/// A part that moves is a few of the board's thousands of meshes and bodies: the others are not sent again.
#[test]
fn a_moved_part_sends_a_few_meshes() {
    let design = routed(&Shape {
        blocks: 4,
        files: 2,
        channels: 2,
    });
    let files = design.files.iter().cloned().collect();
    let mut session = Session::open(design.root, &files).unwrap();
    session.editor.settle();
    let all = session.editor.scene(&ViewKey::Board).unwrap();
    assert!(all.meshes.len() > 100, "{}", all.meshes.len());
    let path = "main.pcb.zap";
    let moved = files[path].replacen("place(r_sda, at: (15mm", "place(r_sda, at: (15.5mm", 1);
    assert_ne!(moved, files[path]);
    let change = DiskChange {
        path: path.to_owned(),
        text: Some(moved),
    };
    let out = session.editor.handle(Input::Disk(vec![change]));
    let deltas = out.iter().filter_map(|o| match o {
        Output::Send(CLIENT, ServerMessage::Delta(delta)) => Some(&delta.scenes),
        _ => None,
    });
    let board: Vec<_> = deltas.flatten().filter(|s| s.view == ViewKey::Board).collect();
    // The part, and what else comes of it.
    assert_eq!(board.len(), 2);
    let sum = |of: &dyn Fn(&SceneDelta) -> usize| board.iter().map(|delta| of(delta)).sum::<usize>();
    let meshes = sum(&|delta| delta.meshes.len());
    let bodies = sum(&|delta| delta.bodies.iter().map(|s| s.insert.len()).sum());
    let objects = sum(&|delta| delta.objects.iter().map(|s| s.insert.len()).sum());
    assert_eq!(objects, 1);
    assert!(meshes < 10 && bodies < 10, "{meshes} meshes, {bodies} bodies");
}

/// What a pause relies on: the views drawn for nobody are the ones the next client gets, not drawn again.
#[test]
fn views_kept_for_nobody_are_those_the_next_client_gets() {
    let files = [("src/main.zap".to_owned(), "module Main() {}\n".to_owned())];
    let mut session = Session::open("src/main.zap", &files.into()).unwrap();
    session.editor.handle(Input::Disconnect(CLIENT));
    session.editor.handle(Input::Disconnect(FLAT));
    let views = ViewKey::first();
    let kept = session.editor.keep_drawn(&views);
    assert_eq!(
        kept.iter().map(|s| s.flat.view.clone()).collect::<Vec<_>>(),
        views
    );

    session.editor.handle(Input::Connect(CLIENT, Authority::Owner));
    session.send(Request::Hello(Hello::new("next", Role::Writer)));
    let request = Request::Subscribe(Subscription::all(views));
    let message = ClientMessage {
        id: RequestId(99),
        request,
    };
    let out = session.editor.handle(Input::Message(CLIENT, message));
    let sent = out.iter().find_map(|o| match o {
        Output::Send(_, ServerMessage::Snapshot { snapshot, .. }) => Some(&snapshot.scenes),
        _ => None,
    });
    let sent = sent.expect("a snapshot");
    assert_eq!(sent.len(), kept.len());
    assert!(sent.iter().zip(&kept).all(|(a, b)| Arc::ptr_eq(a, &b.flat)));

    let message = ClientMessage {
        id: RequestId(100),
        request: Request::Solids,
    };
    let out = session.editor.handle(Input::Message(CLIENT, message));
    let [Output::Send(CLIENT, ServerMessage::Solids { id, solids })] = out.as_slice() else {
        panic!("{out:?}");
    };
    assert_eq!(*id, RequestId(100));
    assert!(solids.iter().zip(&kept).all(|(a, b)| Arc::ptr_eq(a, &b.solids)));
}
