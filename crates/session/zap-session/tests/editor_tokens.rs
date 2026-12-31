// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What names are, asked of the editor server (`Query::Tokens`) for projects.

use zap_lang::project::stdlib::embedded;
use zap_protocol::{
    Change, ClientMessage, EditText, FileChange, Hello, Query, QueryResult, Reply, Request, RequestId, Role,
    ServerMessage, TextRange,
};
use zap_session::editor::{ClientId, Dependencies, Editor, Input, Output, ProjectFiles, codes};
use zap_session::rights::Authority;

const MAIN: &str =
    "use std::electrical::Net\nuse lib::Tap\nboard Main() {\n  net sw\n  let t = Tap() { p: sw }\n}\n";
const LIB: &str = "use std::electrical::Net\ncomponent Tap() {\n  port p: Net\n}\n";
const CLIENT: ClientId = ClientId(1);

fn editor() -> Editor {
    let main = MAIN.replace("use lib", "use project::lib");
    let files = [
        ("zap.toml", "[package]\nname = \"p\"\n".to_owned()),
        ("src/main.zap", main),
        ("src/lib.zap", LIB.to_owned()),
    ];
    let mut editor = Editor::open(ProjectFiles {
        name: "p".to_owned(),
        root: "src/main.zap".to_owned(),
        files: files.into_iter().map(|(p, t)| (p.to_owned(), t)).collect(),
        std: embedded(),
        dependencies: Dependencies::default(),
        ..ProjectFiles::default()
    })
    .unwrap();
    editor.handle(Input::Connect(CLIENT, Authority::Owner));
    send(&mut editor, Request::Hello(Hello::new("me", Role::Writer)));
    editor
}

fn send(editor: &mut Editor, request: Request) -> Vec<ServerMessage> {
    let message = ClientMessage {
        id: RequestId(1),
        request,
    };
    let outputs = editor.handle(Input::Message(CLIENT, message));
    outputs
        .into_iter()
        .filter_map(|o| match o {
            Output::Send(_, message) => Some(message),
            _ => None,
        })
        .collect()
}

fn ask(editor: &mut Editor, path: &str) -> Vec<ServerMessage> {
    send(
        editor,
        Request::Query(Query::Tokens {
            path: path.to_owned(),
        }),
    )
}

/// The class of every occurrence of `word` in `src/main.zap`.
fn classes(editor: &mut Editor, word: &str) -> Vec<String> {
    let text = editor.text("src/main.zap").unwrap();
    let answers = ask(editor, "src/main.zap");
    let [ServerMessage::Answer { answer, .. }] = answers.as_slice() else {
        panic!("{answers:?}");
    };
    assert_eq!(answer.revision, editor.revision());
    let QueryResult::Tokens(found) = &answer.result else {
        panic!("{answer:?}");
    };
    let tokens = found.tokens.iter();
    tokens
        .filter(|(start, end, _)| &text[*start as usize..*end as usize] == word)
        .map(|(_, _, class)| found.classes[*class as usize].clone())
        .collect()
}

#[test]
fn names_are_classed_across_files_and_after_an_edit() {
    let mut editor = editor();
    assert_eq!(classes(&mut editor, "Tap"), ["component", "component"]);
    assert_eq!(classes(&mut editor, "sw"), ["net", "net"]);
    assert_eq!(classes(&mut editor, "p"), ["port"]);
    // Another file decides what the name is.
    let start = LIB.find("component").unwrap() as u32;
    let edit = EditText {
        base: editor.revision(),
        files: vec![FileChange {
            path: "src/lib.zap".to_owned(),
            change: Change::Edit {
                edits: vec![TextRange {
                    start,
                    end: start + "component".len() as u32,
                    insert: "module".to_owned(),
                }],
            },
        }],
        live: false,
        propose: false,
        dry_run: false,
        intent: None,
    };
    let _ = send(&mut editor, Request::EditText(edit));
    assert_eq!(classes(&mut editor, "Tap"), ["module", "module"]);
}

#[test]
fn other_files_are_refused() {
    let refused = |messages: Vec<ServerMessage>| match messages.as_slice() {
        [
            ServerMessage::Reply {
                reply: Reply::Failed { code, .. },
                ..
            },
        ] => code.clone(),
        other => panic!("{other:?}"),
    };
    let mut next = editor();
    assert_eq!(refused(ask(&mut next, "src/none.zap")), codes::UNKNOWN_PATH);
    assert_eq!(refused(ask(&mut next, "zap.toml")), codes::UNKNOWN_PATH);
}
