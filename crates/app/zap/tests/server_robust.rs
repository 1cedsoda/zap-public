// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The server against what clients and disks really do: unreadable frames, oversize messages, too many
//! clients, clients that stop reading, dropped connections, several writers and agents at once, and
//! projects that are broken on disk. Nothing here may take the server down.

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::common::MANIFEST;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;
use zap::server::{Host, InProcess, Limits, LoadLimits, SkipReason, load_dir, load_dir_with};
use zap_client::Connection as _;
use zap_protocol::{
    Change, ClientMessage, EditText, FileChange, Hello, Query, Reply, Request, RequestId, Role,
    ServerMessage, Subscription, TextRange,
};
use zap_session::editor::{Editor, ProjectFiles};

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node")
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn host_of(files: Vec<(String, String)>, root: &str, dir: Option<PathBuf>) -> Host {
    let editor = Editor::open(ProjectFiles {
        name: "p".to_owned(),
        root: root.to_owned(),
        files,
        std: zap_lang::project::stdlib::embedded(),
        ..ProjectFiles::default()
    })
    .unwrap();
    Host::start(editor, dir)
}

fn sensor_node() -> Host {
    host_of(load_dir(&example()).unwrap(), "src/main.zap", None)
}

async fn serve(host: &Host, limits: Limits) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = zap::server::ws::router_with(host.handle(), limits);
    tokio::spawn(async move { axum::serve(listener, app).await });
    address
}

async fn connect(address: SocketAddr) -> Result<Ws, tokio_tungstenite::tungstenite::Error> {
    let url = format!("ws://{address}{}", zap::server::ws::SESSION_PATH);
    tokio_tungstenite::connect_async(url.as_str())
        .await
        .map(|(ws, _)| ws)
}

fn text(id: u64, request: Request) -> Message {
    let message = ClientMessage {
        id: RequestId(id),
        request,
    };
    Message::Text(zap_protocol::encode(&message).unwrap().into())
}

fn hello(name: &str) -> Request {
    Request::Hello(Hello::new(name, Role::Writer))
}

/// The next protocol message, `None` when the connection ended or nothing came within 30 s.
async fn next(ws: &mut Ws) -> Option<ServerMessage> {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(30), ws.next())
            .await
            .ok()??;
        match frame.ok()? {
            Message::Text(t) => return zap_protocol::decode_server(t.as_str()).ok(),
            Message::Close(_) => return None,
            _ => {}
        }
    }
}

async fn until(ws: &mut Ws, f: impl Fn(&ServerMessage) -> bool) -> ServerMessage {
    loop {
        let message = next(ws).await.expect("the connection ended");
        if f(&message) {
            return message;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn unreadable_frames_get_faults_and_the_connection_stays() {
    let host = sensor_node();
    let address = serve(&host, Limits::default()).await;
    let mut ws = connect(address).await.unwrap();
    let deep = "[".repeat(100_000);
    let long = "x".repeat(1 << 20);
    let bad: Vec<Message> = vec![
        Message::Text("".into()),
        Message::Text("{".into()),
        Message::Text("null".into()),
        Message::Text("[]".into()),
        Message::Text("{\"id\":1}".into()),
        Message::Text("{\"id\":-1,\"request\":{\"type\":\"undo\"}}".into()),
        Message::Text("{\"id\":1e400,\"request\":{\"type\":\"undo\"}}".into()),
        Message::Text("{\"id\":1,\"request\":{\"type\":\"teleport\"}}".into()),
        Message::Text("{\"id\":1,\"request\":{\"type\":\"hello\",\"protocol\":\"one\"}}".into()),
        Message::Text(deep.into()),
        Message::Text(long.into()),
        Message::Binary(vec![0, 159, 146, 150].into()),
    ];
    let count = bad.len();
    for frame in bad {
        ws.send(frame).await.unwrap();
    }
    for _ in 0..count {
        let message = next(&mut ws).await.expect("a fault for each frame");
        assert!(matches!(message, ServerMessage::Fault { .. }), "{message:?}");
    }
    ws.send(text(7, hello("charlie"))).await.unwrap();
    until(&mut ws, |m| {
        matches!(m, ServerMessage::Welcome { id: RequestId(7), .. })
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_oversize_message_ends_only_its_connection() {
    let host = sensor_node();
    let limits = Limits {
        max_message_bytes: 4096,
        ..Limits::default()
    };
    let address = serve(&host, limits).await;
    let mut big = connect(address).await.unwrap();
    let padding = "y".repeat(8192);
    let _ = big.send(Message::Text(padding.into())).await;
    assert!(
        next(&mut big).await.is_none(),
        "the oversize connection is closed"
    );
    let mut other = connect(address).await.unwrap();
    other.send(text(1, hello("charlie"))).await.unwrap();
    until(&mut other, |m| matches!(m, ServerMessage::Welcome { .. })).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn clients_beyond_the_limit_are_refused_until_one_leaves() {
    let host = sensor_node();
    let limits = Limits {
        max_clients: 1,
        ..Limits::default()
    };
    let address = serve(&host, limits).await;
    let mut first = connect(address).await.unwrap();
    first.send(text(1, hello("a"))).await.unwrap();
    until(&mut first, |m| matches!(m, ServerMessage::Welcome { .. })).await;
    match connect(address).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
            assert_eq!(response.status(), 503);
        }
        other => panic!("a second client was let in: {:?}", other.map(|_| ())),
    }
    first.close(None).await.unwrap();
    drop(first);
    let mut admitted = None;
    for _ in 0..100 {
        if let Ok(ws) = connect(address).await {
            admitted = Some(ws);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut second = admitted.expect("the slot is freed when the first client leaves");
    second.send(text(1, hello("b"))).await.unwrap();
    until(&mut second, |m| matches!(m, ServerMessage::Welcome { .. })).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_stops_reading_is_disconnected_not_buffered() {
    let host = sensor_node();
    let limits = Limits {
        outgoing_queue: 2,
        ..Limits::default()
    };
    let address = serve(&host, limits).await;
    let mut slow = connect(address).await.unwrap();
    slow.send(text(0, hello("slow"))).await.unwrap();
    // Hundreds of whole snapshots (every file, the findings, both scenes) without reading one: the socket
    // buffers fill, then the queue.
    for id in 1..=400 {
        let request = Request::Subscribe(Subscription::all(vec![
            zap_protocol::ViewKey::root_sheet(),
            zap_protocol::ViewKey::Board,
        ]));
        if slow.send(text(id, request)).await.is_err() {
            break;
        }
    }
    let mut closed_as_slow = false;
    loop {
        match tokio::time::timeout(Duration::from_secs(60), slow.next()).await {
            Ok(Some(Ok(Message::Close(Some(frame))))) => {
                closed_as_slow = frame.reason.as_str() == zap::server::ws::SLOW_CLIENT;
                break;
            }
            Ok(Some(Ok(_))) => {}
            _ => break,
        }
    }
    assert!(
        closed_as_slow,
        "the slow client was closed with the reason {}",
        zap::server::ws::SLOW_CLIENT
    );
    // The server still serves others.
    let mut other = connect(address).await.unwrap();
    other.send(text(1, hello("other"))).await.unwrap();
    until(&mut other, |m| matches!(m, ServerMessage::Welcome { .. })).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_connection_leaves_and_the_client_can_come_back() {
    let host = sensor_node();
    let address = serve(&host, Limits::default()).await;
    for round in 0..5 {
        let mut ws = connect(address).await.unwrap();
        ws.send(text(1, hello("charlie"))).await.unwrap();
        let welcome = until(&mut ws, |m| matches!(m, ServerMessage::Welcome { .. })).await;
        let ServerMessage::Welcome { info, .. } = welcome else {
            unreachable!()
        };
        assert!(info.participants.len() <= round + 1);
        // Gone without a close frame, as a crashed browser tab is.
        drop(ws);
    }
    let mut ws = connect(address).await.unwrap();
    ws.send(text(1, hello("charlie"))).await.unwrap();
    // The dropped connections are noticed and leave the session.
    let mut alone = false;
    for _ in 0..50 {
        match next(&mut ws).await {
            Some(ServerMessage::Welcome { info, .. }) if info.participants.len() == 1 => alone = true,
            Some(ServerMessage::Participants { participants }) if participants.len() == 1 => alone = true,
            Some(_) => {}
            None => break,
        }
        if alone {
            break;
        }
    }
    assert!(alone, "the dropped participants left");
}

/// One agent in this process: `edits` comment lines at the top of the root file, each against the last
/// revision it saw, so most are against a stale base. Returns how many the session accepted.
fn agent_edits(host: &Host, name: &str, edits: usize, person: bool) -> usize {
    let mut client: InProcess = host.handle().in_process();
    client
        .send(ClientMessage {
            id: RequestId(0),
            request: Request::Hello(if person {
                Hello::new(name, Role::Writer)
            } else {
                Hello::agent(name)
            }),
        })
        .unwrap();
    let mut revision;
    loop {
        match client.recv_timeout(Duration::from_secs(30)).expect("welcome") {
            ServerMessage::Welcome { info, .. } => {
                revision = info.revision;
                break;
            }
            _ => continue,
        }
    }
    let mut accepted = 0;
    for k in 0..edits {
        let id = RequestId(k as u64 + 1);
        let insert = format!("// edit {name} {k}\n");
        client
            .send(ClientMessage {
                id,
                request: Request::EditText(EditText::new(
                    revision,
                    vec![FileChange {
                        path: "src/main.zap".to_owned(),
                        change: Change::Edit {
                            edits: vec![TextRange {
                                start: 0,
                                end: 0,
                                insert,
                            }],
                        },
                    }],
                )),
            })
            .unwrap();
        loop {
            match client.recv_timeout(Duration::from_secs(60)).expect("a reply") {
                ServerMessage::Reply { id: got, reply } if got == id => {
                    match reply {
                        Reply::Done { revision: r, .. } => {
                            revision = r;
                            accepted += 1;
                        }
                        // Another one wrote the same comment first.
                        Reply::Proposed { .. } => {}
                        Reply::Failed { code, .. } => {
                            assert!(code.starts_with("session.") || code.starts_with("ops."), "{code}");
                        }
                    }
                    break;
                }
                ServerMessage::Delta(delta) => revision = revision.max(delta.revision),
                _ => {}
            }
        }
    }
    if !person {
        assert_eq!(accepted, 0, "agents only propose");
    }
    accepted
}

#[test]
fn concurrent_agents_and_a_person_apply_every_accepted_edit_exactly_once() {
    let host = sensor_node();
    let accepted: usize = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|i| {
                let host = &host;
                scope.spawn(move || agent_edits(host, &format!("agent{i}"), 15, i == 0))
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).sum()
    });
    assert!(accepted > 0);
    let mut reader = host.handle().in_process();
    reader
        .send(ClientMessage {
            id: RequestId(1),
            request: Request::Hello(Hello::new("reader", Role::Viewer)),
        })
        .unwrap();
    reader
        .send(ClientMessage {
            id: RequestId(2),
            request: Request::Subscribe(Subscription {
                files: true,
                ..Subscription::default()
            }),
        })
        .unwrap();
    let text = loop {
        match reader.recv_timeout(Duration::from_secs(60)).expect("a snapshot") {
            ServerMessage::Snapshot { snapshot, .. } => {
                let files = snapshot.files.unwrap();
                break files.into_iter().find(|f| f.path == "src/main.zap").unwrap().text;
            }
            _ => continue,
        }
    };
    let lines = text.lines().filter(|l| l.starts_with("// edit agent")).count();
    assert_eq!(lines, accepted, "every accepted edit is in the file once");
}

#[test]
fn broken_projects_open_and_answer() {
    let cases: Vec<(&str, Vec<(String, String)>)> = vec![
        ("no files", vec![]),
        (
            "missing root",
            vec![("src/other.zap".to_owned(), "component X() { }\n".to_owned())],
        ),
        (
            "garbage root",
            vec![(
                "src/main.zap".to_owned(),
                "\u{0}\u{1}}{{ component \u{7f}".to_owned(),
            )],
        ),
        (
            "bad manifest",
            vec![
                ("zap.toml".to_owned(), "[package\nname = = \n".to_owned()),
                ("src/main.zap".to_owned(), "module Main() { }\n".to_owned()),
            ],
        ),
        (
            "deep nesting",
            vec![(
                "src/main.zap".to_owned(),
                "module Main() { let a = ".to_owned() + &"(".repeat(20_000),
            )],
        ),
    ];
    for (name, mut files) in cases {
        if !files.is_empty() && files.iter().all(|(path, _)| path != "zap.toml") {
            files.push(("zap.toml".to_owned(), MANIFEST.to_owned()));
        }
        let host = host_of(files, "src/main.zap", None);
        let mut client = host.handle().in_process();
        client
            .send(ClientMessage {
                id: RequestId(1),
                request: Request::Hello(Hello::new("p", Role::Writer)),
            })
            .unwrap();
        client
            .send(ClientMessage {
                id: RequestId(2),
                request: Request::Query(Query::Instances { prefix: None }),
            })
            .unwrap();
        let mut answered = false;
        while let Some(message) = client.recv_timeout(Duration::from_secs(30)) {
            if matches!(
                message,
                ServerMessage::Answer { id: RequestId(2), .. }
                    | ServerMessage::Reply { id: RequestId(2), .. }
            ) {
                answered = true;
                break;
            }
        }
        assert!(answered, "{name}: the query was answered");
    }
}

// The file names and the symlink of this test do not exist on Windows.
#[cfg(unix)]
#[test]
fn load_dir_leaves_out_what_it_cannot_take_and_says_so() {
    let dir = scratch("load-dir");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("zap.toml"), MANIFEST).unwrap();
    fs::write(dir.join("src/main.zap"), "module Main() { }\n").unwrap();
    fs::write(dir.join("src/latin1.zap"), [0x63, 0xe9, 0x0a]).unwrap();
    fs::write(dir.join("src/back\\slash.zap"), "component B() { }\n").unwrap();
    fs::write(dir.join("src/huge.zap"), vec![b'/'; 64 * 1024]).unwrap();
    std::os::unix::fs::symlink(&dir, dir.join("src/loop")).unwrap();
    let limits = LoadLimits {
        max_file_bytes: 32 * 1024,
        ..LoadLimits::default()
    };
    let loaded = load_dir_with(&dir, &limits).unwrap();
    let paths: Vec<&str> = loaded.files.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(paths, vec!["src/main.zap", "zap.toml"]);
    let skipped: Vec<(&str, &SkipReason)> = loaded
        .skipped
        .iter()
        .map(|s| (s.path.as_str(), &s.reason))
        .collect();
    assert_eq!(
        skipped,
        vec![
            ("src/back\\slash.zap", &SkipReason::BadName),
            ("src/huge.zap", &SkipReason::TooLarge { bytes: 64 * 1024 }),
            ("src/latin1.zap", &SkipReason::NotUtf8),
        ]
    );
    let few = LoadLimits {
        max_files: 1,
        ..LoadLimits::default()
    };
    let error = load_dir_with(&dir, &few).unwrap_err();
    assert_eq!(error.code(), "server.too_many_files");
    assert!(load_dir_with(&dir.join("absent"), &limits).is_err());
}

const SHARED: &str = "\
use std::electrical::Net

component R(value: Int, size: Int = 1, kind: Int = 0) {
  port a: Net
  port b: Net
}

module Main() {
  net x: Net
  net y: Net

  let r1 = R(value: 1, size: 1, kind: 0) { a: x, b: y }
}
";

/// Somebody at the other end of a WebSocket, who knows the text as of the last delta or snapshot.
struct Seat {
    ws: Ws,
    next: u64,
    revision: zap_protocol::Revision,
    text: String,
}

impl Seat {
    async fn join(address: SocketAddr, hello: Hello) -> Seat {
        let mut ws = connect(address).await.unwrap();
        ws.send(text(1, Request::Hello(hello))).await.unwrap();
        let files = Subscription {
            files: true,
            ..Subscription::default()
        };
        ws.send(text(2, Request::Subscribe(files))).await.unwrap();
        let snapshot = until(&mut ws, |m| matches!(m, ServerMessage::Snapshot { .. })).await;
        let ServerMessage::Snapshot { snapshot, .. } = snapshot else {
            unreachable!()
        };
        let files = snapshot.files.unwrap();
        Seat {
            ws,
            next: 3,
            revision: snapshot.revision,
            text: files.into_iter().find(|f| f.path == "main.zap").unwrap().text,
        }
    }

    /// Sends `request` and follows the deltas up to the reply.
    async fn ask(&mut self, request: Request) -> Reply {
        let id = RequestId(self.next);
        self.next += 1;
        self.ws.send(text(id.0, request)).await.unwrap();
        loop {
            match next(&mut self.ws).await.expect("the connection ended") {
                ServerMessage::Delta(delta) => {
                    for file in &delta.files {
                        if let zap_protocol::FileDelta {
                            change: Change::Edit { edits },
                            ..
                        } = file
                        {
                            self.text = zap_client::text::apply(&self.text, edits).unwrap();
                        }
                    }
                    self.revision = delta.revision;
                }
                ServerMessage::Reply { id: got, reply } if got == id => return reply,
                _ => {}
            }
        }
    }

    /// Sets the number of `param` as this seat sees it, against the revision it saw.
    fn setting(&self, param: &str, value: usize) -> Request {
        let start = self.text.rfind(&format!("{param}: ")).unwrap() + param.len() + 2;
        let digits = self.text[start..]
            .chars()
            .take_while(char::is_ascii_digit)
            .count();
        Request::EditText(EditText::new(
            self.revision,
            vec![FileChange {
                path: "main.zap".to_owned(),
                change: Change::Edit {
                    edits: vec![TextRange {
                        start: start as u32,
                        end: (start + digits) as u32,
                        insert: value.to_string(),
                    }],
                },
            }],
        ))
    }
}

/// Several writers over the wire: nobody waits for anybody, all three edit one statement, and then the two people take
/// their steps back at once.
#[tokio::test(flavor = "multi_thread")]
async fn two_writers_and_an_agent_edit_one_module_and_undo_their_own_over_the_wire() {
    let host = host_of(vec![("main.zap".to_owned(), SHARED.to_owned())], "main.zap", None);
    let address = serve(&host, Limits::default()).await;
    let mut ada = Seat::join(address, Hello::new("ada", Role::Writer)).await;
    let mut bob = Seat::join(address, Hello::new("bob", Role::Writer)).await;
    let mut agent = Seat::join(address, Hello::agent("claude")).await;

    async fn write(seat: &mut Seat, param: &str) {
        for value in 10..18 {
            let request = seat.setting(param, value);
            let reply = seat.ask(request).await;
            assert!(reply.is_done(), "{param} {value}: {reply:?}");
        }
    }
    let proposing = async {
        let request = agent.setting("kind", 7);
        agent.ask(request).await
    };
    let ((), (), proposed) = tokio::join!(write(&mut ada, "value"), write(&mut bob, "size"), proposing);
    let Reply::Proposed { proposal, .. } = proposed else {
        panic!("{proposed:?}");
    };
    assert!(bob.ask(Request::Accept { proposal }).await.is_done());
    assert!(
        bob.text.contains("R(value: 17, size: 17, kind: 7)"),
        "{}",
        bob.text
    );

    // Ada takes all of hers back while bob takes back the agent's change and half of his own.
    async fn undo(seat: &mut Seat, steps: usize) {
        for step in 0..steps {
            let reply = seat.ask(Request::Undo).await;
            assert!(reply.is_done(), "{step}: {reply:?}");
        }
    }
    tokio::join!(undo(&mut ada, 8), undo(&mut bob, 5));
    let more = ada.ask(Request::Undo).await;
    assert!(matches!(more, Reply::Failed { .. }), "{more:?}");
    // A request of each brings the deltas of the other.
    let _ = bob
        .ask(Request::Presence(zap_protocol::Presence::default()))
        .await;
    let left = SHARED.replace("value: 1, size: 1,", "value: 1, size: 13,");
    assert_eq!(ada.text, left);
    assert_eq!(bob.text, left);
}
