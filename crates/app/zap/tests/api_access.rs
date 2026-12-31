// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Who may reach the editor server (`zap edit --token --allow-host`) and what one request may cost.

use crate::common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use tower::ServiceExt as _;
use zap::api::{Access, Config};

async fn status(app: &axum::Router, request: Request<Body>) -> StatusCode {
    app.clone().oneshot(request).await.unwrap().status()
}

fn get(uri: &str) -> axum::http::request::Builder {
    Request::builder().uri(uri).header("x-zap-agent", "claude")
}

fn mcp_initialize() -> Body {
    Body::from(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
    )
}

fn mcp(host: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(zap::api::mcp::MCP_PATH)
        .header(header::HOST, host)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .body(mcp_initialize())
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_token_only_loopback_and_named_hosts_pass() {
    let dir = common::copy_example("access-hosts");
    let host = common::host(&dir);
    let config = Config {
        access: Access {
            allowed_hosts: vec!["box.lan".to_owned()],
            token: None,
        },
        ..Config::default()
    };
    let app = zap::api::router_with(host.handle(), &config);
    for (name, expected) in [
        ("127.0.0.1:7461", StatusCode::OK),
        ("localhost", StatusCode::OK),
        ("box.lan:7461", StatusCode::OK),
        ("attacker.example", StatusCode::FORBIDDEN),
        ("attacker.example:7461", StatusCode::FORBIDDEN),
    ] {
        let request = get("/api/project")
            .header(header::HOST, name)
            .body(Body::empty())
            .unwrap();
        assert_eq!(status(&app, request).await, expected, "{name}");
    }
    // The WebSocket and MCP are behind the same check.
    let ws = get(zap::server::ws::SESSION_PATH)
        .header(header::HOST, "attacker.example")
        .body(Body::empty())
        .unwrap();
    assert_eq!(status(&app, ws).await, StatusCode::FORBIDDEN);
    assert_eq!(status(&app, mcp("attacker.example")).await, StatusCode::FORBIDDEN);
    assert_eq!(status(&app, mcp("box.lan")).await, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn with_a_token_every_route_needs_it_and_any_host_passes() {
    let dir = common::copy_example("access-token");
    let host = common::host(&dir);
    let config = Config {
        access: Access {
            allowed_hosts: Vec::new(),
            token: Some("s3cret".to_owned()),
        },
        ..Config::default()
    };
    let app = zap::api::router_with(host.handle(), &config);
    let plain = get("/api/project")
        .header(header::HOST, "box.example")
        .body(Body::empty())
        .unwrap();
    assert_eq!(status(&app, plain).await, StatusCode::UNAUTHORIZED);
    let wrong = get("/api/project")
        .header(header::AUTHORIZATION, "Bearer nope")
        .body(Body::empty())
        .unwrap();
    assert_eq!(status(&app, wrong).await, StatusCode::UNAUTHORIZED);
    let bearer = get("/api/project")
        .header(header::HOST, "box.example")
        .header(header::AUTHORIZATION, "Bearer s3cret")
        .body(Body::empty())
        .unwrap();
    assert_eq!(status(&app, bearer).await, StatusCode::OK);
    let query = get("/api/project?token=s3cret").body(Body::empty()).unwrap();
    assert_eq!(status(&app, query).await, StatusCode::OK);
    assert_eq!(status(&app, mcp("box.example")).await, StatusCode::UNAUTHORIZED);
    let mut authorized = mcp("box.example");
    authorized
        .headers_mut()
        .insert(header::AUTHORIZATION, "Bearer s3cret".parse().unwrap());
    assert_eq!(status(&app, authorized).await, StatusCode::OK);

    // Over a socket: the WebSocket refuses the upgrade without the token and accepts `?token=`.
    let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await });
    let url = format!(
        "ws://127.0.0.1:{}{}",
        address.port(),
        zap::server::ws::SESSION_PATH
    );
    match tokio_tungstenite::connect_async(url.as_str()).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
            assert_eq!(response.status(), 401);
        }
        other => panic!("connected without the token: {:?}", other.map(|_| ())),
    }
    tokio_tungstenite::connect_async(format!("{url}?token=s3cret").as_str())
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn requests_are_bounded() {
    let dir = common::copy_example("access-limits");
    let host = common::host(&dir);
    let app = zap::api::router(host.handle());
    // A body over the limit.
    let big = "x".repeat(zap::api::http::MAX_BODY_BYTES + 1);
    let request = Request::builder()
        .method("POST")
        .uri("/api/edit")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(format!(
            "{{\"path\":\"src/main.zap\",\"text\":\"{big}\"}}"
        )))
        .unwrap();
    assert_eq!(status(&app, request).await, StatusCode::PAYLOAD_TOO_LARGE);
    // An agent name over the limit.
    let long = "a".repeat(zap::api::agent::MAX_AGENT_NAME + 1);
    let request = Request::builder()
        .uri("/api/project")
        .header("x-zap-agent", long)
        .body(Body::empty())
        .unwrap();
    assert_eq!(status(&app, request).await, StatusCode::BAD_REQUEST);
    // More agents than the API keeps.
    for i in 0..zap::api::agent::MAX_AGENTS {
        let request = Request::builder()
            .uri("/api/files")
            .header("x-zap-agent", format!("bot{i}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(status(&app, request).await, StatusCode::OK, "bot{i}");
    }
    let request = Request::builder()
        .uri("/api/files")
        .header("x-zap-agent", "one-too-many")
        .body(Body::empty())
        .unwrap();
    assert_eq!(status(&app, request).await, StatusCode::TOO_MANY_REQUESTS);
    // A known agent still works.
    let request = Request::builder()
        .uri("/api/files")
        .header("x-zap-agent", "bot0")
        .body(Body::empty())
        .unwrap();
    assert_eq!(status(&app, request).await, StatusCode::OK);
}
