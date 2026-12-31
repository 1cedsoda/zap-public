// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The editor server end to end: clients in process, and two clients over a real WebSocket on localhost
//! editing the example `sensor-node` with the files on disk.

use std::fs;
use std::time::Duration;

use crate::common::{MANIFEST, copy_example};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;
use zap::server::{Host, drain, load_dir, ws};
use zap_client::{Client, Event};
use zap_protocol::{
    Cause, Change, ClientMessage, Delta, EditText, FileChange, Hello, Reply, Request, RequestId, Role,
    ServerMessage, Subscription, TextRange, ViewKey,
};
use zap_session::editor::{Editor, ProjectFiles};

/// Only ends a test that hangs; a loaded machine takes long for the first build.
const WAIT: Duration = Duration::from_secs(120);

const DIVIDER: &str = "\
use std::units::*
use std::electrical::Net
use std::iface::Power
use std::passive::Resistor

module Main() {
  port supply: Power { voltage: 5V ± 5% }
  port vout: Net

  let r_top = Resistor(value: 10kΩ ± 1%) { a: supply.vcc, b: vout }
  let r_bottom = Resistor(value: 10kΩ ± 1%) { a: vout, b: supply.gnd }
}
";

fn divider() -> Editor {
    Editor::open(ProjectFiles {
        name: "divider".to_owned(),
        root: "src/main.zap".to_owned(),
        files: vec![
            ("src/main.zap".to_owned(), DIVIDER.to_owned()),
            ("zap.toml".to_owned(), MANIFEST.to_owned()),
        ],
        std: zap_lang::project::stdlib::embedded(),
        ..ProjectFiles::default()
    })
    .unwrap()
}

fn has_reply(events: &[Event]) -> bool {
    events.iter().any(|e| matches!(e, Event::Replied { .. }))
}

fn reply_of(events: &[Event]) -> Reply {
    events
        .iter()
        .find_map(|e| match e {
            Event::Replied { reply, .. } => Some(reply.clone()),
            _ => None,
        })
        .expect("a reply")
}

fn join(host: &Host, name: &str, role: Role) -> Client<zap::server::InProcess> {
    let mut client = Client::new(host.handle().in_process());
    client.hello(Hello::new(name, role)).unwrap();
    drain(&mut client, WAIT, |e| {
        e.iter().any(|e| matches!(e, Event::Joined(_)))
    });
    client
        .subscribe(Subscription::all(vec![ViewKey::root_sheet(), ViewKey::Board]))
        .unwrap();
    drain(&mut client, WAIT, |e| {
        e.iter().any(|e| matches!(e, Event::Synced(_)))
    });
    assert_eq!(client.replica().scenes.len(), 2);
    client
}

#[test]
fn in_process_clients_edit_and_watch() {
    let host = Host::start(divider(), None);
    let mut writer = join(&host, "charlie", Role::Writer);
    let mut viewer = join(&host, "watcher", Role::Viewer);
    assert_eq!(viewer.info().unwrap().you.role, Role::Viewer);

    // A text change: the viewer's replica follows, findings and scenes included.
    let text = writer.replica().text("src/main.zap").unwrap().to_owned();
    let start = u32::try_from(text.find("10kΩ").unwrap()).unwrap();
    writer
        .edit_text(vec![FileChange {
            path: "src/main.zap".to_owned(),
            change: Change::Edit {
                edits: vec![TextRange {
                    start,
                    end: start + u32::try_from("10kΩ".len()).unwrap(),
                    insert: "22kΩ".to_owned(),
                }],
            },
        }])
        .unwrap();
    assert!(reply_of(&drain(&mut writer, WAIT, has_reply)).is_done());
    follow(&mut viewer, &mut writer);
    assert_eq!(viewer.replica(), writer.replica());
    assert!(viewer.replica().text("src/main.zap").unwrap().contains("22kΩ"));

    // A drag on the board: previewed at once, confirmed by the server, seen by the viewer.
    let before = writer
        .replica()
        .scenes
        .get(&ViewKey::Board)
        .unwrap()
        .objects
        .iter()
        .find(|o| o.path == "r_top")
        .unwrap()
        .at;
    assert!(writer.begin_drag(&ViewKey::Board, "r_top"));
    writer.drag_to(zap_base::num::Nm(2_000_000), zap_base::num::Nm(0));
    writer.end_drag().unwrap().unwrap();
    assert!(writer.is_pending());
    assert!(reply_of(&drain(&mut writer, WAIT, has_reply)).is_done());
    assert!(!writer.is_pending());
    follow(&mut viewer, &mut writer);
    let after = viewer
        .replica()
        .scenes
        .get(&ViewKey::Board)
        .unwrap()
        .objects
        .iter()
        .find(|o| o.path == "r_top")
        .unwrap()
        .at;
    assert_eq!(after.x.0, before.x.0 + 2_000_000);
    assert!(viewer.replica().text("src/main.pcb.zap").is_some());

    // The viewer cannot undo; the writer can.
    viewer.undo().unwrap();
    assert!(!reply_of(&drain(&mut viewer, WAIT, has_reply)).is_done());
    writer.undo().unwrap();
    assert!(reply_of(&drain(&mut writer, WAIT, has_reply)).is_done());
    follow(&mut viewer, &mut writer);
    assert!(viewer.replica().text("src/main.pcb.zap").is_none());
}

/// Reads until `viewer` is at the revision of `writer` and no rules run any more. The rules of an earlier edit come as
/// changes too, so one change says nothing about the last edit.
fn follow(viewer: &mut Client<zap::server::InProcess>, writer: &mut Client<zap::server::InProcess>) {
    let changed = |events: &[Event]| events.iter().any(|e| matches!(e, Event::Changed(_)));
    while writer.replica().checking {
        assert!(changed(&drain(writer, WAIT, changed)), "the rules end");
    }
    while viewer.replica().revision != writer.replica().revision || viewer.replica().checking {
        assert!(changed(&drain(viewer, WAIT, changed)), "the viewer follows");
    }
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn send(socket: &mut Socket, id: u64, request: Request) {
    let text = zap_protocol::encode(&ClientMessage {
        id: RequestId(id),
        request,
    })
    .unwrap();
    socket.send(Message::Text(text.into())).await.unwrap();
}

/// Reads messages until one satisfies `want`, returning it.
async fn until(socket: &mut Socket, want: impl Fn(&ServerMessage) -> bool) -> ServerMessage {
    let mut pieces = zap_protocol::packed::Pieces::default();
    let read = async {
        loop {
            let frame = socket.next().await.expect("open").expect("frame");
            let message = match frame {
                Message::Text(text) => zap_protocol::decode_server(text.as_str()).unwrap(),
                Message::Binary(frame) => match pieces.take(&frame) {
                    Some(message) => message.unwrap(),
                    None => continue,
                },
                _ => continue,
            };
            if want(&message) {
                return message;
            }
        }
    };
    tokio::time::timeout(WAIT, read).await.expect("in time")
}

fn is_reply(id: u64) -> impl Fn(&ServerMessage) -> bool {
    move |m| matches!(m, ServerMessage::Reply { id: RequestId(i), .. } if *i == id)
}

fn delta_by(cause: fn(&Cause) -> bool) -> impl Fn(&ServerMessage) -> bool {
    move |m| matches!(m, ServerMessage::Delta(Delta { cause: c, .. }) if cause(c))
}

#[tokio::test(flavor = "multi_thread")]
async fn two_clients_over_a_websocket_edit_the_sensor_node() {
    let dir = copy_example("ws-sensor-node");
    let editor = Editor::open(ProjectFiles {
        name: "sensor-node".to_owned(),
        root: "src/main.zap".to_owned(),
        files: load_dir(&dir).unwrap(),
        std: zap_lang::project::stdlib::embedded(),
        ..ProjectFiles::default()
    })
    .unwrap();
    let host = Host::start(editor, Some(dir.clone()));
    let _watcher = zap::server::watch::watch(&dir, host.handle()).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(ws::serve(listener, host.handle(), async {
        let _ = stopped.await;
    }));
    let url = format!("ws://{address}{}", ws::SESSION_PATH);
    let (mut writer, _) = tokio_tungstenite::connect_async(url.as_str()).await.unwrap();
    let (mut viewer, _) = tokio_tungstenite::connect_async(url.as_str()).await.unwrap();

    send(
        &mut writer,
        1,
        Request::Hello(Hello::new("charlie", Role::Writer)),
    )
    .await;
    let ServerMessage::Welcome { info, .. } =
        until(&mut writer, |m| matches!(m, ServerMessage::Welcome { .. })).await
    else {
        unreachable!()
    };
    assert_eq!(
        (info.project.as_str(), info.you.role),
        ("sensor-node", Role::Writer)
    );
    send(&mut viewer, 1, Request::Hello(Hello::new("agent", Role::Viewer))).await;
    until(&mut viewer, |m| matches!(m, ServerMessage::Welcome { .. })).await;
    let views = vec![ViewKey::root_sheet(), ViewKey::Board];
    for socket in [&mut writer, &mut viewer] {
        send(socket, 2, Request::Subscribe(Subscription::all(views.clone()))).await;
        let ServerMessage::Snapshot { snapshot, .. } =
            until(socket, |m| matches!(m, ServerMessage::Snapshot { .. })).await
        else {
            unreachable!()
        };
        assert_eq!(snapshot.scenes.len(), 2);
        assert!(snapshot.scenes.iter().all(|s| !s.layers.is_empty()));
        let files = snapshot.files.as_ref().unwrap();
        let sources = load_dir(&dir).unwrap().into_iter();
        let sources = sources.filter(|(path, _)| !zap_lang::project::discover::is_document(path));
        assert_eq!(files.len(), sources.count());
        assert!(files.iter().any(|f| f.path == "src/main.zap"));
    }

    // Who reads packed snapshots gets the same one in binary frames.
    let (mut third, _) = tokio_tungstenite::connect_async(url.as_str()).await.unwrap();
    let mut hello = Hello::new("packed", Role::Viewer);
    hello.packed = true;
    send(&mut third, 1, Request::Hello(hello)).await;
    send(
        &mut third,
        2,
        Request::Subscribe(Subscription::all(views.clone())),
    )
    .await;
    let ServerMessage::Snapshot { snapshot: packed, .. } =
        until(&mut third, |m| matches!(m, ServerMessage::Snapshot { .. })).await
    else {
        unreachable!()
    };
    send(
        &mut viewer,
        3,
        Request::Subscribe(Subscription::all(views.clone())),
    )
    .await;
    let ServerMessage::Snapshot { snapshot: plain, .. } =
        until(&mut viewer, |m| matches!(m, ServerMessage::Snapshot { .. })).await
    else {
        unreachable!()
    };
    assert_eq!(packed, plain);

    // What 3D shows comes to who asks for it, and again after each snapshot.
    assert!(
        plain
            .scenes
            .iter()
            .all(|s| s.meshes.is_empty() && s.bodies.is_empty())
    );
    let mut got = Vec::new();
    for socket in [&mut third, &mut viewer] {
        send(socket, 4, Request::Solids).await;
        got.push(until(socket, |m| matches!(m, ServerMessage::Solids { .. })).await);
    }
    assert_eq!(got[0], got[1]);
    let ServerMessage::Solids { solids, .. } = &got[0] else {
        unreachable!()
    };
    assert!(
        solids
            .iter()
            .any(|s| s.view == ViewKey::Board && s.bodies.len() > 100)
    );
    let again = Request::Subscribe(Subscription::all(views.clone()));
    send(&mut third, 5, again).await;
    let after = until(&mut third, |m| matches!(m, ServerMessage::Solids { .. })).await;
    let ServerMessage::Solids { id, solids: after } = after else {
        unreachable!()
    };
    assert_eq!((id, &after), (RequestId(5), solids));
    third.close(None).await.unwrap();

    // The writer changes a pull-up; the viewer sees the schematic change.
    let main = fs::read_to_string(dir.join("src/main.zap")).unwrap();
    let from = "4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: sda }";
    let start = u32::try_from(main.find(from).unwrap()).unwrap();
    send(
        &mut writer,
        3,
        Request::EditText(EditText::new(
            info.revision,
            vec![FileChange {
                path: "src/main.zap".to_owned(),
                change: Change::Edit {
                    edits: vec![TextRange {
                        start,
                        end: start + u32::try_from("4.7kΩ".len()).unwrap(),
                        insert: "2.2kΩ".to_owned(),
                    }],
                },
            }],
        )),
    )
    .await;
    let ServerMessage::Reply { reply, .. } = until(&mut writer, is_reply(3)).await else {
        unreachable!()
    };
    assert!(reply.is_done(), "{reply:?}");
    let ServerMessage::Delta(delta) = until(&mut viewer, delta_by(|c| matches!(c, Cause::Text { .. }))).await
    else {
        unreachable!()
    };
    assert!(
        delta.scenes.iter().any(|s| s.view == ViewKey::root_sheet()),
        "{delta:?}"
    );

    // The viewer may not write.
    send(&mut viewer, 4, Request::Undo).await;
    let ServerMessage::Reply { reply, .. } = until(&mut viewer, is_reply(4)).await else {
        unreachable!()
    };
    assert!(matches!(&reply, Reply::Failed { code, .. } if code == zap_session::editor::codes::READ_ONLY));

    // The change is on disk; the watcher's echo of the write changes nothing.
    let saved = fs::read_to_string(dir.join("src/main.zap")).unwrap();
    assert!(saved.contains("2.2kΩ ± 5%, package: Chip(I0402)) { a: v3, b: sda }"));

    // Another tool changes the file on disk: both clients get it.
    fs::write(
        dir.join("src/main.zap"),
        saved.replace(
            "4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: scl }",
            "3.3kΩ ± 5%, package: Chip(I0402)) { a: v3, b: scl }",
        ),
    )
    .unwrap();
    for socket in [&mut writer, &mut viewer] {
        // A slow write may arrive in two steps; the last one has the new text.
        let ServerMessage::Delta(delta) = until(socket, |m| {
            matches!(m, ServerMessage::Delta(Delta { cause: Cause::Disk, files, .. })
                if files.iter().any(|f| matches!(&f.change,
                    Change::Edit { edits } if edits.iter().any(|e| e.insert.contains("3.3")))))
        })
        .await
        else {
            unreachable!()
        };
        assert!(delta.files.iter().any(|f| f.path == "src/main.zap"));
    }

    // A frame that is not the protocol gets a fault, and the connection stays usable.
    viewer.send(Message::Text("{".into())).await.unwrap();
    let fault = until(&mut viewer, |m| matches!(m, ServerMessage::Fault { .. })).await;
    assert!(matches!(fault, ServerMessage::Fault { code, .. } if code == "protocol.json"));

    let _ = stop.send(());
    let _ = writer.close(None).await;
    let _ = viewer.close(None).await;
    server.await.unwrap().unwrap();
    drop(host);
    let _ = fs::remove_dir_all(&dir);
}
