use zap_protocol::op::{ObjectPath, Operation};
use zap_protocol::{Apply, Query, RequestId};
use zap_session::editor::ProjectFiles;

use super::*;

const CLIENT: ClientId = ClientId(1);

fn ask(id: u64, request: Request) -> Command {
    let id = RequestId(id);
    Command::Input(Input::Message(CLIENT, ClientMessage { id, request }))
}

fn write(id: u64) -> Command {
    let note = Operation::AddNote {
        anchor: ObjectPath::parse("Main"),
        text: id.to_string(),
    };
    ask(id, Request::Apply(Apply::new(vec![note])))
}

fn read(id: u64) -> Command {
    ask(id, Request::Query(Query::Contexts))
}

/// The rules over a design, judged: a result that comes back by itself.
fn result() -> Command {
    let mut editor = Editor::open(ProjectFiles {
        name: "p".to_owned(),
        root: "main.zap".to_owned(),
        files: vec![
            (
                "zap.toml".to_owned(),
                "[package]\nname = \"p\"\nlanguage = \"0.4\"\n".to_owned(),
            ),
            ("main.zap".to_owned(), "module Main() {\n}\n".to_owned()),
        ],
        std: zap_lang::project::stdlib::embedded(),
        ..ProjectFiles::default()
    })
    .unwrap();
    Command::Input(Input::Rules(editor.take_rules_job().unwrap().run()))
}

/// The requests by number and the results as 0, in the order the core takes them.
fn order(waiting: &mut Waiting<'_>) -> Vec<u64> {
    let mut out = Vec::new();
    while let Ok(command) = waiting.take(Duration::ZERO) {
        out.push(match command {
            Command::Input(Input::Message(_, message)) => message.id.0,
            _ => 0,
        });
    }
    out
}

#[test]
fn a_write_overtakes_results_and_nothing_else() {
    let (tx, rx) = mpsc::channel();
    for command in [result(), write(1), read(2), write(3), result(), write(4)] {
        tx.send(command).unwrap();
    }
    assert_eq!(order(&mut Waiting::new(&rx)), [1, 0, 2, 3, 4, 0]);
}

#[test]
fn news_wait_for_the_writes_that_are_here_but_not_for_long() {
    let (tx, rx) = mpsc::channel();
    let mut waiting = Waiting::new(&rx);
    assert!(!waiting.puts_off_news());
    tx.send(read(1)).unwrap();
    tx.send(write(2)).unwrap();
    assert!(!waiting.puts_off_news(), "the question before it wants the news");
    waiting.take(Duration::ZERO).unwrap();
    assert!(waiting.puts_off_news());
    waiting.since = Instant::now().checked_sub(WRITES_FIRST);
    assert!(!waiting.puts_off_news());
    // After the news the next writes go first again.
    assert!(waiting.puts_off_news());
    // A result that waited as long goes before a write.
    let (tx, rx) = mpsc::channel();
    let mut waiting = Waiting::new(&rx);
    waiting.since = Instant::now().checked_sub(WRITES_FIRST);
    tx.send(result()).unwrap();
    tx.send(write(1)).unwrap();
    assert_eq!(order(&mut waiting), [0, 1]);
}
