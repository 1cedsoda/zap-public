// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The quote of a session: reading it makes none, a request pins one as a step that can be undone, and who only looks
//! on cannot ask for one.

use zap_lang::project::stdlib::embedded;
use zap_protocol::quote::{QuoteReport, QuoteState};
use zap_protocol::{
    ClientMessage, Hello, Query, QueryResult, Reply, Request, RequestId, Role, ServerMessage,
};
use zap_session::editor::{ClientId, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;

const WRITER: ClientId = ClientId(1);
const VIEWER: ClientId = ClientId(2);
const PIN: &str = "zap.lock/quote/Main.toml";

const MAIN: &str = "use std::units::*
use std::passive::Resistor
use std::production::*

module Main() {
  net a
  net b
  let r1 = Resistor(value: 1kΩ ± 1%) { a: a, b: b }
}
context Default {
  root: Main()
  quantity: 5 | 50
  stages: [fab(Jlcpcb)]
}
";

struct Harness {
    editor: Editor,
    next: u64,
}

impl Harness {
    fn new() -> Harness {
        let manifest = "[package]\nname = \"p\"\n";
        let editor = Editor::open(ProjectFiles {
            name: "p".to_owned(),
            root: "src/main.zap".to_owned(),
            files: vec![
                ("zap.toml".to_owned(), manifest.to_owned()),
                ("src/main.zap".to_owned(), MAIN.to_owned()),
            ],
            std: embedded(),
            ..ProjectFiles::default()
        })
        .unwrap();
        let mut harness = Harness { editor, next: 0 };
        for (client, role) in [(WRITER, Role::Writer), (VIEWER, Role::Viewer)] {
            harness.editor.handle(Input::Connect(client, Authority::Owner));
            harness.send(client, Request::Hello(Hello::new(format!("{client:?}"), role)));
        }
        harness.editor.settle();
        harness
    }

    fn send(&mut self, client: ClientId, request: Request) -> Vec<Output> {
        self.next += 1;
        let id = RequestId(self.next);
        self.editor
            .handle(Input::Message(client, ClientMessage { id, request }))
    }

    fn quote(&mut self, client: ClientId) -> QuoteReport {
        let out = self.send(client, Request::Query(Query::Quote));
        let answer = out.into_iter().find_map(|o| match o {
            Output::Send(_, ServerMessage::Answer { answer, .. }) => Some(answer.result),
            _ => None,
        });
        match answer {
            Some(QueryResult::Quote(report)) => *report,
            other => panic!("no quote: {other:?}"),
        }
    }

    fn ask(&mut self, client: ClientId) -> Reply {
        let out = self.send(client, Request::Quote);
        let reply = out.into_iter().find_map(|o| match o {
            Output::Send(to, ServerMessage::Reply { reply, .. }) if to == client => Some(reply),
            _ => None,
        });
        reply.expect("a reply")
    }
}

#[test]
fn a_quote_is_made_when_somebody_asks() {
    let mut h = Harness::new();
    let read = h.quote(VIEWER);
    assert_eq!(read.state, QuoteState::Provisional);
    assert_eq!(read.quotes.iter().map(|q| q.boards).collect::<Vec<_>>(), [5, 50]);
    assert!(h.editor.text(PIN).is_none());

    assert!(matches!(h.ask(VIEWER), Reply::Failed { .. }));
    assert!(h.editor.text(PIN).is_none());

    assert!(h.ask(WRITER).is_done());
    assert!(h.editor.text(PIN).is_some());
    let pinned = h.quote(VIEWER);
    assert_eq!(
        (pinned.state, &pinned.quotes),
        (QuoteState::Current, &read.quotes)
    );

    h.send(WRITER, Request::Undo);
    assert_eq!(h.quote(VIEWER).state, QuoteState::Provisional);
}
