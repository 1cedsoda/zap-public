// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Commands beside a running editor: they are about its session, only one process writes `zap.lock`, and an editor of
//! another protocol is left alone (docs 11, "Versions between processes"; docs 19, @nextfs; docs 20, @lockowner). Also a
//! project from the typed text to the manufacturing data.

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{MANIFEST, Raw, Run, project, serve, until, zap};
use serde_json::Value;
use zap_protocol::{
    Change, EditText, FileChange, Hello, ParticipantKind, Reply, Request, Revision, Role, ServerMessage,
    Shown, Subscription, TextRange, ViewKey,
};

const MAIN: &str = "src/main.zap";

const DIVIDER: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor
use std::package::*

module Main() {
  port vin: Net
  port vout: Net
  port gnd: Net
  let r1 = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: vin, b: vout }
  let r2 = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: vout, b: gnd }
}
";

fn divider(name: &str) -> PathBuf {
    project(name, &[("zap.toml", MANIFEST), (MAIN, DIVIDER)])
}

fn command(dir: &Path, args: &[&str]) -> Run {
    zap(dir, &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>())
}

fn session(dir: &Path) -> Raw {
    let running = zap::server::running(dir).unwrap();
    let hello = Hello {
        kind: ParticipantKind::Cli,
        ..Hello::new("raw", Role::Writer)
    };
    let token = running.token.unwrap();
    Raw::join(&format!("ws://{}/session?token={token}", running.address), hello)
}

fn revision(dir: &Path) -> u64 {
    let answer = command(dir, &["q", "manifest_schema", "--json"]);
    let answer: Value = serde_json::from_str(&answer.out).unwrap();
    answer["revision"].as_u64().unwrap()
}

/// `[..start]insert[end..]` typed into the source.
fn typed(base: u64, start: usize, end: usize, insert: &str) -> Request {
    Request::EditText(EditText {
        live: true,
        ..EditText::new(
            Revision(base),
            vec![FileChange {
                path: MAIN.to_owned(),
                change: Change::Edit {
                    edits: vec![TextRange {
                        start: u32::try_from(start).unwrap(),
                        end: u32::try_from(end).unwrap(),
                        insert: insert.to_owned(),
                    }],
                },
            }],
        )
    })
}

#[test]
fn check_says_the_same_beside_an_editor() {
    let dir = divider("attached-check");
    let wrong = DIVIDER.replace("a: vout, b: gnd", "a: vout, b: gnd, c: gnd");
    for (source, code) in [(DIVIDER, 0), (&*wrong, 1)] {
        fs::write(dir.join(MAIN), source).unwrap();
        let cold = command(&dir, &["check"]);
        assert_eq!(cold.code, code, "{}", cold.err);
        let cold_json = command(&dir, &["check", "--message-format", "json"]);
        let server = serve(&dir);
        assert_eq!(command(&dir, &["check"]), cold);
        assert_eq!(command(&dir, &["check", "--message-format", "json"]), cold_json);
        drop(server);
    }
    let _ = fs::remove_dir_all(dir);
}

/// The editor shows what the router finds, a check only what is pinned: that no one routed the board is said alike.
#[test]
fn check_says_the_same_of_a_board_without_routing() {
    let layout = "board_outline(rect(20mm, 20mm))\nplace(r1, at: (-5mm, 0mm))\nplace(r2, at: (5mm, 0mm))\nroute(all)\n";
    let files = [
        ("zap.toml", MANIFEST),
        (MAIN, DIVIDER),
        ("src/main.pcb.zap", layout),
    ];
    let dir = project("attached-unrouted", &files);
    let cold = command(&dir, &["check"]);
    assert_eq!(cold.err.matches("[pin.missing]").count(), 1, "{}", cold.err);
    let server = serve(&dir);
    let beside = command(&dir, &["check"]);
    assert_eq!(beside.err.matches("[pin.missing]").count(), 1, "{}", beside.err);
    assert!(
        beside.err.contains("nothing of `Main` is routed yet"),
        "{}",
        beside.err
    );
    drop(server);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn the_editor_writes_the_pins_of_the_dependencies() {
    let dir = project(
        "attached-deps",
        &[
            (
                "zap.toml",
                "[package]\n[dependencies]\nshared = { path = \"parts/shared\" }\n",
            ),
            (MAIN, "use shared::a::x\nlet y = x\nmodule Main {}\n"),
            ("parts/shared/zap.toml", "[package]\n"),
            ("parts/shared/src/a.zap", "let x = 1\n"),
        ],
    );
    let _server = serve(&dir);
    let pins = dir.join("zap.lock/packages.toml");
    let update = || {
        let run = command(&dir, &["deps", "update"]);
        assert_eq!(run.code, 0, "{}{}", run.out, run.err);
        until("the session wrote the pins", || pins.is_file().then_some(()));
        fs::read_to_string(&pins).unwrap()
    };
    let first = update();
    assert!(
        first.contains("\"parts/shared\" = { name = \"shared\""),
        "{first}"
    );

    fs::write(dir.join("parts/shared/src/a.zap"), "let x = 2\n").unwrap();
    let says = |code: &str| {
        let run = command(&dir, &["check"]);
        format!("{}{}", run.out, run.err).contains(code)
    };
    until("the editor sees the change", || {
        says("deps.changed").then_some(())
    });
    update();
    until("the session wrote the new pins", || {
        (fs::read_to_string(&pins).unwrap() != first).then_some(())
    });
    until("the editor sees the new pins", || {
        (!says("deps.changed")).then_some(())
    });
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn an_editor_of_another_protocol_is_left_alone() {
    let dir = divider("attached-foreign");
    let cold = command(&dir, &["check"]);
    let _server = serve(&dir);
    let file = zap::server::server_file(&dir).unwrap();
    let mut info: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    info["protocol"] = 1.into();
    info["version"] = "0.0.1".into();
    fs::write(&file, info.to_string()).unwrap();

    let beside = command(&dir, &["check"]);
    assert_eq!((beside.code, &beside.out), (cold.code, &cold.out));
    let note = "note: the running editor is zap 0.0.1 with protocol 1";
    assert!(beside.err.starts_with(note), "{}", beside.err);
    assert!(beside.err.ends_with(&cold.err), "{}", beside.err);
    // The editor still is the one who writes the lock, whatever it speaks.
    let refused = command(&dir, &["lock"]);
    assert_ne!(refused.code, 0);
    assert!(refused.err.contains("zap.lock"), "{}", refused.err);
    assert!(!dir.join("zap.lock").exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn the_editor_writes_the_lock_while_it_runs() {
    let dir = divider("attached-lock");
    let lock = dir.join("zap.lock");
    let read = || -> Option<Vec<String>> {
        let files = ["select/Main.toml", "designators/Main.print.toml"];
        files
            .map(|f| fs::read_to_string(lock.join(f)).ok())
            .into_iter()
            .collect()
    };
    assert_eq!(command(&dir, &["lock"]).code, 0);
    let cold = read().unwrap();
    fs::remove_dir_all(&lock).unwrap();

    let _server = serve(&dir);
    let made = command(&dir, &["lock"]);
    assert_eq!(made.code, 0, "{}", made.err);
    let written = until("the lock", read);
    assert_eq!(written, cold);

    // The next one changes the files there are.
    let at = DIVIDER.find("10kΩ").unwrap();
    let mut raw = session(&dir);
    raw.ask(typed(revision(&dir), at, at + "10".len(), "12"));
    let more = command(&dir, &["lock"]);
    assert_eq!(more.code, 0, "{}", more.err);
    until("another part", || read().filter(|t| t[0].contains("12kΩ")));
    // Every file of the lock is a change of its own.
    until("the lock of before", || {
        let undone = command(&dir, &["command", "edit.undo"]);
        assert_eq!(undone.code, 0, "{}", undone.err);
        read().filter(|t| *t == cold)
    });
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn what_is_made_beside_an_editor_is_made_of_its_session() {
    let dir = divider("attached-build");
    let _server = serve(&dir);
    let mut raw = session(&dir);
    let built = command(&dir, &["build", "--netlist", "-"]);
    assert_eq!(built.code, 0, "{}", built.err);
    // Typing is written once it reads as Zap, or after two seconds: until then the session is ahead of the file.
    let at = DIVIDER.rfind('}').unwrap();
    let base = revision(&dir);
    let reply = raw.ask(typed(base, at, at, "  let r3 = Resistor(\n"));
    assert!(
        matches!(
            &reply,
            ServerMessage::Reply {
                reply: Reply::Done { .. },
                ..
            }
        ),
        "{reply:?}"
    );
    let file = fs::read_to_string(dir.join(MAIN)).unwrap();
    assert!(!file.contains("r3"), "written already: {file}");
    let built = command(&dir, &["build", "--netlist", "-"]);
    assert_eq!(built.code, 1, "{}", built.out);
    assert!(built.err.contains("r3"), "{}", built.err);
    let _ = fs::remove_dir_all(dir);
}

/// The case `ok` of the sensor node from the corpus, as a project.
fn sensor_node(name: &str) -> PathBuf {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let files = zap_test::discover(&corpus).0;
    let file = files.into_iter().find(|f| f.stem() == "sensor_node").unwrap();
    let case = file.cases.into_iter().find(|c| c.name == "ok").unwrap();
    let manifest = "[package]\nname = \"node\"\n";
    let sources: Vec<(String, String)> = case
        .all_files()
        .into_iter()
        .filter(|(path, _)| path.ends_with(".zap"))
        .map(|(path, text)| match path == zap_test::CASE_PATH {
            true => (MAIN.to_owned(), text.to_owned()),
            false => (format!("src/{path}"), text.to_owned()),
        })
        .collect();
    let mut files: Vec<(&str, &str)> = sources.iter().map(|(p, t)| (&**p, &**t)).collect();
    files.push(("zap.toml", manifest));
    project(name, &files)
}

#[test]
fn a_project_goes_from_the_editor_to_the_fab() {
    let dir = sensor_node("attached-04");
    let check = command(&dir, &["check"]);
    assert_eq!(check.code, 0, "{}", check.err);
    // The case states no routes: its board has open nets.
    let export = |to: &str| {
        let run = command(
            &dir,
            &["export", "--with-errors", "--fab", to, "--step", "board.step"],
        );
        assert_eq!(run.code, 0, "{}", run.err);
        let mut files: Vec<(String, Vec<u8>)> = fs::read_dir(dir.join(to))
            .unwrap()
            .map(|e| e.unwrap().path())
            .map(|p| {
                (
                    p.file_name().unwrap().to_string_lossy().into_owned(),
                    fs::read(p).unwrap(),
                )
            })
            .collect();
        files.sort();
        files
    };
    let cold = export("cold");
    assert!(cold.iter().any(|(name, _)| name.ends_with(".gbr")), "no Gerbers");

    let server = serve(&dir);
    let mut raw = session(&dir);
    let views = vec![ViewKey::Board, ViewKey::Schematic { sheet: String::new() }];
    let message = raw.ask(Request::Subscribe(Subscription::all(views)));
    let ServerMessage::Snapshot { snapshot, .. } = message else {
        panic!("{message:?}")
    };
    assert_eq!(snapshot.scenes.len(), 2);
    for scene in &snapshot.scenes {
        assert!(!scene.objects.is_empty(), "nothing is drawn in {:?}", scene.view);
    }
    assert!(export("beside") == cold, "the export beside the editor differs");
    drop(server);
    let _ = fs::remove_dir_all(dir);
}

const BLOCK: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Load() {
  port a: Net
  port b: Net
  let r = Resistor(value: 10kΩ ± 1%) { a: a, b: b }
}
";

#[test]
fn files_of_a_dependency_are_shown_followed_and_never_changed() {
    let base = project(
        "attached-dependency",
        &[
            ("blocks/zap.toml", "[package]\nname = \"blocks\"\n"),
            ("blocks/src/load.zap", BLOCK),
            (
                "board/zap.toml",
                "[package]\nname = \"board\"\n\n[dependencies]\nblocks = { path = \"../blocks\" }\n",
            ),
            (
                "board/src/main.zap",
                "use std::electrical::Net\nuse blocks::load::Load\n\nmodule Main() {\n  port x: Net\n  port y: Net\n  \
                 let load = Load() { a: x, b: y }\n}\n",
            ),
        ],
    );
    let dir = base.join("board");
    let path = "../blocks/src/load.zap";
    let check = command(&dir, &["check"]);
    assert_eq!(check.code, 0, "{}", check.err);
    let server = serve(&dir);
    let mut raw = session(&dir);
    raw.ask(Request::Subscribe(Subscription::all(Vec::new())));
    let opened = raw.ask(Request::Open {
        path: path.to_owned(),
    });
    let ServerMessage::Opened { file, .. } = opened else {
        panic!("{opened:?}")
    };
    assert_eq!(file.text, BLOCK);
    let edit = EditText::new(
        Revision(0),
        vec![FileChange {
            path: path.to_owned(),
            change: Change::Create { text: String::new() },
        }],
    );
    let refused = raw.ask(Request::EditText(edit));
    assert!(
        matches!(
            &refused,
            ServerMessage::Reply {
                reply: Reply::Failed { .. },
                ..
            }
        ),
        "{refused:?}"
    );

    let value = |dir: &Path| {
        let run = command(dir, &["q", "netlist"]);
        assert_eq!(run.code, 0, "{}", run.err);
        run.out
    };
    let before = value(&dir);
    fs::write(base.join("blocks/src/load.zap"), BLOCK.replace("10kΩ", "22kΩ")).unwrap();
    until("the new value", || {
        let run = command(&dir, &["q", "fields", "--prefix", "load.r"]);
        run.out.contains("22k").then_some(())
    });
    let delta = raw.until(|m| match m {
        ServerMessage::Delta(delta) if delta.files.iter().any(|f| f.path == path) => Some(delta),
        _ => None,
    });
    assert_eq!(delta.files.len(), 1);
    // One more file is one more document; without the dependency there is no such name.
    fs::write(base.join("blocks/src/more.zap"), "let k = 1\n").unwrap();
    raw.until(|m| match m {
        ServerMessage::Documents { documents } => {
            let more = documents
                .into_iter()
                .find(|d| d.path == "../blocks/src/more.zap")?;
            let file = more.dependency.expect("it belongs to a dependency");
            assert!(more.read_only);
            assert_eq!(
                (file.name.as_str(), file.path.as_str()),
                ("blocks", "src/more.zap")
            );
            Some(())
        }
        _ => None,
    });
    fs::write(dir.join("zap.toml"), MANIFEST).unwrap();
    let broken = until("the finding", || {
        let run = command(&dir, &["check"]);
        (run.code == 1).then_some(run.err)
    });
    assert!(broken.contains("blocks"), "{broken}");
    assert_eq!(
        fs::read_to_string(base.join("blocks/src/load.zap")).unwrap(),
        BLOCK.replace("10kΩ", "22kΩ")
    );
    assert!(!before.is_empty());
    drop(server);
    let _ = fs::remove_dir_all(base);
}
#[test]
fn typing_never_loses_the_design() {
    let source = "use std::units::*\nuse std::electrical::Net\nuse std::passive::Resistor\n\nmodule Main {\n  \
                  net a\n  net b\n  let r1 = Resistor(value: 10kΩ ± 1%) { a: a, b: b }\n}\n";
    let manifest = "[package]\nname = \"four\"\n";
    let dir = project("attached-typing", &[("zap.toml", manifest), (MAIN, source)]);
    let _server = serve(&dir);
    let mut raw = session(&dir);
    let views = vec![ViewKey::Board, ViewKey::Schematic { sheet: String::new() }];
    raw.ask(Request::Subscribe(Subscription::all(views)));
    let mut at = source.rfind('}').unwrap();
    let mut base = revision(&dir);
    for key in "  let r2 = Resistor(value: 1kΩ ± 1%) { a: a, b: b }\n".chars() {
        let reply = raw.ask(typed(base, at, at, &key.to_string()));
        let ServerMessage::Reply {
            reply: Reply::Done { revision, .. },
            ..
        } = reply
        else {
            panic!("after `{key}`: {reply:?}")
        };
        base = revision.0;
        at += key.len_utf8();
        let query = zap_protocol::Query::Instances { prefix: None };
        let answer = raw.ask(Request::Query(query));
        assert!(
            matches!(answer, ServerMessage::Answer { .. }),
            "after `{key}`: {answer:?}"
        );
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let instances = until("both resistors", || {
        assert!(Instant::now() < deadline, "the design never followed");
        let run = command(&dir, &["q", "instances", "--json"]);
        let answer: Value = serde_json::from_str(&run.out).unwrap();
        let items = answer["result"]["items"].as_array().unwrap().clone();
        items.iter().any(|i| i["path"] == "r2").then_some(items)
    });
    assert!(instances.iter().any(|i| i["path"] == "r1"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn the_language_server_follows_the_context_of_the_editor() {
    let main = "use std::units::*\nuse std::passive::Resistor\nmodule Main() {\n  net a\n  net b\n  \
                let r = Resistor(value: 1kΩ) { a: a, b: b }\n}\n";
    let contexts = "use std::build::*\nuse ./main::Main\ncontext Default { root: Main() }\n\
                    context Series extends Default { quantity: 100 }\n";
    let dir = project(
        "attached-lsp",
        &[
            ("zap.toml", "[package]\n"),
            (MAIN, main),
            ("src/contexts.zap", contexts),
        ],
    );
    let (tell, told) = std::sync::mpsc::channel();
    let follower = zap::lsp::shown::follow(&dir, move |now| drop(tell.send(now))).unwrap();
    let next = || {
        told.recv_timeout(Duration::from_secs(60))
            .expect("news of the editor")
    };
    // It is there before the editor is, and finds the next one too.
    for _ in 0..2 {
        let server = serve(&dir);
        let mut writer = session(&dir);
        writer.ask(Request::Show {
            build: Shown::Context("Series".to_owned()),
        });
        assert_eq!(next(), Shown::Context("Series".to_owned()));
        writer.ask(Request::Show {
            build: Shown::Default,
        });
        assert_eq!(next(), Shown::Default);
        writer.ask(Request::Show {
            build: Shown::Context("Series".to_owned()),
        });
        assert_eq!(next(), Shown::Context("Series".to_owned()));
        drop(writer);
        drop(server);
        assert_eq!(next(), Shown::Default, "the editor is gone");
    }
    drop(follower);
    assert!(told.recv_timeout(Duration::from_secs(60)).is_err(), "it ends");
    let _ = fs::remove_dir_all(dir);
}
