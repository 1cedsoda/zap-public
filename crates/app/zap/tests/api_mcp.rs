// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The MCP server through an rmcp client in the same process, while a person's live view watches over
//! the WebSocket: the agent's edit reaches the viewer, the findings change, the views draw.

use crate::common;

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, Implementation,
    ReadResourceRequestParams,
};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use zap::api::mcp::ZapMcp;
use zap::api::{Session, mcp, registry};
use zap::server::{Host, load_dir};
use zap_build::library::kicad::{KicadLibrary, Tree};
use zap_fs::LibraryFolder;
use zap_protocol::query::QUERIES;
use zap_protocol::{
    Cause, ClientMessage, CommandId, Delta, Hello, Level, ParticipantKind, ProposalId, Request, RequestId,
    Role, ServerMessage, Subscription, ViewKey,
};
use zap_session::editor::{Editor, ProjectFiles};
use zap_solvers::library::{Files, Here, Libraries, LibraryError, LibrarySource as _};

const WAIT: Duration = Duration::from_secs(60);

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn send(socket: &mut Socket, id: u64, request: Request) {
    let text = zap_protocol::encode(&ClientMessage {
        id: RequestId(id),
        request,
    })
    .unwrap();
    socket.send(Message::Text(text.into())).await.unwrap();
}

async fn until(socket: &mut Socket, want: impl Fn(&ServerMessage) -> bool) -> ServerMessage {
    let read = async {
        loop {
            let frame = socket.next().await.expect("open").expect("frame");
            if let Message::Text(text) = frame {
                let message = zap_protocol::decode_server(text.as_str()).unwrap();
                if want(&message) {
                    return message;
                }
            }
        }
    };
    tokio::time::timeout(WAIT, read).await.expect("in time")
}

fn args(value: Value) -> serde_json::Map<String, Value> {
    value.as_object().unwrap().clone()
}

fn text_of(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn json_of(result: &CallToolResult) -> Value {
    assert_ne!(result.is_error, Some(true), "{}", text_of(result));
    serde_json::from_str(&text_of(result)).unwrap()
}

type Client = RunningService<RoleClient, ClientConfig>;

/// An agent: an MCP client in this process.
async fn agent(host: &Host) -> Client {
    let (server_side, client_side) = tokio::io::duplex(1 << 20);
    let mcp_server = ZapMcp::new(Session::Local(host.handle()));
    tokio::spawn(async move {
        let running = mcp_server.serve(server_side).await.unwrap();
        let _ = running.waiting().await;
    });
    ClientConfig::new(
        ClientCapabilities::default(),
        Implementation::new("claude", "1.0"),
    )
    .serve(client_side)
    .await
    .unwrap()
}

async fn call(client: &Client, name: &'static str, arguments: Value) -> CallToolResult {
    let params = CallToolRequestParams::new(name).with_arguments(args(arguments));
    client.call_tool(params).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_text_edit_says_what_it_would_cause() {
    let dir = common::copy("examples/divider", "mcp-edit");
    let host = common::host(&dir);
    let client = agent(&host).await;
    let call = async |name: &'static str, arguments: Value| json_of(&call(&client, name, arguments).await);
    // Several places and files are one proposal.
    let cell = "use std::electrical::Net\n\nmodule Cell() {\n  port a: Net\n}\n";
    let changes = json!([
        {"path": "src/cell.zap", "text": cell},
        {"path": "src/main.zap", "old_text": "r_top = Resistor(value: 10kΩ", "new_text": "r_top = Resistor(value: 22kΩ"},
        {"path": "src/main.zap", "old_text": "board Main()", "new_text": "// Two resistors.\nboard Main()"},
    ]);
    let dry = call("edit_text", json!({"changes": changes, "dry_run": true})).await;
    assert_eq!(dry["proposal"], Value::Null, "{dry}");
    let new = dry["findings"].as_array().unwrap();
    assert!(new.iter().any(|f| f["severity"] == "error"), "{dry}");
    // What was there before is not said again, though it moved by a line.
    let old = call("findings", json!({})).await;
    for finding in old["result"]["items"]["findings"].as_array().unwrap() {
        let same = |f: &&Value| f["message"] == finding["message"] && f["path"] == finding["path"];
        assert_eq!(new.iter().find(same), None);
    }
    assert_eq!(call("proposals", json!({})).await, json!([]));
    let proposed = call("edit_text", json!({"changes": changes})).await;
    assert_eq!(proposed["findings"], dry["findings"]);
    assert_eq!(call("proposals", json!({})).await.as_array().unwrap().len(), 1);
    let left = call("proposals", json!({"withdraw": proposed["proposal"]})).await;
    assert_eq!(left, json!([]));
    // What does not even parse says so before anybody looks at it.
    let broken = json!({"path": "src/main.zap", "old_text": "board Main()", "new_text": "board Main(("});
    let broken = call("edit_text", json!({"changes": [broken], "dry_run": true})).await;
    let told = broken["findings"].to_string();
    assert!(told.contains("parse.") || told.contains("syntax"), "{told}");
    let _ = client.cancel().await;
}

#[test]
fn everything_in_the_registries_is_found_by_its_id() {
    let all = registry::find("");
    let ids: Vec<&str> = all["ids"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(ids.len(), QUERIES.len() + CommandId::ALL.len());
    for id in ids {
        assert_eq!(registry::find(id)["tools"][0]["id"], id);
    }
    let found = registry::find("net current");
    assert_eq!(found["tools"][0]["id"], "query.currents", "{found}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_edits_through_mcp_and_the_live_view_follows() {
    let dir = common::copy_example("mcp-sensor-node");
    fs::write(dir.join("README.md"), "# Sensor node\n").unwrap();
    fs::write(dir.join("NOTES.md"), "Measured, once more.\n".repeat(50_000)).unwrap();
    let host = common::host(&dir);

    // The person's live view: a WebSocket viewer of the same session.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = zap::api::router(host.handle());
    let server = tokio::spawn(async move { axum::serve(listener, app).await });
    let url = format!("ws://{address}{}", zap::server::ws::SESSION_PATH);
    let (mut viewer, _) = tokio_tungstenite::connect_async(url.as_str()).await.unwrap();
    send(
        &mut viewer,
        1,
        Request::Hello(Hello::new("charlie", Role::Writer)),
    )
    .await;
    until(&mut viewer, |m| matches!(m, ServerMessage::Welcome { .. })).await;
    send(
        &mut viewer,
        2,
        Request::Subscribe(Subscription::all(vec![ViewKey::root_sheet()])),
    )
    .await;
    until(&mut viewer, |m| matches!(m, ServerMessage::Snapshot { .. })).await;

    let client = agent(&host).await;
    let tools: Vec<String> = client
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name.to_string())
        .collect();
    // A model reads the list with every step: what else there is is behind the last two.
    let mut names: Vec<&str> = tools.iter().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "apply_operation",
            "datasheet",
            "edit_text",
            "find_tool",
            "findings",
            "get_project",
            "parts",
            "positions",
            "proposals",
            "read_files",
            "ready",
            "render",
            "run_tool",
        ]
    );
    let call = |name: &'static str, arguments: Value| call(&client, name, arguments);

    // The agent joins as a participant the viewer sees.
    let project = json_of(&call("get_project", json!({})).await);
    assert_eq!(project["project"], "sensor-node");
    let agent_name = project["you"].as_str().unwrap().to_owned();
    assert!(
        project["you_may"]
            .as_str()
            .unwrap()
            .starts_with("change the design"),
        "{project}"
    );
    let ServerMessage::Participants { participants } = until(&mut viewer, |m| {
        matches!(m, ServerMessage::Participants { participants }
            if participants.iter().any(|p| p.kind == ParticipantKind::Agent))
    })
    .await
    else {
        unreachable!()
    };
    let agent = participants
        .iter()
        .find(|p| p.kind == ParticipantKind::Agent)
        .unwrap();
    assert_eq!(agent.name, agent_name);
    assert_eq!(
        agent.rights.level,
        Level::Propose,
        "a person decides on what the agent changes"
    );

    // Read, query, explain.
    let file = call("read_files", json!({"paths": ["src/main.zap"]})).await;
    assert!(text_of(&file).contains("board Main()"));
    let instances = json_of(
        &call(
            "run_tool",
            json!({"id": "query.instances", "arguments": {"prefix": "r_sda"}}),
        )
        .await,
    );
    assert_eq!(instances["result"]["items"][0]["path"], "r_sda");
    let explained = json_of(
        &call(
            "run_tool",
            json!({"id": "query.explain", "arguments": {"path": "r_sda.value"}}),
        )
        .await,
    );
    assert!(
        explained["result"]["items"]["value"]
            .as_str()
            .unwrap()
            .contains("4.7")
    );

    // The agent proposes a value, the person accepts it: the view follows and the findings change.
    // The rules over the board run behind an edit: the answer once they are done.
    let findings = |arguments: Value| {
        let call = &call;
        async move {
            loop {
                let answer = json_of(&call("findings", arguments.clone()).await);
                if answer["current"] == true {
                    return answer;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    };
    let before = findings(json!({})).await;
    let edited = json_of(
        &call(
            "edit_text",
            json!({"changes": [{"path": "src/main.zap", "old_text": "speed: 100kHz", "new_text": "speed: 1MHz"}]}),
        )
        .await,
    );
    assert_eq!(edited["changed_files"], json!([]));
    let caused = edited["findings"].as_array().unwrap();
    assert!(caused.iter().any(|f| f["severity"] == "error"), "{edited}");
    let proposal = ProposalId(edited["proposal"].as_u64().unwrap());
    send(&mut viewer, 3, Request::Accept { proposal }).await;
    let ServerMessage::Delta(delta) = until(&mut viewer, |m| {
        matches!(
            m,
            ServerMessage::Delta(Delta {
                cause: Cause::Accept { .. },
                ..
            })
        )
    })
    .await
    else {
        unreachable!()
    };
    assert_eq!(
        delta.cause,
        Cause::Accept {
            by: "charlie".to_owned(),
            author: agent_name.clone(),
        }
    );
    assert!(delta.files.iter().any(|f| f.path == "src/main.zap"));
    assert!(delta.findings.is_some(), "the viewer gets the new findings");
    until(&mut viewer, |m| {
        matches!(m, ServerMessage::Reply { id: RequestId(3), .. })
    })
    .await;
    let after = findings(json!({"severity": "error"})).await;
    assert!(
        after["result"]["items"]["summary"]["errors"].as_u64()
            > before["result"]["items"]["summary"]["errors"].as_u64(),
        "{after}"
    );

    // A dry operation; the undo belongs to who accepted.
    let op = json!({"operations": [{"op": "set_field", "instance": "r_sda", "field": "value", "value": "2.2kΩ ± 5%"}], "dry_run": true});
    let dry = json_of(&call("apply_operation", op).await);
    assert!(dry["changed_files"].as_array().unwrap().is_empty());
    let nothing = call("run_tool", json!({"id": "command.edit.undo"})).await;
    assert_eq!(nothing.is_error, Some(true), "the agent committed nothing");
    send(&mut viewer, 4, Request::Undo).await;
    until(&mut viewer, |m| {
        matches!(
            m,
            ServerMessage::Delta(Delta {
                cause: Cause::Undo { .. },
                ..
            })
        )
    })
    .await;

    // The reply comes when everyone has the change.
    until(&mut viewer, |m| {
        matches!(m, ServerMessage::Reply { id: RequestId(4), .. })
    })
    .await;
    let back = findings(json!({})).await;
    assert_eq!(back["result"], before["result"]);
    // What the person sees, as a picture; the agent's presence shows the view it looks at.
    let image = call("render", json!({"view": "board", "width": 320})).await;
    let png = image.content.iter().find_map(|c| c.as_image()).expect("an image");
    assert_eq!(png.mime_type, "image/png");
    let svg = call("render", json!({"view": "schematic", "format": "svg"})).await;
    assert!(text_of(&svg).starts_with("<svg"));

    // Files as resources.
    let resources = client.list_resources(None).await.unwrap();
    let uri = format!("{}src/main.zap", mcp::FILE_URI);
    assert!(resources.resources.iter().any(|r| r.uri == uri));
    let read = client
        .read_resource(ReadResourceRequestParams::new(uri))
        .await
        .unwrap();
    assert_eq!(read.contents.len(), 1);

    // What is no source can be read, and std; what only a tool reads is not poured out.
    let listed = json_of(&call("get_project", json!({})).await);
    let names = |of: &str| -> Vec<String> {
        let all = listed[of].as_array().unwrap().iter();
        all.map(|f| f["path"].as_str().unwrap().to_owned()).collect()
    };
    assert!(names("files").contains(&"src/main.zap".to_owned()), "{listed}");
    assert!(names("documents").contains(&"README.md".to_owned()), "{listed}");
    assert!(
        !names("documents").iter().any(|p| p.starts_with("zap.lock")),
        "{listed}"
    );
    let readme = call("read_files", json!({"paths": ["README.md", "nope.zap"]})).await;
    assert_ne!(readme.is_error, Some(true), "{}", text_of(&readme));
    assert!(text_of(&readme).contains("# Sensor node") && text_of(&readme).contains("api.unknown_file"));
    let parts = call("read_files", json!({"paths": ["std/parts.zap"]})).await;
    let said = parts.content.iter().filter_map(|c| c.as_text());
    assert!(
        said.map(|t| t.text.as_str())
            .any(|t| t.contains("component Tmp1075("))
    );
    let again = json_of(&call("get_project", json!({})).await);
    assert_eq!(
        again["files"], listed["files"],
        "a document that was read is no source"
    );
    let large = call("read_files", json!({"paths": ["NOTES.md"]})).await;
    assert!(text_of(&large).contains("api.too_large"), "{}", text_of(&large));
    // A refused call is a tool error with the session's code.
    let refused = call("read_files", json!({"paths": ["nope.zap"]})).await;
    assert_eq!(refused.is_error, Some(true));
    assert!(text_of(&refused).contains("api.unknown_file"));

    let _ = client.cancel().await;
    let _ = viewer.close(None).await;
    server.abort();
    drop(host);
    let _ = fs::remove_dir_all(&dir);
}

/// Files in KiCad's format, as `zap library fetch` would have put them on this machine.
#[derive(Debug)]
struct Shelf(LibraryFolder);

impl Tree for Shelf {
    fn paths(&self) -> Vec<String> {
        self.0.paths().to_vec()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.0.read(path)
    }
}

/// The library `kicad` of the fixtures.
#[derive(Debug)]
struct Fetched;

impl Fetched {
    fn library() -> KicadLibrary {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kicad-library");
        let folder = Shelf(LibraryFolder::open(&dir).unwrap());
        KicadLibrary::folder(Some("kicad"), Some("CC0-1.0"), Box::new(folder)).unwrap()
    }
}

impl Libraries for Fetched {
    fn here(&self) -> Arc<Here> {
        Arc::new(Here {
            shelves: vec![("kicad".to_owned(), Fetched::library().entries().into())],
            missing: Vec::new(),
        })
    }

    fn fetch(&self, source: &str, id: &str) -> Result<(Files, String), LibraryError> {
        assert_eq!(source, "kicad");
        let library = Fetched::library();
        Ok((library.fetch(id)?, library.licence().to_owned()))
    }
}

/// The ten parts of the boards of `examples/boards` that `parts.mjs` places by hand: found, read and placed by an agent, whose every
/// change a person accepts.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_finds_and_places_ten_parts() {
    let dir = common::fresh("mcp-parts");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("zap.toml"), common::MANIFEST).unwrap();
    let main = "use std::electrical::Net\nuse std::units::*\n\nmodule Main() {\n  port vin: Net\n  port gnd: Net\n}\n";
    fs::write(dir.join("src/main.zap"), main).unwrap();
    let editor = Editor::open(ProjectFiles {
        name: "p".to_owned(),
        root: "src/main.zap".to_owned(),
        files: load_dir(&dir).unwrap(),
        std: zap_lang::project::stdlib::embedded(),
        libraries: Some(Arc::new(Fetched)),
        ..ProjectFiles::default()
    });
    let host = Host::start(editor.unwrap(), Some(dir.clone()));
    let mut person = common::Person::new(&host);
    let client = agent(&host).await;
    let call = async |name: &'static str, arguments: Value| json_of(&call(&client, name, arguments).await);
    let run =
        async |id: &str, arguments: Value| call("run_tool", json!({"id": id, "arguments": arguments})).await;
    let resistor = "Resistor(value: 10kΩ ± 1%, package: Chip(I0603))";
    let capacitor = "Capacitor(value: 100nF ± 10%, package: ChipCap(I0402))";
    let parts = [
        ("words", "ap2112k33", "Ap2112k33"),
        ("words", "usblc62sc6", "Usblc62sc6"),
        ("words", "usb4105", "Usb4105"),
        ("words", "c191kgkt", "LtstC191kgkt"),
        ("words", "rp2040", "Rp2040"),
        ("words", "w25q16", "W25q16jv"),
        ("words", "abm8", "Abm8Crystal12mhz"),
        ("like", resistor, "Resistor"),
        ("like", capacitor, "Capacitor"),
        ("words", "CH340C", "CH340C"),
    ];
    for (i, (key, asked, component)) in parts.into_iter().enumerate() {
        let found = call("parts", json!({key: asked, "limit": 1})).await;
        let hit = found["result"]["items"]["hits"][0].clone();
        assert!(hit.is_object(), "{asked}: {found}");
        let mut of = json!({"source": hit["source"], "id": hit["id"]});
        if key == "like" {
            of["like"] = json!(asked);
        }
        let page = run("query.part", of.clone()).await["result"]["items"].clone();
        assert!(!page["pins"].as_array().unwrap().is_empty(), "{page}");
        let import = page["import"].as_str().unwrap().to_owned();
        assert!(import.ends_with(&format!("::{component}")), "{import}");
        if hit["available"] != true {
            let before = fs::read_to_string(dir.join("zap.toml")).unwrap();
            let added = run(
                "command.design.add_part",
                json!({"source": hit["source"], "id": hit["id"]}),
            )
            .await;
            let open = call("proposals", json!({})).await;
            let changes = open[0]["changes"].as_array().unwrap();
            assert_eq!(changes[0]["file"], "zap.toml", "{open}");
            assert_eq!(changes[0]["path"], "dependencies.kicad", "{open}");
            assert_eq!(changes[0]["after"], "{ path = \"lib/kicad\" }", "{open}");
            assert!(changes.len() > 2, "{open}");
            assert_eq!(fs::read_to_string(dir.join("zap.toml")).unwrap(), before);
            assert!(
                !dir.join("lib").exists(),
                "nothing is written before a person accepts it"
            );
            person.accept(&added);
            assert!(
                fs::read_to_string(dir.join("zap.toml"))
                    .unwrap()
                    .contains("lib/kicad")
            );
            assert!(dir.join("lib/kicad/zap.toml").is_file());
        }
        let given = page["hit"]["arguments"].as_object().cloned().unwrap_or_default();
        let given: Vec<Value> = given
            .into_iter()
            .map(|(name, value)| json!([name, value]))
            .collect();
        let mut names: Vec<String> = vec![import.clone()];
        if key == "like" {
            names.push("std::package::*".to_owned());
        }
        let main = fs::read_to_string(dir.join("src/main.zap")).unwrap();
        let mut operations: Vec<Value> = names
            .iter()
            .filter(|name| !main.contains(&format!("use {name}\n")))
            .map(|name| json!({"op": "add_import", "path": name}))
            .collect();
        operations.push(
            json!({"op": "add_instance", "component": component, "name": format!("p{i}"), "args": given}),
        );
        let placed = call("apply_operation", json!({"operations": operations})).await;
        person.accept(&placed);
        let main = fs::read_to_string(dir.join("src/main.zap")).unwrap();
        assert!(main.contains(&format!("let p{i} = {component}(")), "{main}");
    }
    let there = run("query.instances", json!({})).await;
    let paths: Vec<&str> = there["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|instance| instance["path"].as_str())
        .filter(|path| !path.contains('.'))
        .collect();
    assert_eq!(paths.len(), 10, "{there}");
    let _ = client.cancel().await;
}
