// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `zap edit --web`: the web client is served to a browser that opened a one-time link, and pages of no other
//! origin reach the session.

use crate::common;

use std::fs;
use std::io::{BufRead as _, BufReader};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, Response, StatusCode, header};
use tokio_tungstenite::tungstenite;
use tower::ServiceExt as _;
use tungstenite::client::IntoClientRequest as _;
use zap::api::login::Logins;
use zap::api::web::{Assets, LINKS_PATH, Web};
use zap::api::{Access, Config};

const TOKEN: &str = "s3cret";

/// A stand-in for the trunk output, with a file outside of it that must not be served.
fn ui(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-ui-{}", std::process::id()));
    fs::create_dir_all(dir.join("dist")).unwrap();
    fs::write(dir.join("dist/index.html"), "<title>client</title>").unwrap();
    fs::write(dir.join("dist/zap-web_bg.wasm"), b"\0asm").unwrap();
    fs::write(dir.join("outside.txt"), "outside").unwrap();
    dir.join("dist")
}

fn app(name: &str, address: SocketAddr, hosts: &[&str]) -> (zap::server::Host, axum::Router, Arc<Web>) {
    let host = common::host(&common::copy_example(name));
    let hosts: Vec<String> = hosts.iter().map(|h| (*h).to_owned()).collect();
    let web = Arc::new(Web {
        assets: Assets::dir(&ui(name)).unwrap(),
        logins: Logins::new(address, &hosts),
    });
    let mut allowed_hosts = hosts;
    allowed_hosts.push(address.to_string());
    let config = Config {
        access: Access {
            allowed_hosts,
            token: Some(TOKEN.to_owned()),
        },
        web: Some(Arc::clone(&web)),
        ..Config::default()
    };
    let app = zap::api::router_with(host.handle(), &config);
    (host, app, web)
}

fn get(uri: &str, host: &str) -> axum::http::request::Builder {
    Request::builder().uri(uri).header(header::HOST, host)
}

async fn send(app: &axum::Router, request: axum::http::request::Builder) -> Response<Body> {
    app.clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

/// Opens a new link and returns the cookie (`name=value`).
async fn log_in(app: &axum::Router, web: &Web, host: &str) -> String {
    let link = web.logins.links().unwrap().remove(0);
    let query = link.split_once('?').unwrap().1;
    let response = send(app, get(&format!("/?{query}"), host)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    cookie.split(';').next().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_client_is_served_to_a_logged_in_browser_only() {
    let address: SocketAddr = "127.0.0.1:7461".parse().unwrap();
    let (_host, app, web) = app("web-assets", address, &[]);
    let at = "127.0.0.1:7461";
    for path in ["/", "/zap-web_bg.wasm", "/session", "/api/project"] {
        let response = send(&app, get(path, at)).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
    let cookie = log_in(&app, &web, at).await;
    for (path, kind) in [
        ("/", "text/html; charset=utf-8"),
        ("/?view=board", "text/html; charset=utf-8"),
        ("/zap-web_bg.wasm", "application/wasm"),
        ("/api/project", "application/json"),
    ] {
        let response = send(&app, get(path, at).header(header::COOKIE, &cookie)).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(response.headers()[header::CONTENT_TYPE], kind, "{path}");
    }
    for path in [
        "/../outside.txt",
        "/%2e%2e/outside.txt",
        "/..%2foutside.txt",
        "/nothing.js",
    ] {
        let response = send(&app, get(path, at).header(header::COOKIE, &cookie)).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
    // The host list holds with the cookie as well.
    let response = send(&app, get("/", "attacker.example").header(header::COOKIE, &cookie)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread")]
async fn new_links_need_the_token() {
    let address: SocketAddr = "127.0.0.1:7461".parse().unwrap();
    let (_host, app, _web) = app("web-links", address, &["box.example.ts.net"]);
    let post = || get(LINKS_PATH, "127.0.0.1:7461").method("POST");
    assert_eq!(send(&app, post()).await.status(), StatusCode::UNAUTHORIZED);
    let response = send(
        &app,
        post().header(header::AUTHORIZATION, format!("Bearer {TOKEN}")),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 10_000).await.unwrap();
    let links: Vec<String> = serde_json::from_slice(&body).unwrap();
    assert!(links[0].starts_with("http://127.0.0.1:7461/?t="), "{links:?}");
    assert!(
        links[1].starts_with("https://box.example.ts.net/?t="),
        "{links:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_other_origin_connects() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (_host, app, web) = app("web-origin", address, &["box.example.ts.net"]);
    let own = address.to_string();
    let cookie = log_in(&app, &web, &own).await;
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await });

    // The status the handshake is refused with, `None` when it connects.
    let connect = async |headers: &[(&'static str, &str)]| {
        let mut request = format!("ws://{address}/session").into_client_request().unwrap();
        for (name, value) in headers {
            request.headers_mut().insert(*name, value.parse().unwrap());
        }
        match tokio_tungstenite::connect_async(request).await {
            Ok(_) => None,
            Err(tungstenite::Error::Http(response)) => Some(response.status().as_u16()),
            Err(error) => panic!("{error}"),
        }
    };
    let cookie = cookie.as_str();
    let page = format!("http://{own}");
    assert_eq!(connect(&[("origin", &page), ("cookie", cookie)]).await, None);
    assert_eq!(connect(&[("origin", &page)]).await, Some(401));
    for other in [
        "http://127.0.0.1:1",
        "http://evil.example",
        "https://evil.example",
        "null",
    ] {
        let refused = connect(&[("origin", other), ("cookie", cookie)]).await;
        assert_eq!(refused, Some(403), "{other}");
    }
    // Under the allowed name behind a TLS proxy.
    let proxied = |origin: &'static str| {
        [
            ("host", "box.example.ts.net"),
            ("x-forwarded-proto", "https"),
            ("origin", origin),
            ("cookie", cookie),
        ]
    };
    assert_eq!(connect(&proxied("https://box.example.ts.net")).await, None);
    assert_eq!(connect(&proxied("https://evil.example")).await, Some(403));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_token_a_page_of_another_origin_is_refused_too() {
    let host = common::host(&common::copy_example("web-plain-origin"));
    let app = zap::api::router(host.handle());
    let request = |origin: &str| get("/api/project", "127.0.0.1:7461").header(header::ORIGIN, origin);
    let refused = send(&app, request("http://evil.example")).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let own = send(&app, request("http://127.0.0.1:7461")).await;
    assert_eq!(own.status(), StatusCode::OK);
}

/// Stops the program when a test ends, also by a failure.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn zap_edit(dir: &Path, more: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zap"));
    command
        .arg("edit")
        .arg(dir)
        .args(["--web", "--no-open", "--listen", "127.0.0.1:0"])
        .args(more)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

fn link(line: &str) -> Option<&str> {
    line.split_whitespace().find(|word| word.contains("/?t="))
}

#[test]
fn the_command_prints_links_and_a_second_run_asks_the_first_for_new_ones() {
    let dir = common::copy_example("web-command");
    let dist = ui("web-command");
    let mut child = zap_edit(&dir, &["--ui", dist.to_str().unwrap()]).spawn().unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let running = Running(child);
    let mut first = None;
    // The last line of the announcement; the server file is there right after it.
    for line in lines.by_ref() {
        let line = line.unwrap();
        first = first.or_else(|| link(&line).map(str::to_owned));
        if line.starts_with("agents:") {
            break;
        }
    }
    let first = first.expect("a link");
    let marker = zap::server::server_file(&dir).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while zap::server::running(&dir).is_none() {
        assert!(std::time::Instant::now() < deadline, "no {}", marker.display());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&marker).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // Who writes `zap.lock` is nobody's secret; everything else is beside the project.
    let mut there: Vec<_> = fs::read_dir(dir.join(".zap"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    there.sort();
    assert_eq!(there, [".gitignore", "lock"]);
    let info: zap::server::ServerInfo = serde_json::from_str(&fs::read_to_string(&marker).unwrap()).unwrap();
    assert_eq!(info.pid, running.0.id());
    assert_eq!(info.protocol, zap_protocol::PROTOCOL_VERSION);
    assert!(info.token.is_some());

    let output = zap_edit(&dir, &[]).output().unwrap();
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{text}");
    let second = text.lines().find_map(link).expect("a second link");
    assert_ne!(first, second);
    let (base, _) = first.split_once('?').unwrap();
    assert!(second.starts_with(base), "{second} at {base}");
}

#[test]
fn a_directory_without_the_client_is_refused() {
    let dir = common::copy_example("web-no-client");
    let output = zap_edit(&dir, &["--ui", "."]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("trunk build"), "{text}");
}
