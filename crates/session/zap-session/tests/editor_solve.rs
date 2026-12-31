// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! An order from the editor alone: the fab, the offers and what is pinned, each shown before it is taken.

use zap_build::pins::PinWrite;
use zap_lang::project::stdlib::embedded;
use zap_protocol::op::Operation;
use zap_protocol::order::{OrderInfo, Solvable, SolveReport};
use zap_protocol::{
    Apply, ClientMessage, ContextList, Hello, Query, QueryResult, Reply, Request, RequestId, Role,
    ServerMessage,
};
use zap_session::editor::{ClientId, Editor, FetchJob, Input, NotMade, Offers, Output, ProjectFiles};
use zap_session::rights::Authority;

const WRITER: ClientId = ClientId(1);
const VIEWER: ClientId = ClientId(2);
const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::package::*
use std::passive::Resistor

board Main() {
  port a: Net
  port b: Net
  net mid

  let r1 = Resistor(value: 1kΩ ± 1%, package: Chip(I0603)) { a: a, b: mid }
  let r2 = Resistor(value: 2kΩ ± 1%, package: Chip(I0603)) { a: mid, b: b }
}
";

struct Harness {
    editor: Editor,
    next: u64,
}

impl Harness {
    fn new() -> Harness {
        let files = [
            ("zap.toml", "[package]\nname = \"p\"\n"),
            ("src/main.zap", MAIN),
            ("src/main.pcb.zap", "route(all)\n"),
        ];
        let editor = Editor::open(ProjectFiles {
            name: "p".to_owned(),
            root: "src/main.zap".to_owned(),
            files: files.map(|(p, t)| (p.to_owned(), t.to_owned())).to_vec(),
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

    /// Sends it and runs all that follows.
    fn send(&mut self, client: ClientId, request: Request) -> Vec<Output> {
        self.next += 1;
        let id = RequestId(self.next);
        let message = Input::Message(client, ClientMessage { id, request });
        let mut out = self.editor.handle(message);
        out.extend(self.editor.settle());
        out
    }

    fn reply(&mut self, client: ClientId, request: Request) -> Reply {
        replied(client, self.send(client, request))
    }

    fn shown(&mut self, of: Solvable) -> SolveReport {
        let query = Query::Solve {
            of: Some(of),
            fresh: None,
        };
        let out = self.send(VIEWER, Request::Query(query));
        match answer(out) {
            QueryResult::Solve(report) => *report,
            other => panic!("no report: {other:?}"),
        }
    }

    fn contexts(&mut self) -> ContextList {
        match answer(self.send(VIEWER, Request::Query(Query::Contexts))) {
            QueryResult::Contexts(list) => *list,
            other => panic!("no contexts: {other:?}"),
        }
    }

    fn order(&mut self, change: impl FnOnce(&mut OrderInfo)) {
        let now = self.contexts().order;
        let mut to = now.clone();
        change(&mut to);
        let op: Vec<Operation> = now.becomes(&to).unwrap().into_iter().collect();
        assert!(!op.is_empty());
        let reply = self.reply(WRITER, Request::Apply(Apply::new(op)));
        assert!(reply.is_done(), "{reply:?}");
        assert_eq!(self.contexts().order, OrderInfo { staged: true, ..to });
    }
}

fn answer(out: Vec<Output>) -> QueryResult {
    let answer = out.into_iter().find_map(|o| match o {
        Output::Send(_, ServerMessage::Answer { answer, .. }) => Some(answer.result),
        _ => None,
    });
    answer.expect("an answer")
}

fn replied(client: ClientId, out: Vec<Output>) -> Reply {
    let reply = out.into_iter().find_map(|o| match o {
        Output::Send(to, ServerMessage::Reply { reply, .. }) if to == client => Some(reply),
        _ => None,
    });
    reply.expect("a reply")
}

#[test]
fn an_order_is_stated_without_a_context_and_changed_in_it() {
    let mut h = Harness::new();
    assert_eq!(h.contexts().context, None);
    h.order(|to| {
        to.fab = Some("JlcpcbStandard2L".to_owned());
        to.quantity = vec![5];
        to.assembled = true;
    });
    assert_eq!(h.contexts().context.as_deref(), Some("Default"));
    let text = h.editor.text("src/main.zap").unwrap();
    let context = "\ncontext Default {
  root: Main()
  target: JlcpcbStandard2L
  quantity: 5
  stages: [fab(Jlcpcb), smt(Jlcpcb)]
}
";
    assert!(text.ends_with(context), "{text}");

    h.order(|to| to.by_hand = vec!["r2".to_owned()]);
    let text = h.editor.text("src/main.zap").unwrap();
    let stages = "stages: [fab(Jlcpcb), smt(Jlcpcb, parts: all - [r2]), hand(InHouse, parts: [r2])]";
    assert!(text.contains(stages), "{text}");
    assert!(!h.contexts().order.own_stages);
    h.order(|to| to.by_hand.clear());
    h.order(|to| to.fab = Some("JlcpcbStandard4L".to_owned()));
    let text = h.editor.text("src/main.zap").unwrap();
    assert!(!text.contains("JlcpcbStandard2L"), "{text}");
    h.order(|to| {
        to.fab = Some("OshparkStandard".to_owned());
        to.assembled = false;
        to.quantity = vec![3];
    });
    let text = h.editor.text("src/main.zap").unwrap();
    assert!(text.contains("  quantity: 3\n"), "{text}");
    assert_eq!(text.matches("context ").count(), 1, "{text}");
}

#[test]
fn what_is_solved_is_shown_before_it_is_pinned() {
    let mut h = Harness::new();
    let before = h.editor.text("zap.lock/route/Main.toml");
    let shown = h.shown(Solvable::Board);
    assert_eq!(shown.refused, None);
    let route = shown.results.iter().find(|r| r.solver == "route").unwrap();
    assert!(!route.changed.is_empty(), "{shown:?}");
    assert!(route.open.is_empty(), "{shown:?}");
    assert!(
        shown.files.contains(&"zap.lock/route/Main.toml".to_owned()),
        "{shown:?}"
    );
    // Showing it changes nothing.
    assert_eq!(h.editor.text("zap.lock/route/Main.toml"), before);

    let solve = || Request::Solve {
        of: Solvable::Board,
        fresh: false,
    };
    assert!(matches!(h.reply(VIEWER, solve()), Reply::Failed { .. }));
    let shown = h.shown(Solvable::Board);
    let reply = h.reply(WRITER, solve());
    assert!(reply.is_done(), "{reply:?}");
    for file in &shown.files {
        assert!(h.editor.text(file).is_some(), "{file}");
    }
    let again = h.shown(Solvable::Board);
    assert!(again.files.is_empty(), "{again:?}");
    assert!(again.results.iter().all(|r| r.changed.is_empty()), "{again:?}");

    // What nobody chose yet is new.
    let parts = h.shown(Solvable::Parts);
    assert_eq!(
        parts.results[0].changed.len() + parts.results[0].open.len(),
        2,
        "{parts:?}"
    );
    // One step to take back; without having been shown it is solved and pinned at once.
    assert!(h.reply(WRITER, Request::Undo).is_done());
    assert_eq!(h.editor.text("zap.lock/route/Main.toml"), before);
    assert!(h.reply(WRITER, solve()).is_done());
    assert!(h.editor.text("zap.lock/route/Main.toml").is_some());
}

fn fetch(h: &mut Harness, client: ClientId) -> Result<Box<FetchJob>, Reply> {
    let out = h.send(client, Request::FetchOffers);
    let job = out.iter().find_map(|o| match o {
        Output::Fetch(job) => Some(job.clone()),
        _ => None,
    });
    job.ok_or_else(|| replied(client, out))
}

#[test]
fn fetched_offers_become_a_file_of_the_project() {
    let mut h = Harness::new();
    assert!(matches!(fetch(&mut h, VIEWER), Err(Reply::Failed { .. })));
    let job = fetch(&mut h, WRITER).unwrap();
    let out = h.editor.handle(Input::Fetched(
        job.done(Err(NotMade::new("supply.fetch", "no network"))),
    ));
    assert!(matches!(replied(WRITER, out), Reply::Failed { message, .. } if message == "no network"));

    let snapshot = zap_solvers::supply::Snapshot::new("2026-12-01").to_json();
    let offers = Offers {
        file: PinWrite {
            path: "supply/2026-12-01.json".to_owned(),
            text: snapshot.clone(),
        },
        notes: vec!["RC0603: no answer".to_owned()],
    };
    let job = fetch(&mut h, WRITER).unwrap();
    let mut out = h.editor.handle(Input::Fetched(job.done(Ok(offers))));
    out.extend(h.editor.settle());
    let Reply::Done { notes, .. } = replied(WRITER, out) else {
        panic!("refused");
    };
    assert_eq!(notes.len(), 1);
    assert_eq!(
        h.editor.text("supply/2026-12-01.json").as_deref(),
        Some(snapshot.as_str())
    );
}
