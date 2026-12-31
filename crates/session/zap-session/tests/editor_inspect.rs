// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `Query::Inspect` of a project: titles of the source before the vocabulary of std.

use zap_lang::project::stdlib::embedded;
use zap_protocol::query::{InspectNode, Inspection, SectionKind};
use zap_protocol::{ClientMessage, Hello, Query, QueryResult, Request, RequestId, Role, ServerMessage};
use zap_session::editor::{ClientId, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;

const MAIN: &str = "\
use std::electrical::Net
use std::i18n::text

component Tap() title text(\"Tap\", zh: \"抽头\") {
  port p: Net title text(\"Input\", zh: \"输入\")
  port q: Net
}

board Main() {
  net sw title text(\"Switch node\", zh: \"开关节点\")
  let t = Tap() { p: sw, q: sw }
}
";
const CLIENT: ClientId = ClientId(1);

fn send(editor: &mut Editor, request: Request) -> Vec<ServerMessage> {
    let id = RequestId(1);
    let outputs = editor.handle(Input::Message(CLIENT, ClientMessage { id, request }));
    let sent = outputs.into_iter().filter_map(|o| match o {
        Output::Send(_, message) => Some(message),
        _ => None,
    });
    sent.collect()
}

fn inspect(editor: &mut Editor, path: &str) -> Inspection {
    let query = Query::Inspect {
        path: path.to_owned(),
        language: Some("zh".to_owned()),
    };
    let answers = send(editor, Request::Query(query));
    match answers.as_slice() {
        [ServerMessage::Answer { answer, .. }] => match &answer.result {
            QueryResult::Inspect(inspection) => (**inspection).clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

fn label<'a>(of: &'a Inspection, kind: SectionKind, name: &str) -> Option<&'a str> {
    let section = of.sections.iter().find(|s| s.kind == kind).expect("section");
    let node: &InspectNode = section.nodes.iter().find(|n| n.name == name).expect("node");
    node.label.as_deref()
}

#[test]
fn a_design_is_named_by_its_titles() {
    let manifest = "[package]\nname = \"p\"\n";
    let files = [("zap.toml", manifest), ("src/main.zap", MAIN)];
    let mut editor = Editor::open(ProjectFiles {
        name: "p".to_owned(),
        root: "src/main.zap".to_owned(),
        files: files
            .into_iter()
            .map(|(path, text)| (path.to_owned(), text.to_owned()))
            .collect(),
        std: embedded(),
        ..ProjectFiles::default()
    })
    .unwrap();
    editor.handle(Input::Connect(CLIENT, Authority::Owner));
    send(&mut editor, Request::Hello(Hello::new("me", Role::Writer)));

    let root = inspect(&mut editor, "");
    assert_eq!(label(&root, SectionKind::Nets, "sw"), Some("开关节点"));
    assert_eq!(label(&root, SectionKind::Content, "t"), Some("抽头"));
    let tap = inspect(&mut editor, "t");
    assert_eq!(tap.label.as_deref(), Some("抽头"));
    assert_eq!(label(&tap, SectionKind::Ports, "p"), Some("输入"));
    assert_eq!(label(&tap, SectionKind::Ports, "q"), None, "nobody named it");
}
