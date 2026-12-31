// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Find similar and edit together, asked of the editor server.

use zap_protocol::op::{ObjectPath, Operation};
use zap_protocol::query::{SimilarPart, WrittenBy};
use zap_protocol::{
    Apply, ClientMessage, Hello, Query, QueryResult, Reply, Request, RequestId, Role, ServerMessage,
};
use zap_session::editor::{ClientId, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;

const MAIN: &str = "\
use std::units::*
use std::electrical::*
use std::design::purpose
use std::package::*
use std::passive::{Capacitor, Resistor}

module Filter(c: Capacitance) {
  port a: Net
  port b: Net
  let small = Capacitor(value: c, package: ChipCap(I0402)) { a: a, b: b }
  let large = Capacitor(value: 100nF ± 10%, package: ChipCap(I0603)) { a: a, b: b }
}

module Main() {
  port vin: Net
  port gnd: Net
  let r = Resistor(value: 1kΩ, package: Chip(I0402)) { a: vin, b: gnd }
  let c1 = Capacitor(value: 100nF ± 10%, package: ChipCap(I0402)) { a: vin, b: gnd }
  let c2 = Capacitor(value: 0.1µF ± 10%, package: ChipCap(I0402)) { a: vin, b: gnd }
  let c3 = Capacitor(value: 1µF ± 10%, package: ChipCap(I0402)) { a: vin, b: gnd }
  let c4 = Capacitor(package: ChipCap(I0402)) { a: vin, b: gnd }
  let row: [Capacitor; 3] = Capacitor(value: 100nF ± 10%, package: ChipCap(I0402)) { a: vin, b: gnd }
  let f = Filter(c: 100nF ± 10%) { a: vin, b: gnd }
  purpose(c1, Decoupling(r.a))
  default Capacitor(value: 100nF ± 10%)
}
";

const ADA: ClientId = ClientId(1);

struct Hand {
    editor: Editor,
    next: u64,
}

impl Hand {
    fn new() -> Hand {
        let files = [
            ("zap.toml", "[package]\nname = \"alike\"\n"),
            ("src/main.zap", MAIN),
        ];
        let project = ProjectFiles {
            name: "alike".to_owned(),
            root: "src/main.zap".to_owned(),
            files: files.map(|(p, t)| (p.to_owned(), t.to_owned())).into(),
            std: zap_lang::project::stdlib::embedded(),
            ..ProjectFiles::default()
        };
        let mut hand = Hand {
            editor: Editor::open(project).unwrap(),
            next: 0,
        };
        hand.editor.handle(Input::Connect(ADA, Authority::Owner));
        hand.send(Request::Hello(Hello::new("ada", Role::Writer)));
        hand
    }

    fn send(&mut self, request: Request) -> Vec<ServerMessage> {
        self.next += 1;
        let id = RequestId(self.next);
        let out = self
            .editor
            .handle(Input::Message(ADA, ClientMessage { id, request }));
        let own = out.into_iter().filter_map(|o| match o {
            Output::Send(ADA, message) => Some(message),
            _ => None,
        });
        own.collect()
    }

    fn reply(&mut self, request: Request) -> Reply {
        let replies = self.send(request).into_iter();
        let mut replies = replies.filter_map(|m| match m {
            ServerMessage::Reply { reply, .. } => Some(reply),
            _ => None,
        });
        replies.next().expect("a reply")
    }

    fn similar(&mut self, query: Ask) -> Vec<SimilarPart> {
        let own = |s: &str| s.to_owned();
        let query = Query::Similar {
            like: query.like.map(own),
            same: query.same.map(|s| s.iter().map(|s| own(s)).collect()),
            component: query.component.map(own),
            params: query.params.map(|s| s.iter().map(|s| own(s)).collect()),
            meaning: query.meaning.map(own),
            footprint: query.footprint.map(own),
            prefix: query.prefix.map(own),
            param: Some(own("value")),
        };
        let answers = self.send(Request::Query(query)).into_iter();
        let mut answers = answers.map(|m| match m {
            ServerMessage::Answer { answer, .. } => answer.result,
            other => panic!("{other:?}"),
        });
        match answers.next() {
            Some(QueryResult::Similar(parts)) => parts,
            other => panic!("{other:?}"),
        }
    }

    fn paths(&mut self, query: Ask) -> Vec<String> {
        self.similar(query).into_iter().map(|p| p.path).collect()
    }
}

#[derive(Default)]
struct Ask {
    like: Option<&'static str>,
    same: Option<&'static [&'static str]>,
    component: Option<&'static str>,
    params: Option<&'static [&'static str]>,
    meaning: Option<&'static str>,
    footprint: Option<&'static str>,
    prefix: Option<&'static str>,
}

const SMALL: [&str; 7] = ["c1", "c2", "c4", "f.small", "row[0]", "row[1]", "row[2]"];

#[test]
fn parts_are_found_by_kind_value_footprint_purpose_and_block() {
    let mut hand = Hand::new();
    let all = Ask {
        component: Some("Capacitor"),
        params: Some(&["value=100nF"]),
        footprint: Some("0402"),
        ..Ask::default()
    };
    assert_eq!(hand.paths(all), SMALL);
    let like = |path| Ask {
        like: Some(path),
        ..Ask::default()
    };
    assert_eq!(hand.paths(like("c1")), SMALL);
    assert_eq!(hand.paths(like("c3")), ["c3"]);
    let purpose = Ask {
        meaning: Some("Decoupling"),
        ..Ask::default()
    };
    assert_eq!(hand.paths(purpose), ["c1"]);
    let block = Ask {
        component: Some("Capacitor"),
        prefix: Some("f"),
        ..Ask::default()
    };
    assert_eq!(hand.paths(block), ["f.large", "f.small"]);
    let around = Ask {
        same: Some(&["module"]),
        ..like("f.small")
    };
    assert_eq!(hand.paths(around), ["f.large", "f.small"]);
}

/// "A bulk edit of all 100 nF 0402 capacitors is one transaction; values from a `default` are reported, not
/// overwritten."
#[test]
fn all_that_are_found_change_together_and_the_default_is_reported() {
    let mut hand = Hand::new();
    let found = hand.similar(Ask {
        like: Some("c1"),
        ..Ask::default()
    });
    let by = |path: &str| {
        let part = found.iter().find(|p| p.path == path).unwrap();
        part.written.as_ref().unwrap()
    };
    let line = |path: &str| {
        let at = by(path).location.as_ref().unwrap();
        let start = MAIN[..at.start_byte as usize].rfind('\n').map_or(0, |i| i + 1);
        MAIN[start..].lines().next().unwrap().trim()
    };
    // As it can be typed again: the dialog starts from it.
    assert_eq!(found[0].params["value"], "100nF ± 10%");
    assert_eq!(by("c1").by, WrittenBy::Argument);
    assert_eq!(by("c4").by, WrittenBy::Default);
    assert!(line("c4").starts_with("default Capacitor"), "{}", line("c4"));
    assert_eq!(by("f.small").by, WrittenBy::Argument);
    assert!(line("f.small").starts_with("let f = "), "{}", line("f.small"));

    let text = |hand: &Hand| hand.editor.text("src/main.zap").unwrap();
    let before = text(&hand);
    let op = Operation::SetArguments {
        instances: found.iter().map(|p| ObjectPath::parse(&p.path)).collect(),
        param: "value".to_owned(),
        value_text: "220nF ± 10%".to_owned(),
    };
    let reply = hand.reply(Request::Apply(Apply {
        ops: vec![op],
        dry_run: false,
        base: None,
        propose: false,
        intent: None,
    }));
    let Reply::Done { notes, .. } = reply else {
        panic!("{reply:?}")
    };
    let codes: Vec<&str> = notes.iter().map(|n| n.code.as_str()).collect();
    assert_eq!(codes, ["ops.from_default"], "{notes:?}");
    let after = text(&hand);
    assert_eq!(after.matches("220nF").count(), 4, "{after}");
    assert!(after.contains("default Capacitor(value: 100nF ± 10%)"), "{after}");
    let left = hand.paths(Ask {
        component: Some("Capacitor"),
        params: Some(&["value=100nF"]),
        footprint: Some("0402"),
        ..Ask::default()
    });
    assert_eq!(left, ["c4"]);

    hand.send(Request::Undo);
    assert_eq!(text(&hand), before);
}
