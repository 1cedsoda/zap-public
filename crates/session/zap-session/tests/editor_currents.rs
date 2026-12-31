// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What a client is told of the currents in the copper, and that its question does not wait for the copper to be solved.

use zap_protocol::current::{CopperKind, CurrentReport};
use zap_protocol::{
    Answer, Change, ClientMessage, EditText, FileChange, Hello, Query, QueryResult, Request, RequestId, Role,
    ServerMessage, TextRange,
};
use zap_session::editor::{ClientId, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;

const MAIN: &str = "use std::units::*
use std::electrical::*
use std::fab::JlcpcbStandard2L
use std::connector::PinHeader
use std::passive::TestPoint

board Main() {
  net vin is Supply { current: 5A }
  net aux is Supply
  let j = PinHeader(n: 1, i_rated: 10A) { pin: [vin] }
  let k = PinHeader(n: 1, i_rated: 10A) { pin: [aux] }
  let load = TestPoint() { p: vin }
  let more = TestPoint() { p: aux }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
";
const BOARD: &str = "board_outline(rect(50mm, 30mm))
place(j, at: (-20mm, 5mm))
place(load, at: (20mm, 5mm), side: bottom)
place(k, at: (-20mm, -5mm))
place(more, at: (20mm, -5mm))
let t = track([j.pin[0], load.p], width: 3mm, path: [
  via(id: \"a\", at: (0mm, 5mm), drill: 0.3mm, diameter: 0.6mm),
])
";
const CLIENT: ClientId = ClientId(1);

struct Session {
    editor: Editor,
    next: u64,
}

impl Session {
    fn new() -> Session {
        let files = [
            ("zap.toml", "[package]\nname = \"feed\"\n"),
            ("src/main.zap", MAIN),
            ("src/main.pcb.zap", BOARD),
        ];
        let editor = Editor::open(ProjectFiles {
            name: "feed".to_owned(),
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

    /// The answer, and whether it is about the design as it is now.
    fn ask(&mut self, net: Option<&str>, map: Option<bool>) -> (CurrentReport, bool) {
        let net = net.map(str::to_owned);
        let out = self.send(Request::Query(Query::Currents { net, map }));
        let answer = out.into_iter().find_map(|o| match o {
            Output::Send(_, ServerMessage::Answer { answer, .. }) => Some(answer),
            _ => None,
        });
        let Answer { result, current, .. } = *answer.expect("an answer");
        match result {
            QueryResult::Currents(report) => (*report, current),
            other => panic!("{other:?}"),
        }
    }

    fn change(&mut self, path: &str, old: &str, new: &str) {
        let at = self.editor.text(path).unwrap().find(old).unwrap();
        let edit = TextRange {
            start: u32::try_from(at).unwrap(),
            end: u32::try_from(at + old.len()).unwrap(),
            insert: new.to_owned(),
        };
        self.send(Request::EditText(EditText {
            base: self.editor.revision(),
            files: vec![FileChange {
                path: path.to_owned(),
                change: Change::Edit { edits: vec![edit] },
            }],
            live: false,
            propose: false,
            dry_run: false,
            intent: None,
        }));
    }
}

#[test]
fn the_currents_are_told_per_net() {
    let mut s = Session::new();
    s.editor.settle();
    let (report, current) = s.ask(None, None);
    assert!(current);
    assert_eq!(report.allowed_mk, 10_000);
    assert!(report.map.is_empty(), "only who draws it asks for the pieces");
    let of = |name: &str| report.nets.iter().find(|n| n.net == name).unwrap();
    let vin = of("vin");
    assert_eq!(vin.total_ua, Some(5_000_000));
    assert_eq!((vin.loads.len(), vin.loads[0].pin.as_str()), (1, "load.p"));
    let warmest = &vin.conductors[0];
    assert_eq!((warmest.kind, warmest.width_nm), (CopperKind::Via, 300_000));
    assert!(vin.too_warm > 0 && warmest.rise_mk > report.allowed_mk);
    let aux = of("aux");
    assert_eq!(aux.total_ua, None);
    assert_eq!(aux.unstated, ["more.p"]);

    let (one, _) = s.ask(Some("vin"), Some(true));
    assert_eq!(one.nets.len(), 1);
    assert!(!one.map.is_empty() && one.map.iter().all(|p| p.net == "vin"));
}

#[test]
fn until_the_copper_was_solved_again_the_last_answer_stands_and_says_so() {
    let mut s = Session::new();
    let (report, current) = s.ask(None, None);
    assert!(report.nets.is_empty() && !current);
    s.editor.settle();
    let (before, _) = s.ask(None, None);
    s.change("src/main.zap", "5A", "2.5A");
    let (kept, current) = s.ask(None, None);
    assert!(!current);
    assert_eq!(kept, before);
    s.editor.settle();
    let (after, current) = s.ask(Some("vin"), None);
    assert!(current);
    assert_eq!(after.nets[0].total_ua, Some(2_500_000));
}
