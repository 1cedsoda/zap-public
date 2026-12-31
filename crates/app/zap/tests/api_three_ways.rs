// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The three ways of working on one example (docs/02-core.typ, "Three ways of working, one tool"): the divider
//! written as text (`examples/divider/src`), built by hand (the UI's recorded requests,
//! `examples/divider/ops/hand.jsonl`) and built by an agent through MCP tools must be the same source, byte
//! for byte. Hand and agent start from the blank design and write through the editor server to disk.

use crate::common;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rmcp::model::{CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, Implementation};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use zap::api::Session;
use zap::api::mcp::ZapMcp;
use zap::server::{Host, InProcess, load_dir};
use zap_client::Connection;
use zap_protocol::{ClientMessage, Hello, Reply, Request, RequestId, Role, ServerMessage};
use zap_session::editor::{Editor, ProjectFiles};

/// What a new design starts from, for the hand user and the agent alike.
const BLANK: &str = "use std::units::*\n\nboard Main() { }\n";
const FILES: [&str; 3] = ["src/main.zap", "src/main.pcb.zap", "src/main.sch.zap"];
const WAIT: Duration = Duration::from_secs(60);

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/divider")
}

/// The divider with one chain in place of its four connections, as one writes it in the text.
fn chained() -> String {
    let text = fs::read_to_string(example().join(FILES[0])).unwrap();
    let list = "  connect vin, r_top.a\n  connect r_top.b, vout\n  connect vout, r_bottom.a\n  connect r_bottom.b, gnd\n";
    assert!(text.contains(list), "{text}");
    text.replace(list, "  connect vin -> r_top -> vout -> r_bottom -> gnd\n")
}

/// The chain without the connection of `vout` to `r_bottom`, which then goes to `vin`.
fn chained_after() -> String {
    chained().replace(
        "  connect vin -> r_top -> vout -> r_bottom -> gnd\n",
        "  connect vin -> r_top -> vout\n  connect r_bottom.b, gnd\n  connect vin, r_bottom.a\n",
    )
}

/// The divider project with the text `main` in a fresh directory, and an editor server saving into it.
fn project(name: &str, main: &str) -> (PathBuf, Host) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    for given in ["zap.toml", "src/contexts.zap"] {
        fs::copy(example().join(given), dir.join(given)).unwrap();
    }
    fs::write(dir.join("src/main.zap"), main).unwrap();
    let editor = Editor::open(ProjectFiles {
        name: "divider".to_owned(),
        root: "src/main.zap".to_owned(),
        files: load_dir(&dir).unwrap(),
        std: zap_lang::project::stdlib::embedded(),
        ..ProjectFiles::default()
    })
    .unwrap();
    let host = Host::start(editor, Some(dir.clone()));
    (dir, host)
}

fn assert_same_as_text(dir: &Path, way: &str) {
    for file in FILES {
        let want = fs::read_to_string(example().join(file)).unwrap();
        let got = fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("{way}: {file}: {e}"));
        assert_eq!(got, want, "{way}: {file} differs from the text way");
    }
}

/// Sends `request` and waits for its reply (or welcome/snapshot).
fn request(link: &mut InProcess, id: u64, request: Request) -> ServerMessage {
    link.send(ClientMessage {
        id: RequestId(id),
        request,
    })
    .unwrap();
    let deadline = Instant::now() + WAIT;
    loop {
        let message = link
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("an answer in time");
        let answers = match &message {
            ServerMessage::Welcome { id: i, .. }
            | ServerMessage::Snapshot { id: i, .. }
            | ServerMessage::Reply { id: i, .. }
            | ServerMessage::Answer { id: i, .. } => *i == RequestId(id),
            _ => false,
        };
        if answers {
            return message;
        }
    }
}

/// Sends the recorded requests of the UI, one on each line.
fn by_hand(host: &Host, recording: &str) {
    let mut link = host.handle().in_process();
    let welcome = request(&mut link, 1, Request::Hello(Hello::new("charlie", Role::Writer)));
    assert!(matches!(welcome, ServerMessage::Welcome { .. }), "{welcome:?}");
    for (i, line) in recording.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let step: Request = serde_json::from_str(line).unwrap_or_else(|e| panic!("line {}: {e}", i + 1));
        match request(&mut link, i as u64 + 2, step) {
            ServerMessage::Reply {
                reply: Reply::Done { .. },
                ..
            } => {}
            other => panic!("line {} refused: {other:?}", i + 1),
        }
    }
}

#[test]
fn by_hand_the_recorded_ui_requests_write_the_text() {
    let (dir, host) = project("three-ways-hand", BLANK);
    by_hand(
        &host,
        &fs::read_to_string(example().join("ops/hand.jsonl")).unwrap(),
    );
    assert_same_as_text(&dir, "hand");
}

#[test]
fn by_hand_a_chain_in_the_text_is_edited() {
    let (dir, host) = project("three-ways-chain-hand", &chained());
    by_hand(
        &host,
        "{\"type\":\"apply\",\"ops\":[{\"Disconnect\":{\"a\":\"vout\",\"b\":\"r_bottom.a\",\"in_component\":\"Main\"}}]}\n\
         {\"type\":\"apply\",\"ops\":[{\"Connect\":{\"a\":\"vin\",\"b\":\"r_bottom.a\",\"in_component\":\"Main\"}}]}\n",
    );
    assert_eq!(fs::read_to_string(dir.join(FILES[0])).unwrap(), chained_after());
}

fn text_of(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// An agent connected to `host` through the MCP tools.
async fn agent(host: &Host) -> RunningService<RoleClient, ClientConfig> {
    let (server_side, client_side) = tokio::io::duplex(1 << 20);
    let mcp_server = ZapMcp::new(Session::Local(host.handle()));
    tokio::spawn(async move {
        let running = mcp_server.serve(server_side).await.unwrap();
        let _ = running.waiting().await;
    });
    ClientConfig::new(ClientCapabilities::default(), Implementation::new("agent", "1.0"))
        .serve(client_side)
        .await
        .unwrap()
}

async fn call(
    client: &RunningService<RoleClient, ClientConfig>,
    name: &'static str,
    arguments: Value,
) -> CallToolResult {
    let arguments = arguments.as_object().unwrap().clone();
    let result = client
        .call_tool(CallToolRequestParams::new(name).with_arguments(arguments))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true), "{name}: {}", text_of(&result));
    result
}

#[tokio::test(flavor = "multi_thread")]
async fn by_agent_a_chain_in_the_text_is_edited() {
    let (dir, host) = project("three-ways-chain-agent", &chained());
    let mut ada = common::Person::new(&host);
    let client = agent(&host).await;
    let operations = json!([
        {"op": "disconnect", "a": "vout", "b": "r_bottom.a", "in_component": "Main"},
        {"op": "connect", "a": "vin", "b": "r_bottom.a", "in_component": "Main"},
    ]);
    let proposed = call(&client, "apply_operation", json!({"operations": operations})).await;
    ada.accept(&serde_json::from_str(&text_of(&proposed)).unwrap());
    assert_eq!(fs::read_to_string(dir.join(FILES[0])).unwrap(), chained_after());
}

#[tokio::test(flavor = "multi_thread")]
async fn by_agent_the_mcp_tools_write_the_text() {
    let (dir, host) = project("three-ways-agent", BLANK);
    let mut ada = common::Person::new(&host);
    let client = agent(&host).await;
    // An agent batches what belongs together; the order inside a group is the order of the text.
    let batches = [
        json!([
            {"op": "add_import", "path": "std::electrical::Net"},
            {"op": "add_import", "path": "std::passive::Resistor"},
            {"op": "add_port", "name": "vin"},
            {"op": "add_port", "name": "vout"},
            {"op": "add_port", "name": "gnd"},
        ]),
        json!([
            {"op": "add_instance", "component": "Resistor", "name": "r_top", "in_component": "Main",
             "args": [{"name": "value", "value": "10kΩ ± 1%"}, {"name": "package", "value": "Chip(I0603)"}]},
            {"op": "add_instance", "component": "Resistor", "name": "r_bottom", "in_component": "Main",
             "args": [{"name": "value", "value": "10kΩ ± 1%"}, {"name": "package", "value": "Chip(I0603)"}]},
            {"op": "connect", "a": "vin", "b": "r_top.a", "in_component": "Main"},
            {"op": "connect", "a": "r_top.b", "b": "vout", "in_component": "Main"},
            {"op": "connect", "a": "vout", "b": "r_bottom.a", "in_component": "Main"},
            {"op": "connect", "a": "r_bottom.b", "b": "gnd", "in_component": "Main"},
            {"op": "add_assert", "condition": "r_bottom.value / (r_top.value + r_bottom.value) in 0.48..0.52"},
        ]),
        json!([
            {"op": "place", "instance": "r_top", "x_mm": "0", "y_mm": "0"},
            {"op": "place", "instance": "r_bottom", "x_mm": "10", "y_mm": "0"},
            {"op": "set_fact", "statement": "board_outline(fits(all, margin: 1mm))", "facet": "layout"},
            {"op": "set_fact", "statement": "route(all, width: 0.25mm)", "facet": "layout"},
        ]),
        json!([
            {"op": "place_symbol", "instance": "r_top", "x_mm": "20", "y_mm": "40", "rotation_deg": "270"},
            {"op": "place_symbol", "instance": "r_bottom", "x_mm": "20", "y_mm": "15"},
            {"op": "label", "target": "gnd", "style": "ground"},
        ]),
    ];
    for operations in batches {
        let proposed = call(&client, "apply_operation", json!({"operations": operations})).await;
        // The next batch builds on this one.
        ada.accept(&serde_json::from_str(&text_of(&proposed)).unwrap());
    }
    let findings = call(&client, "findings", json!({})).await;
    let findings: Value = serde_json::from_str(&text_of(&findings)).unwrap();
    let findings = &findings["result"]["items"];
    assert_eq!(findings["summary"]["errors"], 0, "{findings}");
    assert_eq!(findings["summary"]["warnings"], 0, "{findings}");
    assert_same_as_text(&dir, "agent");
}
