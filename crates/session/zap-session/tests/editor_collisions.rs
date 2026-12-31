// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Bodies in each other's way are colored in the editor's board view once the rules have found them, and are plain again
//! once they are apart.

use zap_protocol::scene::{PickKind, SceneSnapshot};
use zap_protocol::{ClientMessage, Hello, Request, RequestId, Role, ServerMessage, Subscription, ViewKey};
use zap_scene::board::ERROR_COLOR;
use zap_session::editor::{ClientId, DiskChange, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;

const ADA: ClientId = ClientId(1);

const MAIN: &str = "use std::units::*
use std::fab::*
use std::geometry::*
use ./pcb::Pcb

module Case() -> [body] {
  body(cuboid(from: (0mm, 0mm, 4mm), to: (10mm, 10mm, 6mm)))
}
module Main() {
  let pcb = Pcb()
  let case = Case()
}

context Default {
  root: Main()
  target: JlcpcbStandard2L
}
";
const PCB: &str = "use std::units::*
use std::electrical::Net
use std::package::Package

package Block() -> [layout, body] {
  pad(\"1\", shape: rect(1mm, 1mm), at: (0mm, 0mm))
  body(cuboid(from: (-1.5mm, -1.5mm, 0mm), to: (1.5mm, 1.5mm, 4mm)))
}
component Chip(package: Package = Custom(Block())) {
  port a: Net
}
board Pcb() {
  net x
  let u = Chip() { a: x }
  let v = Chip() { a: x }
}
";
const LAYOUT: &str = "board_outline(rect(60mm, 40mm, at: (20mm, 10mm)))
place(u, at: (5mm, 5mm))
place(v, at: (30mm, 5mm))
";

struct Window {
    editor: Editor,
    board: SceneSnapshot,
}

impl Window {
    fn open(layout: &str) -> Window {
        Window::of(MAIN, "", layout)
    }

    fn of(main: &str, mech: &str, layout: &str) -> Window {
        let files = [
            ("zap.toml", "[package]\nname = \"p\"\n"),
            ("src/main.zap", main),
            ("src/main.mech.zap", mech),
            ("src/pcb.zap", PCB),
            ("src/pcb.pcb.zap", layout),
        ];
        let mut editor = Editor::open(ProjectFiles {
            name: "p".to_owned(),
            root: "src/main.zap".to_owned(),
            files: files.map(|(p, t)| (p.to_owned(), t.to_owned())).to_vec(),
            std: zap_lang::project::stdlib::embedded(),
            ..ProjectFiles::default()
        })
        .unwrap();
        editor.handle(Input::Connect(ADA, Authority::Owner));
        let mut board = None;
        let requests = [
            Request::Hello(Hello::new("ada", Role::Writer)),
            Request::Solids,
            Request::Subscribe(Subscription::all(vec![ViewKey::Board])),
        ];
        for (i, request) in (1..).zip(requests) {
            let id = RequestId(i);
            for out in editor.handle(Input::Message(ADA, ClientMessage { id, request })) {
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
        Window {
            editor,
            board: board.unwrap(),
        }
    }

    fn take(&mut self, out: Vec<Output>) {
        for out in out {
            if let Output::Send(_, ServerMessage::Delta(delta)) = out {
                for scene in &delta.scenes {
                    self.board.apply(scene);
                }
            }
        }
    }

    fn settle(&mut self) {
        let out = self.editor.settle();
        self.take(out);
    }

    fn place_u(&mut self, at: &str) {
        let path = "src/pcb.pcb.zap";
        let text = self.editor.text(path).unwrap();
        let (head, rest) = text.split_once("place(u, at: (").unwrap();
        let (_, tail) = rest.split_once(')').unwrap();
        let change = DiskChange {
            path: path.to_owned(),
            text: Some(format!("{head}place(u, at: ({at}){tail}")),
        };
        let out = self.editor.handle(Input::Disk(vec![change]));
        self.take(out);
    }

    /// The names of the colored bodies.
    fn red(&self) -> Vec<String> {
        let red = self.board.bodies.iter().filter(|b| b.color == ERROR_COLOR);
        let name = |id| {
            let pick = self.board.picks.iter().find(|(p, _)| *p == id).unwrap();
            assert_eq!(pick.1.kind, PickKind::Instance);
            pick.1.name.clone()
        };
        let mut names: Vec<String> = red.map(|b| name(b.pick.unwrap())).collect();
        names.sort();
        names.dedup();
        names
    }

    fn collisions(&self) -> Vec<Option<String>> {
        let findings = self.editor.findings();
        let found = findings.iter().filter(|f| f.code == "mech.collision");
        found.map(|f| f.path.clone()).collect()
    }
}

#[test]
fn looking_at_the_board_before_the_rules_ran_loses_no_finding() {
    let mut w = Window::open(LAYOUT);
    let hidden = Request::Subscribe(Subscription::all(Vec::new()));
    let id = RequestId(9);
    w.editor
        .handle(Input::Message(ADA, ClientMessage { id, request: hidden }));
    w.settle();
    assert_eq!(w.collisions().len(), 1);
}

#[test]
fn a_device_is_shown_with_its_boards_and_what_collides_in_it() {
    let main = MAIN.replace("module Main() {", "device Main() {");
    let main = main.replace("let pcb = Pcb()", "let pcb = Pcb()\n  let upper = Pcb()");
    let mech = "place(pcb, at: (0mm, 0mm, 0mm))\nplace(upper, at: (0mm, 0mm, 20mm))\n";
    let mut w = Window::of(&main, mech, LAYOUT);
    w.settle();
    let names: Vec<&str> = w.board.picks.iter().map(|(_, p)| p.name.as_str()).collect();
    for name in ["case", "pcb", "pcb.u", "upper", "upper.v"] {
        assert!(names.contains(&name), "{name}: {names:?}");
    }
    assert_eq!(
        w.collisions(),
        [Some("pcb.u".to_owned())],
        "{:#?}",
        w.editor.findings()
    );
    assert_eq!(w.red(), ["case", "pcb.u"]);

    // Both boards are made of one layout, and the case stands in the lower one alone.
    w.place_u("20mm, 5mm");
    w.settle();
    assert_eq!((w.collisions().len(), w.red().len()), (0, 0));
}

#[test]
fn what_collides_is_red_while_the_finding_is_there() {
    // With and without something that is laid out in the background.
    for layout in [LAYOUT.to_owned(), format!("{LAYOUT}route(all)\n")] {
        let mut w = Window::open(&layout);
        // Opening waits for no rule.
        assert_eq!(w.red(), Vec::<String>::new());
        w.settle();
        assert_eq!(w.collisions().len(), 1, "{:#?}", w.editor.findings());
        assert_eq!(w.red(), ["case", "pcb.u"], "{layout}");

        // The colors go with the finding, not before it.
        w.place_u("20mm, 5mm");
        assert_eq!(w.red(), ["case", "pcb.u"], "{layout}");
        w.settle();
        assert_eq!((w.collisions().len(), w.red().len()), (0, 0), "{layout}");
        w.place_u("5mm, 5mm");
        w.settle();
        assert_eq!(w.red(), ["case", "pcb.u"], "{layout}");
    }
}
