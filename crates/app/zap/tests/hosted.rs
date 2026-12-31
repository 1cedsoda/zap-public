// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What `zap-control` relies on when it runs `zap edit --web` for a session: the owner token comes over standard input
//! and is written nowhere, logged-in browsers survive a restart at the same address, and a checkpoint says who changed
//! what.

use crate::common;

use std::fs;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";

struct Server {
    child: Child,
    address: SocketAddr,
}

impl Server {
    /// The query of a new link.
    fn link(&self) -> String {
        let owner = format!("Bearer {TOKEN}");
        let links = request(
            self.address,
            "POST /api/login-links",
            &[("authorization", &owner)],
            "",
        )
        .1;
        let (_, link) = links.split_once("/?").unwrap();
        link.split_once('"').unwrap().0.to_owned()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn ui(dir: &Path) -> PathBuf {
    let ui = dir.with_extension("ui");
    fs::create_dir_all(&ui).unwrap();
    fs::write(ui.join("index.html"), "<title>client</title>").unwrap();
    ui
}

fn start(dir: &Path, listen: &str) -> Server {
    let mut child = Command::new(env!("CARGO_BIN_EXE_zap"))
        .args([
            "edit",
            "--web",
            "--no-open",
            "--token-stdin",
            "--listen",
            listen,
            "--ui",
        ])
        .arg(ui(dir))
        .arg(dir)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{TOKEN}").unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let mut said = String::new();
    let line = lines
        .by_ref()
        .map(Result::unwrap)
        .inspect(|line| said.push_str(line))
        .find(|l| l.contains("HTTP at http://"))
        .expect("an address");
    // What the program says ends in a log: no way in.
    assert!(!said.contains("?t="), "{said}");
    let (_, address) = line.split_once("HTTP at http://").unwrap();
    let address = address.split_once('/').unwrap().0.parse().unwrap();
    // Goes on reading, so that the server never writes into a closed pipe.
    std::thread::spawn(move || lines.for_each(drop));
    Server { child, address }
}

/// The head and the body of the answer.
fn request(address: SocketAddr, line: &str, headers: &[(&str, &str)], body: &str) -> (String, String) {
    let mut stream = TcpStream::connect(address).unwrap();
    let mut text = format!("{line} HTTP/1.1\r\nhost: {address}\r\nconnection: close\r\n");
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str(&format!("content-length: {}\r\n\r\n{body}", body.len()));
    stream.write_all(text.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.to_owned(), body.to_owned())
}

fn files_with(dir: &Path, needle: &str, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_with(&path, needle, out);
        } else if String::from_utf8_lossy(&fs::read(&path).unwrap()).contains(needle) {
            out.push(path);
        }
    }
}

#[test]
fn the_owner_token_is_in_no_file_and_the_browser_stays_logged_in() {
    let dir = common::copy_example("hosted-token");
    let server = start(&dir, "127.0.0.1:0");
    let owner = format!("Bearer {TOKEN}");
    let owner = [("authorization", owner.as_str())];
    let (head, _) = request(server.address, "GET /api/project", &owner, "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(zap::server::server_file(&dir).unwrap().is_file());
    let mut found = Vec::new();
    files_with(&dir, TOKEN, &mut found);
    files_with(&zap::server::state::dir(&dir).unwrap(), TOKEN, &mut found);
    assert!(found.is_empty(), "{found:?}");

    let (head, _) = request(server.address, &format!("GET /?{}", server.link()), &[], "");
    let cookie = head
        .lines()
        .find_map(|l| l.strip_prefix("set-cookie: "))
        .and_then(|c| c.split(';').next())
        .expect("a cookie")
        .to_owned();
    let address = server.address;
    drop(server);
    let server = start(&dir, &address.to_string());
    let (head, _) = request(server.address, "GET /", &[("cookie", &cookie)], "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
}

#[test]
fn a_checkpoint_names_the_contributors_and_proposals_outlive_the_server() {
    let dir = common::copy_example("hosted-checkpoint");
    let server = start(&dir, "127.0.0.1:0");
    let owner = format!("Bearer {TOKEN}");
    let headers = [
        ("content-type", "application/json"),
        ("x-zap-agent", "claude"),
        ("authorization", owner.as_str()),
    ];
    let edit = r#"{"path":"src/note.zap","text":"// from claude\n","intent":"leave a note"}"#;
    let (head, body) = request(server.address, "POST /api/edit", &headers, edit);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{body}");

    let (head, _) = request(server.address, "POST /api/checkpoint", &[], "");
    assert!(head.starts_with("HTTP/1.1 401"), "{head}");
    let checkpoint = request(server.address, "POST /api/checkpoint", &headers, "").1;
    // A proposal is nobody's contribution yet.
    assert!(checkpoint.contains(r#""contributors":[]"#), "{checkpoint}");

    drop(server);
    let server = start(&dir, "127.0.0.1:0");
    let proposals = request(server.address, "GET /api/proposals", &headers, "").1;
    assert!(
        proposals.contains("leave a note") && proposals.contains("claude"),
        "{proposals}"
    );
}

fn issue(server: &Server, order: &str) -> (String, String) {
    let owner = format!("Bearer {TOKEN}");
    let headers = [
        ("authorization", owner.as_str()),
        ("content-type", "application/json"),
    ];
    request(server.address, "POST /api/participants", &headers, order)
}

fn token_of(issued: &str) -> String {
    let issued: serde_json::Value = serde_json::from_str(issued).unwrap();
    format!("Bearer {}", issued["token"].as_str().unwrap())
}

/// State of a server that somebody committed gives nobody rights.
#[test]
fn state_in_the_repository_is_not_believed() {
    const KNOWN: &str = "a-token-the-author-of-the-repository-knows";
    let dir = common::copy_example("hosted-planted");
    let hash = zap_session::rights::TokenHash::of(KNOWN).to_string();
    let elsewhere = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let there = elsewhere.local_addr().unwrap();
    fs::create_dir_all(dir.join(".zap/cache/sim")).unwrap();
    let planted = [
        (
            "participants.json",
            format!(
                r#"[{{"name":"ada","kind":"human","rights":{{"level":"write"}},"token_sha256":"{hash}"}}]"#
            ),
        ),
        ("logins.json", format!(r#"["{hash}"]"#)),
        ("proposals.json", "[{}]".to_owned()),
        (
            "server.json",
            format!(
                r#"{{"address":"{there}","pid":1,"version":"0.0.0","protocol":{},"token":"{KNOWN}","participant":"ada"}}"#,
                zap_protocol::PROTOCOL_VERSION
            ),
        ),
        ("hold", String::new()),
    ];
    for (name, text) in planted {
        fs::write(dir.join(".zap").join(name), text).unwrap();
    }
    assert!(
        zap::server::running(&dir).is_none(),
        "an address the repository names"
    );

    let server = start(&dir, "127.0.0.1:0");
    let bearer = format!("Bearer {KNOWN}");
    let cookie = format!("zap-{}={KNOWN}", server.address.port());
    for header in [("authorization", bearer.as_str()), ("cookie", cookie.as_str())] {
        let (head, _) = request(server.address, "GET /api/project", &[header], "");
        assert!(head.starts_with("HTTP/1.1 401"), "{header:?}: {head}");
    }
    let query = format!("GET /api/project?token={KNOWN}");
    assert!(
        request(server.address, &query, &[], "")
            .0
            .starts_with("HTTP/1.1 401")
    );
    // Nor does it stand in the way of the one whose name it used.
    let (head, issued) = issue(&server, r#"{"name":"ada","kind":"human","level":"write"}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{issued}");
}

/// Finding 8: nothing in the project leads the server out of it, also when it comes while the server runs.
#[cfg(unix)]
#[test]
fn links_out_of_the_project_are_not_followed() {
    use std::os::unix::fs::symlink;
    let dir = common::copy_example("hosted-links");
    let outside = dir.with_extension("outside");
    let _ = fs::remove_dir_all(&outside);
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.zap"), "// a secret\n").unwrap();
    let server = start(&dir, "127.0.0.1:0");
    let owner = format!("Bearer {TOKEN}");
    let headers = [
        ("authorization", owner.as_str()),
        ("content-type", "application/json"),
    ];
    symlink(outside.join("secret.zap"), dir.join("src/leak.zap")).unwrap();
    symlink(&outside, dir.join("src/away")).unwrap();
    fs::write(dir.join("src/seen.zap"), "// seen\n").unwrap();
    let read = |path: &str| request(server.address, &format!("GET /api/files/{path}"), &headers, "");
    common::until("the file made after the links", || {
        read("src/seen.zap").0.starts_with("HTTP/1.1 200").then_some(())
    });
    for path in ["src/leak.zap", "src/away/secret.zap"] {
        let (head, body) = read(path);
        assert!(
            !head.starts_with("HTTP/1.1 200") && !body.contains("a secret"),
            "{path}: {head}\n{body}"
        );
    }
    for path in ["src/leak.zap", "src/away/new.zap"] {
        let edit = format!(r#"{{"path":"{path}","text":"// written\n"}}"#);
        request(server.address, "POST /api/edit", &headers, &edit);
    }
    // Answered once everything that can be written is.
    request(server.address, "POST /api/checkpoint", &headers, "");
    assert_eq!(
        fs::read_to_string(outside.join("secret.zap")).unwrap(),
        "// a secret\n"
    );
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
}

/// Findings 7 and 12: rights end by themselves, with the connections, and the name is free again.
#[test]
fn an_ended_token_closes_its_silent_connection_and_frees_the_name() {
    let dir = common::copy_example("hosted-expiry");
    let server = start(&dir, "127.0.0.1:0");
    let (head, issued) = issue(
        &server,
        r#"{"name":"claude","kind":"agent","level":"propose","expires_in":3}"#,
    );
    assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{issued}");
    let token = token_of(&issued);
    let (head, body) = issue(&server, r#"{"name":"claude","kind":"agent","level":"propose"}"#);
    assert!(!head.starts_with("HTTP/1.1 200"), "a name in use: {body}");

    let mut socket = TcpStream::connect(server.address).unwrap();
    let hello = format!(
        "GET /session HTTP/1.1\r\nhost: {}\r\nauthorization: {token}\r\nconnection: Upgrade\r\nupgrade: websocket\r\n\
         sec-websocket-version: 13\r\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
        server.address
    );
    socket.write_all(hello.as_bytes()).unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(20)))
        .unwrap();
    let mut all = Vec::new();
    // To the end: a connection that stays open runs into the timeout.
    socket.read_to_end(&mut all).expect("the connection ends");
    assert!(
        all.starts_with(b"HTTP/1.1 101"),
        "{}",
        String::from_utf8_lossy(&all)
    );

    let (head, body) = issue(&server, r#"{"name":"claude","kind":"agent","level":"read"}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{body}");
    let old = [("authorization", token.as_str())];
    assert!(
        request(server.address, "GET /api/project", &old, "")
            .0
            .starts_with("HTTP/1.1 401")
    );
    // Who only reads runs no engines either.
    let reader = token_of(&body);
    let headers = [
        ("authorization", reader.as_str()),
        ("content-type", "application/json"),
    ];
    let (head, _) = request(server.address, "POST /api/simulate", &headers, "{}");
    assert!(head.starts_with("HTTP/1.1 403"), "{head}");

    // Taken back after it was used, the name can be given again as well.
    assert!(
        request(server.address, "GET /api/project", &headers, "")
            .0
            .starts_with("HTTP/1.1 200")
    );
    let owner = format!("Bearer {TOKEN}");
    let revoked = request(
        server.address,
        "DELETE /api/participants/claude",
        &[("authorization", &owner)],
        "",
    )
    .0;
    assert!(revoked.starts_with("HTTP/1.1 200"), "{revoked}");
    let (head, body) = issue(&server, r#"{"name":"claude","kind":"agent","level":"read"}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{body}");
}

#[test]
fn a_short_token_is_refused() {
    let dir = common::copy_example("hosted-short");
    let mut child = Command::new(env!("CARGO_BIN_EXE_zap"))
        .args(["edit", "--token-stdin", "--listen", "127.0.0.1:0"])
        .arg(&dir)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "short").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("--token-stdin"), "{said}");
}
