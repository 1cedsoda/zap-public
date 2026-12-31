//! What an editor says to operations that are only tried: what the rules would find on the board that they find not now, with
//! its place, while the design stays as it is.

use zap_base::diag::Report;
use zap_protocol::op::{Area, LayoutStatement, ObjectPath, Operation, Side};
use zap_protocol::{Apply, ClientMessage, Hello, Reply, Request, RequestId, Role, ServerMessage};
use zap_session::editor::{ClientId, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;

const ADA: ClientId = ClientId(1);

const MAIN: &str = "use std::units::*
use std::fab::*
use std::geometry::*
use std::electrical::Net
use std::package::Package

package Block() -> [layout] {
  pad(\"1\", shape: rect(1mm, 1mm), at: (0mm, 0mm))
}
component Chip(package: Package = Custom(Block())) {
  port a: Net
}
board Main() {
  net x
  net y
  let u = Chip() { a: x }
  let v = Chip() { a: y }
}

context Default {
  root: Main()
  target: JlcpcbStandard2L
}
";
const LAYOUT: &str = "board_outline(rect(60mm, 40mm, at: (20mm, 10mm)))
place(u, at: (5mm, 5mm))
place(v, at: (30mm, 5mm))
";

fn open() -> Editor {
    let files = [
        ("zap.toml", "[package]\nname = \"p\"\n"),
        ("src/main.zap", MAIN),
        ("src/main.pcb.zap", LAYOUT),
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
    editor.handle(Input::Message(
        ADA,
        ClientMessage {
            id: RequestId(1),
            request: Request::Hello(Hello::new("ada", Role::Writer)),
        },
    ));
    editor.settle();
    editor
}

fn dry_run(editor: &mut Editor, id: u64, ops: Vec<Operation>) -> Reply {
    let id = RequestId(id);
    let request = Request::Apply(Apply {
        dry_run: true,
        ..Apply::new(ops)
    });
    let mut out = editor.handle(Input::Message(ADA, ClientMessage { id, request }));
    out.extend(editor.settle());
    let mut replies = out.into_iter().filter_map(|o| match o {
        Output::Send(_, ServerMessage::Reply { id: of, reply }) if of == id => Some(reply),
        _ => None,
    });
    let reply = replies.next().expect("a reply");
    assert_eq!(replies.next(), None);
    reply
}

fn findings(reply: Reply) -> Vec<Report> {
    match reply {
        Reply::Done { findings, .. } => findings,
        other => panic!("{other:?}"),
    }
}

fn place_u(x_nm: i64) -> Operation {
    Operation::SetPlacement {
        instance: ObjectPath::parse("Main.u"),
        x_nm,
        y_nm: 5_000_000,
        rot_udeg: 0,
        side: Side::Top,
        locked: false,
    }
}

#[test]
fn a_place_on_another_part_is_told_with_what_it_breaks() {
    let mut editor = open();
    let before = (editor.revision(), editor.text("src/main.pcb.zap"));
    // A harmless move breaks nothing.
    assert_eq!(findings(dry_run(&mut editor, 2, vec![place_u(10_000_000)])), []);
    let found = findings(dry_run(&mut editor, 3, vec![place_u(30_500_000)]));
    let codes: Vec<&str> = found.iter().map(|f| f.code.as_str()).collect();
    assert!(codes.iter().any(|c| c.starts_with("drc.")), "{codes:?}");
    let placed = found.iter().find(|f| f.code.starts_with("drc.")).unwrap();
    for name in ["x", "y", "width", "height"] {
        assert!(placed.args.iter().any(|a| a.name == name), "{placed:?}");
    }
    // Away from it again: what was asked before leaves nothing behind.
    assert_eq!(findings(dry_run(&mut editor, 4, vec![place_u(12_000_000)])), []);
    let after = (editor.revision(), editor.text("src/main.pcb.zap"));
    assert_eq!(before, after);
}

#[test]
fn what_cannot_be_written_is_refused_at_once() {
    let mut editor = open();
    let zone = Operation::SetLayout {
        in_component: Some("Main".to_owned()),
        replace: None,
        statement: LayoutStatement::Zone {
            net: "x".to_owned(),
            side: Side::Top,
            area: Area::Rect {
                width_nm: 10_000_000,
                height_nm: 10_000_000,
                x_nm: 5_000_000,
                y_nm: 5_000_000,
            },
            clearance_nm: None,
        },
    };
    assert_eq!(findings(dry_run(&mut editor, 2, vec![zone])), []);
    let nobody = Operation::SetPlacement {
        instance: ObjectPath::parse("Main.nobody"),
        x_nm: 0,
        y_nm: 0,
        rot_udeg: 0,
        side: Side::Top,
        locked: false,
    };
    let reply = dry_run(&mut editor, 3, vec![nobody]);
    assert!(matches!(reply, Reply::Failed { .. }), "{reply:?}");
}
