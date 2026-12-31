// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The placement an editor pins by itself once a design has settled (docs 20, "Run classes"): one step per settled
//! design, none while somebody types, and nothing that a build of the files on disk would not find.

use zap_build::modules::Runtime;
use zap_lang::project::stdlib::embedded;
use zap_protocol::{
    Change, ClientMessage, EditText, FileChange, Hello, Request, RequestId, Role, ServerMessage, TextRange,
};
use zap_session::editor::{ClientId, Dependencies, Editor, FileWrite, Input, Output, ProjectFiles};
use zap_session::rights::Authority;
use zap_solvers::solver::PinFile;

const CLIENT: ClientId = ClientId(1);
const LAYOUT: &str = "src/main.pcb.zap";
const PLACE: &str = "zap.lock/place/Main.toml";
const NUMBERS: &str = "zap.lock/designators/Main.print.toml";

const MAIN: &str = "use std::units::*
use std::passive::Resistor

board Main() {
  net a
  net b
  net c
  let r1 = Resistor(value: 1kΩ ± 1%) { a: a, b: b }
  let r2 = Resistor(value: 1kΩ ± 1%) { a: b, b: c }
  let r3 = Resistor(value: 1kΩ ± 1%) { a: c, b: a }
}
";

fn editor(layout: Option<&str>) -> Editor {
    let mut files = vec![
        ("zap.toml".to_owned(), "[package]\nname = \"p\"\n".to_owned()),
        ("src/main.zap".to_owned(), MAIN.to_owned()),
    ];
    files.extend(layout.map(|text| (LAYOUT.to_owned(), text.to_owned())));
    let mut editor = Editor::open(ProjectFiles {
        date: Default::default(),
        name: "p".to_owned(),
        root: "src/main.zap".to_owned(),
        files,
        std: embedded(),
        dependencies: Dependencies::default(),
        modules: Vec::new(),
        code: Runtime::default(),
        releases: None,
        models: None,
        libraries: None,
    })
    .unwrap();
    editor.handle(Input::Connect(CLIENT, Authority::Owner));
    send(&mut editor, Request::Hello(Hello::new("me", Role::Writer)));
    editor
}

fn send(editor: &mut Editor, request: Request) -> Vec<Output> {
    let message = ClientMessage {
        id: RequestId(1),
        request,
    };
    editor.handle(Input::Message(CLIENT, message))
}

/// Replaces `from` in the layout as somebody typing does.
fn typed(editor: &mut Editor, from: &str, to: &str) -> Vec<Output> {
    let text = editor.text(LAYOUT).unwrap();
    let start = text.find(from).unwrap() as u32;
    let edit = EditText {
        base: editor.revision(),
        files: vec![FileChange {
            path: LAYOUT.to_owned(),
            change: Change::Edit {
                edits: vec![TextRange {
                    start,
                    end: start + from.len() as u32,
                    insert: to.to_owned(),
                }],
            },
        }],
        live: true,
        propose: false,
        dry_run: false,
        intent: None,
    };
    let out = send(editor, Request::EditText(edit));
    let done = out
        .iter()
        .any(|o| matches!(o, Output::Send(_, ServerMessage::Reply { reply, .. }) if reply.is_done()));
    assert!(done, "{out:?}");
    out
}

fn pins(out: &[Output]) -> Vec<&FileWrite> {
    out.iter()
        .filter_map(|o| match o {
            Output::Write(writes) => Some(writes),
            _ => None,
        })
        .flatten()
        .filter(|w| w.path.starts_with("zap.lock"))
        .collect()
}

fn items(write: &FileWrite) -> Vec<String> {
    let file = PinFile::from_text(write.text.as_ref().unwrap()).unwrap();
    let items = &file.claims()[0].items;
    items
        .iter()
        .map(|(name, value)| format!("{name} {value}"))
        .collect()
}

#[test]
fn a_settled_design_pins_its_placement_once() {
    let layout = "place(r1, at: (-12mm, 0mm))\nnear(r2, r1.b, max: 6mm)\n";
    let mut editor = editor(Some(layout));
    let first = editor.settle();
    let [numbers, write] = pins(&first)[..] else {
        panic!("{first:?}")
    };
    // The rest of the parts lies beside the others, which is as much a choice.
    assert_eq!((&*numbers.path, &*write.path), (NUMBERS, PLACE));
    assert_eq!(items(numbers).len(), 3);
    assert_eq!(items(write).len(), 2);
    assert_eq!(editor.text(PLACE), write.text);
    assert!(pins(&editor.settle()).is_empty());
}

#[test]
fn an_edit_moves_the_pins_it_is_about() {
    let layout = "place(r1, at: (-12mm, 0mm))\nnear(r2, r1.b, max: 6mm)\nnear(r3, r1.a, max: 6mm)\n";
    let mut editor = editor(Some(layout));
    let first = editor.settle();
    let before = items(pins(&first)[1]);
    let out = typed(
        &mut editor,
        "near(r3, r1.a, max: 6mm)",
        "near(r3, r1.a, max: 3mm)",
    );
    assert!(pins(&out).is_empty(), "nothing before it has settled");
    let next = editor.settle();
    let [write] = pins(&next)[..] else {
        panic!("{next:?}")
    };
    let after = items(write);
    assert_eq!(before[0], after[0], "r2 stays");
    assert_ne!(before[1], after[1]);
    assert!(pins(&editor.settle()).is_empty());
}

#[test]
fn a_schematic_alone_gets_no_pins() {
    let mut editor = editor(None);
    assert!(pins(&editor.settle()).is_empty());
    assert_eq!(editor.text(PLACE), None);
    assert_eq!(editor.text(NUMBERS), None);
}

#[test]
fn a_part_that_comes_later_leaves_the_numbers_of_the_others() {
    let mut editor = editor(Some("place(r1, at: (-12mm, 0mm))\n"));
    editor.settle();
    let add = |editor: &mut Editor, text: &str| {
        let main = "src/main.zap";
        let at = editor.text(main).unwrap().find("  let r1").unwrap() as u32;
        let edit = TextRange {
            start: at,
            end: at,
            insert: text.to_owned(),
        };
        let change = FileChange {
            path: main.to_owned(),
            change: Change::Edit { edits: vec![edit] },
        };
        let request = EditText {
            base: editor.revision(),
            files: vec![change],
            live: true,
            propose: false,
            dry_run: false,
            intent: None,
        };
        send(editor, Request::EditText(request));
        editor.settle()
    };
    let out = add(
        &mut editor,
        "  let r_a = Resistor(value: 1kΩ ± 1%) { a: a, b: b }\n",
    );
    let numbers = pins(&out).into_iter().find(|w| w.path == NUMBERS).unwrap();
    let items = items(numbers);
    assert!(
        items
            .iter()
            .any(|i| i.starts_with("r_a ") && i.contains("\"R4\"")),
        "{items:?}"
    );
    assert!(
        items.iter().any(|i| i.starts_with("r1 ") && i.contains("\"R1\"")),
        "{items:?}"
    );
}
