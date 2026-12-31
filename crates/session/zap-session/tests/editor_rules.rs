// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The rules over the design run after an edit has been answered: what is shown until then, what a client is told, and
//! that in the end it has the findings of a build from scratch.

use zap_build::{Build, BuildOptions, Checks};
use zap_protocol::{
    Cause, Change, ClientMessage, Delta, EditText, FileChange, Hello, Request, RequestId, Role,
    ServerMessage, Subscription, TextRange,
};
use zap_session::editor::{ClientId, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;

const MANIFEST: &str = "[package]\nname = \"bus\"\n";
const MAIN: &str = "use std::electrical::*

component Dev() { port d: Net is OpenDrain }
module Main() {
  net line
  let a = Dev() { d: line }
  let b = Dev() { d: line }
}
";
const CLIENT: ClientId = ClientId(1);

struct Session {
    editor: Editor,
    next: u64,
}

impl Session {
    fn new() -> Session {
        let files = [("zap.toml", MANIFEST), ("src/main.zap", MAIN)];
        let editor = Editor::open(ProjectFiles {
            name: "bus".to_owned(),
            root: "src/main.zap".to_owned(),
            files: files.map(|(p, t)| (p.to_owned(), t.to_owned())).to_vec(),
            std: zap_lang::project::stdlib::embedded(),
            ..ProjectFiles::default()
        });
        let mut s = Session {
            editor: editor.unwrap(),
            next: 0,
        };
        s.editor.handle(Input::Connect(CLIENT, Authority::Owner));
        s.send(Request::Hello(Hello::new("test", Role::Writer)));
        s
    }

    fn send(&mut self, request: Request) -> Vec<Output> {
        self.next += 1;
        let id = RequestId(self.next);
        self.editor
            .handle(Input::Message(CLIENT, ClientMessage { id, request }))
    }

    /// Whether the snapshot of a new subscription says that rules still run.
    fn subscribe(&mut self) -> bool {
        let out = self.send(Request::Subscribe(Subscription::all(Vec::new())));
        let checking = out.iter().find_map(|o| match o {
            Output::Send(_, ServerMessage::Snapshot { snapshot, .. }) => Some(snapshot.checking),
            _ => None,
        });
        checking.expect("a snapshot")
    }

    fn insert(&mut self, before: &str, insert: &str) -> Vec<Delta> {
        let text = self.editor.text("src/main.zap").unwrap();
        let at = u32::try_from(text.find(before).unwrap()).unwrap();
        let edit = TextRange {
            start: at,
            end: at,
            insert: insert.to_owned(),
        };
        let out = self.send(Request::EditText(EditText {
            base: self.editor.revision(),
            files: vec![FileChange {
                path: "src/main.zap".to_owned(),
                change: Change::Edit { edits: vec![edit] },
            }],
            live: false,
            propose: false,
            dry_run: false,
            intent: None,
        }));
        deltas(out)
    }

    fn erc(&self) -> usize {
        let found = self.editor.findings().iter();
        found.filter(|r| r.code.starts_with("erc.")).count()
    }

    fn assert_settled(&self) {
        let warm = self.editor.build().unwrap();
        let cold = Build::new(warm.files().clone(), warm.root(), BuildOptions::default());
        assert_eq!(self.editor.findings(), cold.analysis(Checks::All).reports);
    }
}

fn deltas(out: Vec<Output>) -> Vec<Delta> {
    let sent = out.into_iter().filter_map(|o| match o {
        Output::Send(_, ServerMessage::Delta(delta)) => Some(delta),
        _ => None,
    });
    sent.collect()
}

#[test]
fn a_client_is_told_when_the_rules_run_and_when_they_are_done() {
    let mut s = Session::new();
    assert!(s.subscribe());
    assert_eq!(s.erc(), 0);
    let told = deltas(s.editor.settle());
    let last = told.last().unwrap();
    assert!(!last.checking);
    assert!(
        told.iter()
            .any(|d| d.cause == Cause::Rules && d.findings.is_some())
    );
    assert!(s.erc() > 0, "nothing pulls the line up");
    s.assert_settled();
    assert!(!s.subscribe());

    // What the rules found before the edit stays until they have run again.
    let shown = s.erc();
    let told = s.insert("  net line", "  net other\n");
    assert!(told.last().unwrap().checking);
    assert_eq!(s.erc(), shown);
    let told = deltas(s.editor.settle());
    assert!(!told.last().unwrap().checking);
    s.assert_settled();
}

#[test]
fn rules_that_ran_over_an_older_text_say_nothing() {
    let mut s = Session::new();
    s.subscribe();
    let late = s.editor.take_rules_job().unwrap();
    assert!(s.editor.take_rules_job().is_none(), "handed out once");
    s.insert("  net line", "  net other\n");
    let before = s.editor.findings().to_vec();
    assert!(deltas(s.editor.handle(Input::Rules(late.run()))).is_empty());
    assert_eq!(s.editor.findings(), before);
    assert!(
        s.editor.take_rules_job().is_some(),
        "the text as it is now is still to be judged"
    );
}
