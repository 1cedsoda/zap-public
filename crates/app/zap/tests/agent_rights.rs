// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! What a token of a participant does not open, by every way into the server (docs 12, "Security"), and the working
//! trees `zap agent start` makes. The rules themselves are tested in `zap-session` (`tests/rights.rs`).

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request as HttpRequest, StatusCode, header};
use common::{serve, until};
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt as _;
use zap::api::{Access, Config};
use zap::server::Host;
use zap::server::trees::Trees;
use zap_protocol::{
    ClientMessage, Hello, Level, ProposalId, Reply, Request, RequestId, Role, ServerMessage, TrustScope,
};

const OWNER: &str = "the-owner-token";
const FILE: &str = "src/main.zap";
const SDA: &str = "4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: sda }";

struct World {
    dir: PathBuf,
    host: Host,
    app: axum::Router,
}

impl World {
    fn new(name: &str) -> World {
        let dir = common::copy_example(name);
        // Nothing here is about the board, and a proposal says what it would cause: without one that is said at once.
        fs::remove_file(dir.join("src/main.pcb.zap")).unwrap();
        World::of(dir)
    }

    fn of(dir: PathBuf) -> World {
        let host = common::host(&dir);
        let trees = Trees::open(&dir, host.handle(), "127.0.0.1:1".parse().unwrap());
        let config = Config {
            access: Access {
                allowed_hosts: Vec::new(),
                token: Some(OWNER.to_owned()),
            },
            trees: Some(Arc::new(trees)),
            ..Config::default()
        };
        let app = zap::api::router_with(host.handle(), &config);
        World { dir, host, app }
    }

    async fn http(&self, token: &str, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let request = HttpRequest::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            // Who holds a token is who the token says.
            .header("x-zap-agent", "somebody-else")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    async fn issue(&self, order: Value) -> String {
        let (status, issued) = self
            .http(OWNER, Method::POST, "/api/participants", Some(order))
            .await;
        assert_eq!(status, StatusCode::OK, "{issued}");
        issued["token"].as_str().unwrap().to_owned()
    }

    fn text(&self) -> String {
        fs::read_to_string(self.dir.join(FILE)).unwrap()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn edit(from: &str, to: &str) -> Option<Value> {
    Some(json!({"path": FILE, "old_text": from, "new_text": to}))
}

fn code(value: &Value) -> &str {
    value["code"]
        .as_str()
        .unwrap_or_else(|| panic!("no code: {value}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn over_http_a_propose_token_only_proposes() {
    let w = World::new("rights-http");
    let before = w.text();
    let token = w.issue(json!({"name": "claude", "level": "propose"})).await;

    let (_, project) = w.http(&token, Method::GET, "/api/project", None).await;
    assert_eq!(project["you"], "claude", "the header does not rename the holder");
    let (status, done) = w
        .http(
            &token,
            Method::POST,
            "/api/edit",
            edit(
                "4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: sda }",
                "1kΩ ± 5%, package: Chip(I0402)) { a: v3, b: sda }",
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["changed_files"], json!([]));
    let id = done["proposal"].as_u64().unwrap();
    let operation = json!({"operations": [{"op": "set_argument", "instance": "r_scl", "param": "value", "value": "2.2kΩ ± 5%"}]});
    let (_, done) = w.http(&token, Method::POST, "/api/apply", Some(operation)).await;
    assert!(done["proposal"].is_u64(), "{done}");
    let (status, _) = w.http(&token, Method::POST, "/command/edit.undo", None).await;
    assert!(status.is_client_error());
    // There is no way to accept over HTTP at all.
    let accept = format!("/api/proposals/{id}/accept");
    let (status, _) = w.http(&token, Method::POST, &accept, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(w.text(), before);

    // Nor to trust a module; the owner's agent, too, only proposes a change of `[trust]`.
    let manifest = fs::read_to_string(w.dir.join("zap.toml")).unwrap();
    let trust = format!("[package]\n[trust]\n\"m.wasm\" = \"{}\"", "0".repeat(64));
    for token in [token.as_str(), OWNER] {
        let (status, _) = w.http(token, Method::POST, "/api/trust", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let edit = json!({"path": "zap.toml", "old_text": "[package]", "new_text": trust});
        let (_, done) = w.http(token, Method::POST, "/api/edit", Some(edit)).await;
        assert!(done["proposal"].is_u64(), "{done}");
    }
    assert_eq!(fs::read_to_string(w.dir.join("zap.toml")).unwrap(), manifest);

    // What only the owner may do.
    let order = json!({"name": "second", "level": "write"});
    for (method, uri, body) in [
        (Method::GET, "/api/participants", None),
        (Method::POST, "/api/participants", Some(order.clone())),
        (Method::DELETE, "/api/participants/claude", None),
        (Method::POST, "/api/agents", Some(order)),
        (Method::DELETE, "/api/agents/claude", None),
    ] {
        let (status, refused) = w.http(&token, method.clone(), uri, body).await;
        assert_eq!(
            (status, code(&refused)),
            (StatusCode::FORBIDDEN, "api.owner_only"),
            "{method} {uri}"
        );
    }
    let (_, known) = w.http(OWNER, Method::GET, "/api/participants", None).await;
    assert_eq!(known.as_array().unwrap().len(), 1);
    assert!(!known.to_string().contains(&token), "tokens are told once");

    // Only hashes are kept.
    let stored = fs::read_to_string(zap::server::state::file(&w.dir, "participants.json").unwrap()).unwrap();
    assert!(stored.contains("claude") && !stored.contains(&token) && !stored.contains(OWNER));
}

#[tokio::test(flavor = "multi_thread")]
async fn scopes_groups_and_levels_refuse_over_http() {
    let w = World::new("rights-scopes");
    let before = w.text();
    for (order, expected) in [
        (json!({"name": "reader", "level": "read"}), "session.read_only"),
        (
            json!({"name": "elsewhere", "level": "propose", "paths": ["src/power"]}),
            "session.path_not_allowed",
        ),
        (
            json!({"name": "annotator", "level": "propose", "groups": ["annotation"]}),
            "session.group_not_allowed",
        ),
    ] {
        let token = w.issue(order).await;
        let (status, refused) = w
            .http(
                &token,
                Method::POST,
                "/api/edit",
                edit(SDA, &SDA.replace("4.7", "1")),
            )
            .await;
        assert_eq!((status, code(&refused)), (StatusCode::FORBIDDEN, expected));
    }
    let (_, open) = w.http(OWNER, Method::GET, "/api/proposals", None).await;
    assert_eq!(open, json!([]));
    assert_eq!(w.text(), before);
    // Rights nobody can hold.
    for order in [
        json!({"name": "../x", "level": "propose"}),
        json!({"name": "bot", "level": "write"}),
        json!({"name": "bot", "level": "propose", "paths": ["../other"]}),
    ] {
        let (status, refused) = w
            .http(OWNER, Method::POST, "/api/participants", Some(order.clone()))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{order}: {refused}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_expired_and_revoked_tokens_open_nothing() {
    let w = World::new("rights-ended");
    let get = |token: String| {
        let w = &w;
        async move { w.http(&token, Method::GET, "/api/project", None).await.0 }
    };
    assert_eq!(get("zap_wrong".to_owned()).await, StatusCode::UNAUTHORIZED);
    // The clock counts whole seconds: with one, the next may begin before the token is used.
    let short = w
        .issue(json!({"name": "short", "level": "propose", "expires_in": 2}))
        .await;
    assert_eq!(get(short.clone()).await, StatusCode::OK);
    tokio::time::sleep(Duration::from_millis(3100)).await;
    assert_eq!(get(short).await, StatusCode::UNAUTHORIZED);
    let token = w.issue(json!({"name": "claude", "level": "propose"})).await;
    assert_eq!(get(token.clone()).await, StatusCode::OK);
    let (status, _) = w
        .http(OWNER, Method::DELETE, "/api/participants/claude", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(get(token).await, StatusCode::UNAUTHORIZED);
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn ask(socket: &mut Socket, id: u64, request: Request) -> ServerMessage {
    let id = RequestId(id);
    let text = zap_protocol::encode(&ClientMessage { id, request }).unwrap();
    socket.send(Message::Text(text.into())).await.unwrap();
    let answer = async {
        loop {
            let Message::Text(text) = socket.next().await.expect("open").expect("frame") else {
                continue;
            };
            let message = zap_protocol::decode_server(text.as_str()).unwrap();
            match &message {
                ServerMessage::Welcome { id: i, .. } | ServerMessage::Reply { id: i, .. } if *i == id => {
                    return message;
                }
                _ => {}
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(60), answer)
        .await
        .expect("in time")
}

#[tokio::test(flavor = "multi_thread")]
async fn over_a_websocket_the_token_says_who_it_is() {
    let w = World::new("rights-ws");
    let before = w.text();
    let token = w.issue(json!({"name": "claude", "level": "propose"})).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = w.app.clone();
    tokio::spawn(async move { axum::serve(listener, app).await });
    let url = format!("ws://{address}{}?token=", zap::server::ws::SESSION_PATH);
    let refused = tokio_tungstenite::connect_async(format!("{url}zap_wrong")).await;
    assert!(refused.is_err());
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("{url}{token}"))
        .await
        .unwrap();

    // It says it is a person who writes.
    let hello = Request::Hello(Hello::new("charlie", Role::Writer));
    let ServerMessage::Welcome { info, .. } = ask(&mut socket, 1, hello).await else {
        panic!("no welcome");
    };
    assert_eq!(info.you.name, "claude");
    assert!(!info.you.kind.is_human());
    assert_eq!(
        (info.you.role, info.you.rights.level),
        (Role::Viewer, Level::Propose)
    );

    for scope in [TrustScope::Project, TrustScope::Personal] {
        let modules = vec!["0".repeat(64)];
        let trust = ask(&mut socket, 3, Request::Trust { modules, scope }).await;
        let ServerMessage::Reply {
            reply: Reply::Failed { code, .. },
            ..
        } = trust
        else {
            panic!("{trust:?}");
        };
        assert_eq!(code, "session.human_only");
    }

    let (_, done) = w
        .http(
            &token,
            Method::POST,
            "/api/edit",
            edit(SDA, &SDA.replace("4.7", "1")),
        )
        .await;
    let proposal = ProposalId(done["proposal"].as_u64().unwrap());
    let accept = ask(&mut socket, 2, Request::Accept { proposal }).await;
    let ServerMessage::Reply {
        reply: Reply::Failed { code, .. },
        ..
    } = accept
    else {
        panic!("{accept:?}");
    };
    assert_eq!(code, "session.human_only");
    assert_eq!(w.text(), before);

    // Its connection ends with the token.
    w.http(OWNER, Method::DELETE, "/api/participants/claude", None)
        .await;
    let closed = async {
        while let Some(Ok(frame)) = socket.next().await {
            if matches!(frame, Message::Close(_)) {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), closed)
        .await
        .expect("the connection ends");
    let again = tokio_tungstenite::connect_async(format!("{url}{token}")).await;
    assert!(again.is_err());
}

impl World {
    async fn mcp(
        &self,
        token: &str,
        session: Option<&str>,
        body: Value,
    ) -> (StatusCode, Option<String>, String) {
        let mut request = HttpRequest::builder()
            .method(Method::POST)
            .uri(zap::api::mcp::MCP_PATH)
            .header(header::HOST, "127.0.0.1:1")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream");
        if let Some(session) = session {
            request = request.header("mcp-session-id", session);
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let id = response.headers().get("mcp-session-id");
        let id = id.map(|v| v.to_str().unwrap().to_owned());
        let read = axum::body::to_bytes(response.into_body(), usize::MAX);
        let bytes = tokio::time::timeout(Duration::from_secs(60), read)
            .await
            .unwrap()
            .unwrap();
        (status, id, String::from_utf8_lossy(&bytes).into_owned())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn over_mcp_a_propose_token_only_proposes_and_sessions_are_not_shared() {
    let w = World::new("rights-mcp");
    let before = w.text();
    let claude = w.issue(json!({"name": "claude", "level": "propose"})).await;
    let other = w.issue(json!({"name": "other", "level": "read"})).await;
    let init = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "charlie", "version": "1"}}
    });
    let (status, session, text) = w.mcp(&claude, None, init.clone()).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let session = session.unwrap();
    let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    w.mcp(&claude, Some(&session), ready).await;
    let call = |id: u64, name: &str, arguments: Value| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}});
    let edit = json!({"changes": [edit(SDA, &SDA.replace("4.7", "1"))]});
    let (_, _, text) = w
        .mcp(&claude, Some(&session), call(2, "edit_text", edit.clone()))
        .await;
    assert!(text.contains("proposal"), "{text}");
    let (_, _, text) = w
        .mcp(&claude, Some(&session), call(3, "get_project", json!({})))
        .await;
    assert!(
        text.contains(r#"\"you\":\"claude\""#) || text.contains(r#"\"you\": \"claude\""#),
        "{text}"
    );
    let list = json!({"jsonrpc": "2.0", "id": 4, "method": "tools/list"});
    let (_, _, tools) = w.mcp(&claude, Some(&session), list).await;
    assert!(
        tools.contains("withdraw") && !tools.contains("accept_proposal"),
        "{tools}"
    );

    for token in [other.as_str(), OWNER] {
        let (status, _, text) = w
            .mcp(token, Some(&session), call(5, "edit_text", edit.clone()))
            .await;
        assert!(status.is_client_error(), "{status}: {text}");
    }
    let (status, _, _) = w
        .mcp("zap_wrong", Some(&session), call(6, "get_project", json!({})))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // An agent with the owner token is still an agent.
    let (_, session, _) = w.mcp(OWNER, None, init).await;
    let session = session.unwrap();
    let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    w.mcp(OWNER, Some(&session), ready).await;
    let (_, _, text) = w.mcp(OWNER, Some(&session), call(7, "edit_text", edit)).await;
    assert!(text.contains("proposal"), "{text}");
    assert_eq!(w.text(), before);
    drop(w.host.handle());
}

// ---- working trees, with the program itself -----------------------------------------------------------------------

fn zap(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_zap"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// The answer of the running server of `dir` to its owner.
fn owner_asks(dir: &Path, path: &str) -> Value {
    let running = zap::server::running(dir).unwrap();
    let url = format!("http://{}{path}", running.address);
    let mut answer = ureq::get(&url)
        .header("authorization", format!("Bearer {}", running.token.unwrap()))
        .call()
        .unwrap();
    serde_json::from_str(&answer.body_mut().read_to_string().unwrap()).unwrap()
}

/// A file below `dir` that contains `secret`, `.git` included.
fn found(dir: &Path, secret: &str) -> Option<PathBuf> {
    fs::read_dir(dir).unwrap().flatten().find_map(|entry| {
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            return found(&path, secret);
        }
        let bytes = fs::read(&path).unwrap_or_default();
        let has = bytes.windows(secret.len()).any(|w| w == secret.as_bytes());
        has.then_some(path)
    })
}

fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[cfg(unix)]
#[test]
fn a_project_below_the_root_of_its_repository_gets_a_worktree_too() {
    let repository = common::copy_example("rights-below").canonicalize().unwrap();
    let dir = repository.join("boards/sensor");
    fs::create_dir_all(&dir).unwrap();
    for name in ["src", "zap.toml"] {
        fs::rename(repository.join(name), dir.join(name)).unwrap();
    }
    git(&repository, &["init", "--quiet"]);
    git(&repository, &["add", "."]);
    git(&repository, &["commit", "--quiet", "-m", "start"]);
    let server = serve(&dir);
    let path = dir.to_str().unwrap();
    let started = zap(&["agent", "start", path, "--name", "claude"]);
    assert!(started.status.success(), "{}", said(&started));
    let tree = dir.join(".zap/agents/claude/boards/sensor");
    assert!(
        said(&started).contains(&format!("worktree {}\n", tree.display())),
        "{}",
        said(&started)
    );
    let text = fs::read_to_string(tree.join(FILE)).unwrap();
    fs::write(tree.join(FILE), text.replace(SDA, &SDA.replace("4.7", "1"))).unwrap();
    until("a proposal", || {
        let open = owner_asks(&dir, "/api/proposals");
        (open.as_array().unwrap().len() == 1).then_some(())
    });
    assert_eq!(fs::read_to_string(dir.join(FILE)).unwrap(), text);
    // All of it is in the proposal: nothing is lost.
    let stopped = zap(&["agent", "stop", path, "--name", "claude"]);
    assert!(stopped.status.success(), "{}", said(&stopped));
    assert_eq!(owner_asks(&dir, "/api/proposals").as_array().unwrap().len(), 1);
    drop(server);
    let _ = fs::remove_dir_all(&repository);
}

#[cfg(unix)]
#[test]
fn an_agent_in_its_own_worktree_produces_only_proposals() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = common::copy_example("rights-tree").canonicalize().unwrap();
    let path = dir.to_str().unwrap();
    // Without a server there is nobody to ask.
    let output = zap(&["agent", "start", path, "--name", "claude"]);
    assert!(
        !output.status.success() && said(&output).contains("zap edit"),
        "{}",
        said(&output)
    );

    git(&dir, &["init", "--quiet"]);
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "--quiet", "-m", "start"]);
    let server = serve(&dir);
    let owner = zap::server::running(&dir).unwrap().token.unwrap();
    let before = fs::read_to_string(dir.join(FILE)).unwrap();

    let output = zap(&["agent", "start", path, "--name", "claude"]);
    assert!(output.status.success(), "{}", said(&output));
    let printed = said(&output);
    let tree = dir.join(".zap/agents/claude");
    assert!(printed.contains(tree.to_str().unwrap()), "{printed}");
    let token = printed.split_whitespace().last().unwrap().to_owned();
    assert!(!printed.contains(&owner));

    // The tree starts as the session and has the agent's token, not the owner's.
    assert_eq!(fs::read_to_string(tree.join(FILE)).unwrap(), before);
    let marker = zap::server::server_file(&tree).unwrap();
    assert_eq!(fs::metadata(&marker).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(fs::read_to_string(&marker).unwrap().contains(&token));
    assert_eq!(found(&tree, &owner), None);
    assert_eq!(found(&dir.join(".git"), &owner), None);
    assert_eq!(git(&dir, &["status", "--porcelain"]), "");
    let stored = fs::read_to_string(zap::server::state::file(&dir, "participants.json").unwrap()).unwrap();
    assert!(!stored.contains(&token) && !stored.contains(&owner));

    // An edit there is a proposal here.
    fs::write(tree.join(FILE), before.replace(SDA, &SDA.replace("4.7", "1"))).unwrap();
    let proposals = until("a proposal", || {
        let open = owner_asks(&dir, "/api/proposals");
        (open.as_array().unwrap().len() == 1).then_some(open)
    });
    assert_eq!(proposals[0]["transaction"]["author"], "claude", "{proposals}");
    assert_eq!(fs::read_to_string(dir.join(FILE)).unwrap(), before);

    // A link is not followed, whatever it leads to.
    fs::write(dir.join("secret.txt"), "component Stolen() { }\n").unwrap();
    std::os::unix::fs::symlink(dir.join("secret.txt"), tree.join("src/stolen.zap")).unwrap();
    let status = until("the refusal", || {
        let text = fs::read_to_string(tree.join(".zap/status.json")).ok()?;
        text.contains("src/stolen.zap").then_some(text)
    });
    assert!(!status.contains("Stolen {}"));
    assert!(!owner_asks(&dir, "/api/proposals").to_string().contains("Stolen"));
    assert!(!dir.join("src/stolen.zap").exists());
    fs::remove_file(tree.join("src/stolen.zap")).unwrap();

    // The owner's commands do not run there.
    let there = tree.to_str().unwrap();
    for args in [
        vec!["edit", there, "--listen", "127.0.0.1:0"],
        vec!["export", there],
        vec!["release", "v1", "--project", there],
    ] {
        let output = zap(&args);
        assert!(!output.status.success(), "{args:?}");
        assert!(
            said(&output).contains("worktree of an agent"),
            "{args:?}: {}",
            said(&output)
        );
    }
    // A release has the names of people under it, whatever the agent has a key for.
    let output = zap(&["release", "v1", "--project", there, "--approve", "layout"]);
    assert!(
        !output.status.success() && said(&output).contains("only a person approves a release"),
        "{}",
        said(&output)
    );
    // Nor does the agent start another one with its token.
    let output = zap(&["agent", "start", there, "--name", "more"]);
    assert!(
        !output.status.success() && said(&output).contains("api.owner_only"),
        "{}",
        said(&output)
    );

    // The server comes back: the same token and tree, and the tree is followed again.
    drop(server);
    let server = serve(&dir);
    let running = zap::server::running(&tree).expect("the tree knows the new address");
    assert_eq!(running.token.as_deref(), Some(token.as_str()));
    let known = owner_asks(&dir, "/api/participants");
    assert_eq!(known[0]["name"], "claude", "{known}");
    let owner = zap::server::running(&dir).unwrap().token.unwrap();
    assert_eq!(found(&tree, &owner), None);
    until("the proposal again", || {
        let open = owner_asks(&dir, "/api/proposals");
        open.to_string().contains("claude").then_some(())
    });

    // What only the tree has is not thrown away unasked.
    fs::write(tree.join("notes.txt"), "mine\n").unwrap();
    let output = zap(&["agent", "stop", path, "--name", "claude"]);
    assert!(
        !output.status.success() && said(&output).contains("notes.txt"),
        "{}",
        said(&output)
    );
    assert!(tree.exists());
    let output = zap(&["agent", "stop", path, "--name", "claude", "--force"]);
    assert!(output.status.success(), "{}", said(&output));
    assert!(!tree.exists());
    assert_eq!(
        git(&dir, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        1
    );
    assert_eq!(owner_asks(&dir, "/api/participants"), json!([]));
    assert_eq!(fs::read_to_string(dir.join(FILE)).unwrap(), before);
    drop(server);
    let _ = fs::remove_dir_all(&dir);
}

/// The outline 5 mm wider than that of the project, as mechanical design would send it.
fn wider(dir: &Path) -> Vec<u8> {
    let args = ["export", "--idx", "out/ours.idx"].map(str::to_owned);
    let run = common::zap(dir, &args);
    assert_eq!(run.code, 0, "{}", run.err);
    let mut board = zap_io::idx::read(&fs::read(dir.join("out/ours.idx")).unwrap())
        .unwrap()
        .board;
    let outline = board.outline.take().unwrap().shape().unwrap();
    let around = outline.bbox().unwrap();
    let max = zap_base::num::Point2::new(zap_base::num::Nm(around.max.x.0 + 5_000_000), around.max.y);
    let outline = zap_geom::poly::Shape::rect(around.min, max).unwrap();
    board.outline = zap_geom::mech::exchange::Contour::of(&outline).into_iter().next();
    zap_io::idx::baseline(&board, &zap_io::idx::Options::default()).into_bytes()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_from_mechanical_design_is_only_ever_proposed() {
    let main = "use std::units::*
use std::electrical::Net
use std::package::*
use std::passive::Resistor

board Main() {
  net a
  net b
  let t = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: a, b: b }
}
";
    let files = [
        ("zap.toml", "[package]\nname = \"node\"\n"),
        ("src/main.zap", main),
        (
            "src/main.pcb.zap",
            "board_outline(rect(40mm, 30mm))\nplace(t, at: (5mm, 5mm))\n",
        ),
    ];
    let w = World::of(common::project("rights-exchange", &files));
    // The solvers may keep their results, which is no change of the design.
    let sources = |w: &World| {
        let mut files = zap::server::load_dir(&w.dir).unwrap();
        files.retain(|(path, _)| !path.starts_with("zap.lock/"));
        files
    };
    let before = sources(&w);
    let data = zap_protocol::FileData(wider(&w.dir));
    let order = json!({"data": data, "name": "case.idx"});
    let uri = "/command/design.import_board";
    // The owner's program, too: whoever sends it, a person decides.
    let agent = w.issue(json!({"name": "claude", "level": "propose"})).await;
    for token in [agent.as_str(), OWNER] {
        let (status, done) = w.http(token, Method::POST, uri, Some(order.clone())).await;
        assert_eq!(status, StatusCode::OK, "{done}");
        assert!(done["proposal"].is_u64(), "{done}");
    }
    let (_, open) = w.http(OWNER, Method::GET, "/api/proposals", None).await;
    assert_eq!(open.as_array().unwrap().len(), 2, "{open}");
    assert!(
        open.to_string()
            .contains("mechanical design (case.idx) changes the outline"),
        "{open}"
    );

    for (rights, expected) in [
        (json!({"name": "reader", "level": "read"}), "session.read_only"),
        (
            json!({"name": "elsewhere", "level": "propose", "paths": ["src/power"]}),
            "session.path_not_allowed",
        ),
        (
            json!({"name": "annotator", "level": "propose", "groups": ["annotation"]}),
            "session.group_not_allowed",
        ),
    ] {
        let token = w.issue(rights).await;
        let (status, refused) = w.http(&token, Method::POST, uri, Some(order.clone())).await;
        assert_eq!((status, code(&refused)), (StatusCode::FORBIDDEN, expected));
    }
    for outside in ["../case.idx", "/etc/passwd", "mech/none.idx"] {
        let (status, refused) = w
            .http(&agent, Method::POST, uri, Some(json!({"path": outside})))
            .await;
        assert!(status.is_client_error(), "{refused}");
        assert_eq!(code(&refused), "session.unreadable", "{refused}");
    }
    // Larger than a session takes, but not than a message may be.
    let large = zap_protocol::FileData(vec![b' '; zap_protocol::drawing::MAX_FILE + 1]);
    let (status, refused) = w
        .http(&agent, Method::POST, uri, Some(json!({"data": large})))
        .await;
    assert!(status.is_client_error());
    assert_eq!(code(&refused), "session.bad_file", "{refused}");
    assert_eq!(sources(&w), before);
}
