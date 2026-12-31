// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The HTTP API against a copy of the example `sensor-node`, through the router without a socket.

use crate::common;

use std::fs;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use tower::ServiceExt as _;

async fn call(
    app: &axum::Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, String, Vec<u8>) {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-zap-agent", "claude");
    let body = match body {
        Some(value) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let response = app.clone().oneshot(request.body(body).unwrap()).await.unwrap();
    let status = response.status();
    let mime = response
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, mime, bytes.to_vec())
}

async fn json(app: &axum::Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let (status, _, bytes) = call(app, method, uri, body).await;
    let value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
    (status, value)
}

async fn ok(app: &axum::Router, method: Method, uri: &str, body: Option<Value>) -> Value {
    let (status, value) = json(app, method, uri, body).await;
    assert_eq!(status, StatusCode::OK, "{uri}: {value}");
    value
}

/// The findings once all rules have run. An answer from before that says so, and nobody may take it for the last word.
async fn findings(app: &axum::Router) -> Value {
    let first = ok(app, Method::GET, "/q/findings", None).await;
    let mut last = first.clone();
    for _ in 0..2000 {
        if last["current"] == json!(true) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        last = ok(app, Method::GET, "/q/findings", None).await;
    }
    assert_eq!(last["current"], json!(true), "the rules end in time");
    let says_all = first["result"] == last["result"];
    assert!(says_all || first["current"] == json!(false), "{first}");
    last
}
fn errors(findings: &Value) -> u64 {
    findings["result"]["items"]["summary"]["errors"].as_u64().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_http_api_reads_queries_edits_and_draws_the_sensor_node() {
    let dir = common::copy_example("http-sensor-node");
    let host = common::host(&dir);
    let app = zap::api::router(host.handle());
    let mut ada = common::Person::new(&host);

    // Project, files, a file, findings.
    let project = ok(&app, Method::GET, "/api/project", None).await;
    assert_eq!(project["project"], "sensor-node");
    assert_eq!(project["root_component"], "Main");
    assert_eq!(project["you"], "claude");
    assert!(
        project["participants"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "claude" && p["kind"] == "agent" && p["level"] == "propose"),
        "{project}"
    );
    let files = ok(&app, Method::GET, "/api/files", None).await;
    // The sources and zap.toml, not the lock and the supply data.
    assert_eq!(files.as_array().unwrap().len(), 9, "{files}");
    let main = ok(&app, Method::GET, "/api/files/src/main.zap", None).await;
    assert!(main["text"].as_str().unwrap().contains("board Main()"));
    let (status, missing) = json(&app, Method::GET, "/api/files/src/nope.zap", None).await;
    assert_eq!(
        (status, missing["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("api.unknown_file"))
    );
    let before = findings(&app).await;
    let only_errors = ok(&app, Method::GET, "/q/findings?severity=error", None).await;
    assert_eq!(
        only_errors["result"]["items"]["findings"]
            .as_array()
            .unwrap()
            .len() as u64,
        errors(&before)
    );

    // The elaborated design.
    let instances = ok(&app, Method::GET, "/q/instances?prefix=ldo", None).await;
    let items = instances["result"]["items"].as_array().unwrap();
    assert!(
        !items.is_empty()
            && items
                .iter()
                .all(|i| i["path"].as_str().unwrap().starts_with("ldo")),
        "{instances}"
    );
    assert!(instances["current"].as_bool().unwrap());
    let r_sda = ok(&app, Method::GET, "/q/instances?prefix=r_sda", None).await;
    assert_eq!(r_sda["result"]["items"][0]["component"], "Resistor", "{r_sda}");
    let nets = ok(&app, Method::GET, "/q/nets", None).await;
    assert!(
        nets["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["name"] == "gnd"),
        "{nets}"
    );
    let fields = ok(&app, Method::GET, "/q/fields?prefix=r_sda", None).await;
    assert!(
        fields["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"] == "r_sda.value"),
        "{fields}"
    );
    let explain = ok(&app, Method::GET, "/q/explain?path=r_sda.value", None).await;
    let explanation = &explain["result"]["items"];
    assert!(
        explanation["value"].as_str().unwrap().contains("4.7"),
        "{explain}"
    );
    assert!(
        explanation["bounds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["location"]["file"] == "src/main.zap" && b["source"].as_str().is_some()),
        "{explain}"
    );
    let (status, unknown) = json(&app, Method::GET, "/q/explain?path=nothing.here", None).await;
    assert_eq!(
        (status, unknown["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("session.unknown_path"))
    );
    ok(&app, Method::GET, "/q/obligations", None).await;
    let netlist = ok(&app, Method::GET, "/q/netlist", None).await;
    assert!(netlist["result"]["items"].as_str().unwrap().contains("gnd:"));

    // A dry run changes nothing; an operation does once a person accepts it, and the derivation follows.
    let set = json!({"operations": [{"op": "set_argument", "instance": "r_sda", "param": "value", "value": "2.2kΩ ± 5%"}]});
    let mut dry = set.clone();
    dry["dry_run"] = json!(true);
    let checked = ok(&app, Method::POST, "/api/apply", Some(dry)).await;
    assert!(
        checked["changed_files"].as_array().unwrap().is_empty(),
        "{checked}"
    );
    let applied = ok(&app, Method::POST, "/api/apply", Some(set)).await;
    assert_eq!(applied["changed_files"], json!([]), "{applied}");
    let explain = ok(&app, Method::GET, "/q/explain?path=r_sda.value", None).await;
    let value = explain["result"]["items"]["value"].as_str().unwrap();
    assert!(value.contains("4.7"), "{explain}");
    ada.accept(&applied);
    let explain = ok(&app, Method::GET, "/q/explain?path=r_sda.value", None).await;
    assert!(
        explain["result"]["items"]["value"]
            .as_str()
            .unwrap()
            .contains("2.2"),
        "{explain}"
    );
    ada.undo();
    let explain = ok(&app, Method::GET, "/q/explain?path=r_sda.value", None).await;
    assert!(
        explain["result"]["items"]["value"]
            .as_str()
            .unwrap()
            .contains("4.7"),
        "{explain}"
    );

    // A text change that breaks the design: once it is accepted the findings say so; undo takes it back.
    let broken = ok(
        &app,
        Method::POST,
        "/api/edit",
        Some(json!({"path": "src/main.zap", "old_text": "speed: 100kHz", "new_text": "speed: 1MHz"})),
    )
    .await;
    ada.accept(&broken);
    let after = findings(&app).await;
    assert!(errors(&after) > errors(&before), "{broken}");
    ada.undo();
    let back = findings(&app).await;
    assert_eq!(back["result"], before["result"]);
    let (status, refused) = json(
        &app,
        Method::POST,
        "/api/edit",
        Some(json!({"path": "src/main.zap", "old_text": "no such text", "new_text": "x"})),
    )
    .await;
    assert_eq!(
        (status, refused["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("api.bad_request"))
    );

    // Pictures of the views.
    let (status, mime, svg) = call(&app, Method::GET, "/api/render?view=board", None).await;
    assert_eq!((status, mime.as_str()), (StatusCode::OK, "image/svg+xml"));
    assert!(String::from_utf8(svg).unwrap().starts_with("<svg"));
    let (status, mime, png) = call(
        &app,
        Method::GET,
        "/api/render?view=schematic&format=png&width=400",
        None,
    )
    .await;
    assert_eq!((status, mime.as_str()), (StatusCode::OK, "image/png"));
    assert!(png.starts_with(b"\x89PNG"));

    // The change is on disk with the answer to who accepts it.
    let edited = ok(
        &app,
        Method::POST,
        "/api/edit",
        Some(json!({"path": "src/main.zap", "old_text": "400 kHz possible", "new_text": "400 kHz possible (TMP117?)"})),
    )
    .await;
    let main = dir.join("src/main.zap");
    assert!(!fs::read_to_string(&main).unwrap().contains("(TMP117?)"));
    ada.accept(&edited);
    assert!(
        fs::read_to_string(dir.join("src/main.zap"))
            .unwrap()
            .contains("(TMP117?)")
    );

    drop(app);
    drop(host);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_whole_new_text_changes_only_what_its_agent_changed() {
    const SDA: &str = "4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: sda }";
    const SCL: &str = "4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: scl }";
    let dir = common::copy_example("http-whole-text");
    let host = common::host(&dir);
    let app = zap::api::router(host.handle());
    let mut ada = common::Person::new(&host);
    let file = dir.join("src/main.zap");
    let elsewhere = |from: &str, to: &str| {
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains(from));
        let text = text.replace(from, to);
        fs::write(&file, &text).unwrap();
        host.handle().disk(vec![zap_session::editor::DiskChange {
            path: "src/main.zap".to_owned(),
            text: Some(text),
        }]);
    };
    let ohms = |line: &str, value: &str| line.replace("4.7kΩ", value);
    let read = ok(&app, Method::GET, "/api/files/src/main.zap", None).await;
    let seen = read["text"].as_str().unwrap().to_owned();
    elsewhere(SCL, &ohms(SCL, "3.3kΩ"));

    let edit = |text: String| Some(json!({"path": "src/main.zap", "text": text}));
    let mine = seen.replace(SDA, &ohms(SDA, "2.2kΩ"));
    let done = ok(&app, Method::POST, "/api/edit", edit(mine)).await;
    ada.accept(&done);
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(&ohms(SDA, "2.2kΩ")) && text.contains(&ohms(SCL, "3.3kΩ")));

    // Both change the same value: the one on disk stands, the agent's waits for a person.
    let read = ok(&app, Method::GET, "/api/files/src/main.zap", None).await;
    let seen = read["text"].as_str().unwrap().to_owned();
    elsewhere(&ohms(SCL, "3.3kΩ"), &ohms(SCL, "1kΩ"));
    let mine = seen.replace(&ohms(SCL, "3.3kΩ"), &ohms(SCL, "10kΩ"));
    let done = ok(&app, Method::POST, "/api/edit", edit(mine)).await;
    let id = done["proposal"].as_u64().unwrap();
    assert!(fs::read_to_string(&file).unwrap().contains(&ohms(SCL, "1kΩ")));
    let open = ok(&app, Method::GET, "/api/proposals", None).await;
    assert_eq!(
        (open[0]["id"].as_u64(), &open[0]["reason"]),
        (Some(id), &json!("conflict"))
    );
    ok(&app, Method::POST, &format!("/api/proposals/{id}/reject"), None).await;
    assert_eq!(ok(&app, Method::GET, "/api/proposals", None).await, json!([]));
    let (status, _) = json(&app, Method::POST, &format!("/api/proposals/{id}/reject"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    drop(app);
    drop(host);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_is_served_over_streamable_http_at_slash_mcp() {
    let dir = common::copy_example("http-mcp-sensor-node");
    let host = common::host(&dir);
    let app = zap::api::router(host.handle());
    let init = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "probe", "version": "1"}}
    });
    let request = Request::builder()
        .method(Method::POST)
        .uri(zap::api::mcp::MCP_PATH)
        .header(header::HOST, "127.0.0.1:7461")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .body(Body::from(init.to_string()))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    if response.status() != StatusCode::OK {
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        panic!("{status}: {}", String::from_utf8_lossy(&body));
    }
    assert!(
        response.headers().contains_key("mcp-session-id"),
        "{:?}",
        response.headers()
    );
    drop(response);
    drop(app);
    drop(host);
    let _ = fs::remove_dir_all(&dir);
}
