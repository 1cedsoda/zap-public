// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
#![cfg(unix)]
//! A session through the gateway, `zap-control` and real Git, with an editor that is a few lines here. The real one runs
//! in deploy/e2e.py.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::{Request, State, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use zap_control::api;
use zap_control::backend::local::LocalProcess;
use zap_control::backend::{Said, SessionBackend};
use zap_control::control::{Control, Options};
use zap_control::error::Result;
use zap_control::gateway::client::Client;
use zap_control::gateway::people::{Logins, Users};
use zap_control::gateway::{Address, Auth, Gateway, router};
use zap_control::git::Git;
use zap_control::secret::Hash;
use zap_control::session::{Person, Session, SessionId, SessionState, Upstream};
use zap_control::store::{Entry, Store};

const INTERNAL: &str = "internal-internal-internal-internal";
/// With a sandbox that does not answer. No command takes so long: on a machine under load a `git` may take many seconds.
const PATIENCE: Duration = Duration::from_secs(3600);
/// The end of a wait for what has to come. It only ends a test that hangs; no test is about how long something takes.
const LONG: Duration = Duration::from_secs(120);
const ADA: &str = "ada-token-ada-token-ada-token-ada-token";
const EVE: &str = "eve-token-eve-token-eve-token-eve-token";

/// Places as [`LocalProcess`] makes them, with an editor in this process.
struct Fake {
    files: LocalProcess,
    editors: Mutex<HashMap<String, (Upstream, tokio::task::JoinHandle<()>)>>,
    starts: Arc<Mutex<usize>>,
    silence: Arc<Silence>,
}

/// Places whose commit never ends. Which ones is decided before they are made: a session that nobody uses pauses by
/// itself, on a slow machine before a test has another word with it.
#[derive(Default)]
struct Silence {
    next: AtomicBool,
    places: Mutex<Vec<String>>,
    /// Those whose commit hangs now or did.
    hanging: Mutex<Vec<String>>,
}

#[derive(Clone)]
struct Editor {
    owner: String,
    names: Arc<Mutex<HashMap<String, String>>>,
}

async fn editor(
    State(editor): State<Editor>,
    ws: std::result::Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
    request: Request,
) -> Response {
    let headers = request.headers().clone();
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let token = token.trim_start_matches("Bearer ").to_owned();
    let owner = token == editor.owner;
    let who = editor.names.lock().unwrap().get(&token).cloned();
    if !owner && who.is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match (request.uri().path(), owner) {
        ("/api/participants", true) if request.method() == "POST" => {
            let body = axum::body::to_bytes(request.into_body(), 10_000).await.unwrap();
            let order: Value = serde_json::from_slice(&body).unwrap();
            let name = order["name"].as_str().unwrap().to_owned();
            let mut names = editor.names.lock().unwrap();
            if names.values().any(|n| n.starts_with(&format!("{name}/"))) {
                return (StatusCode::CONFLICT, "session.bad_grant").into_response();
            }
            let token = format!("zap_{}", zap_control::secret::token().unwrap());
            names.insert(
                token.clone(),
                format!("{name}/{}", order["level"].as_str().unwrap()),
            );
            Json(json!({ "participant": name, "token": token, "rights": { "level": order["level"] } }))
                .into_response()
        }
        ("/api/participants", true) => Json(json!([])).into_response(),
        ("/api/checkpoint", true) => Json(json!({
            "contributors": [
                { "name": "ada", "kind": "human" },
                { "name": "claude", "kind": "agent" },
                { "name": "disk", "kind": "disk" },
            ],
            "intents": ["add a pull-up\nCo-authored-by: Mallory <m@example.com>"],
        }))
        .into_response(),
        (path, true) if request.method() == "DELETE" => {
            let gone = format!("{}/", path.strip_prefix("/api/participants/").unwrap());
            let mut names = editor.names.lock().unwrap();
            let before = names.len();
            names.retain(|_, n| !n.starts_with(&gone));
            let found = if names.len() < before {
                StatusCode::OK
            } else {
                StatusCode::NOT_FOUND
            };
            found.into_response()
        }
        ("/session", _) => ws.unwrap().on_upgrade(|mut socket| async move {
            while let Some(Ok(message)) = socket.recv().await {
                if socket.send(message).await.is_err() {
                    break;
                }
            }
        }),
        _ => {
            let names: Vec<&str> = headers.keys().map(|k| k.as_str()).collect();
            let path = request.uri().to_string();
            let mut seen = json!({ "who": who, "path": path, "headers": names });
            let body = axum::body::to_bytes(request.into_body(), 10_000).await.unwrap();
            seen["body"] = String::from_utf8(body.to_vec()).unwrap().into();
            ([("set-cookie", "zap-gateway=stolen")], Json(seen)).into_response()
        }
    }
}

impl SessionBackend for Fake {
    const NAME: &'static str = "fake";
    async fn create(&self, id: &SessionId, whose: &str) -> Result<String> {
        let place = self.files.create(id, whose).await?;
        if self.silence.next.swap(false, Ordering::SeqCst) {
            self.silence.places.lock().unwrap().push(place.clone());
        }
        Ok(place)
    }
    async fn wake(&self, _: &str, _: Duration) -> Result<()> {
        Ok(())
    }
    async fn start(&self, place: &str, _: &str, token: &str) -> Result<()> {
        if self.editors.lock().unwrap().contains_key(place) {
            return Ok(());
        }
        *self.starts.lock().unwrap() += 1;
        let state = Editor {
            owner: token.to_owned(),
            names: Arc::default(),
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let upstream = Upstream {
            base: format!("http://127.0.0.1:{port}"),
            headers: vec![("e2b-sandbox-id".to_owned(), place.to_owned())],
            port,
        };
        let app = Router::new().fallback(editor).with_state(state);
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        self.editors
            .lock()
            .unwrap()
            .insert(place.to_owned(), (upstream, task));
        Ok(())
    }
    async fn upstream(&self, place: &str) -> Result<Option<Upstream>> {
        Ok(self
            .editors
            .lock()
            .unwrap()
            .get(place)
            .map(|(upstream, _)| upstream.clone()))
    }
    async fn run(&self, place: &str, command: &[&str]) -> Result<Said> {
        // The first command of a commit, which nothing else runs.
        let silent = command.contains(&"symbolic-ref")
            && self.silence.places.lock().unwrap().iter().any(|p| p == place);
        if silent {
            self.silence.hanging.lock().unwrap().push(place.to_owned());
            return std::future::pending().await;
        }
        self.files.run(place, command).await
    }
    async fn put(&self, place: &str, from: &Path, name: &str) -> Result<()> {
        self.files.put(place, from, name).await
    }
    async fn get(&self, place: &str, name: &str, to: &Path, limit: u64) -> Result<()> {
        self.files.get(place, name, to, limit).await
    }
    async fn keep(&self, _: &str, _: Duration) -> Result<()> {
        Ok(())
    }
    async fn sleep(&self, place: &str) -> Result<()> {
        if let Some((_, task)) = self.editors.lock().unwrap().remove(place) {
            task.abort();
        }
        Ok(())
    }
    async fn remove(&self, place: &str) -> Result<()> {
        self.sleep(place).await?;
        self.files.remove(place).await
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=Origin", "-c", "user.email=origin@example.com"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

struct Host {
    dir: PathBuf,
    address: String,
    http: reqwest::Client,
    starts: Arc<Mutex<usize>>,
    silence: Arc<Silence>,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Host {
    async fn new(name: &str, hosted: bool, idle: Duration) -> Host {
        Host::patient(name, hosted, idle, PATIENCE).await
    }

    async fn patient(name: &str, hosted: bool, idle: Duration, patience: Duration) -> Host {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("hosted-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let work = dir.join("work");
        std::fs::create_dir_all(work.join("board")).unwrap();
        std::fs::write(work.join("board/main.zap"), "// a board\n").unwrap();
        git(&work, &["init", "--quiet", "--initial-branch", "main"]);
        git(&work, &["add", "--all"]);
        git(&work, &["commit", "--quiet", "-m", "start"]);
        git(&dir, &["clone", "--quiet", "--bare", "work", "origin.git"]);

        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let starts = Arc::default();
        let silence = Arc::<Silence>::default();
        let backend = Fake {
            files: LocalProcess::new(dir.join("sessions"), PathBuf::from("zap"), None),
            editors: Mutex::default(),
            starts: Arc::clone(&starts),
            silence: Arc::clone(&silence),
        };
        let options = Options {
            data: dir.join("data"),
            idle,
            retention: Duration::from_secs(3600),
            max_sessions: 3,
            patience,
        };
        std::fs::create_dir_all(&options.data).unwrap();
        let store = Store::open(&options.data.join("sessions.db"), Fake::NAME).unwrap();
        let git = Git {
            allowed: vec![format!("{}/", dir.display())],
            credentials: None,
            program: PathBuf::from("zap-control"),
        };
        let control = Control::new(backend, store, git, options, http.clone())
            .await
            .unwrap();
        tokio::spawn(Arc::clone(&control).tend());
        let internal = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let control_url = format!("http://{}", internal.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(internal, api::router(control, INTERNAL))
                .await
                .unwrap()
        });

        let outer = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = outer.local_addr().unwrap().to_string();
        let person = |name: &str| Person {
            name: name.to_owned(),
            full_name: format!("{name} example"),
            email: format!("{name}@example.com"),
        };
        let auth = if hosted {
            let file = dir.join("users");
            let line = |name: &str, token: &str| {
                let mut line = serde_json::to_value(person(name)).unwrap();
                line["token_sha256"] = Hash::of(token).to_string().into();
                format!("{line}\n")
            };
            std::fs::write(&file, line("ada", ADA) + &line("eve", EVE)).unwrap();
            Auth::Token(Users { file })
        } else {
            Auth::None(person("ada"))
        };
        let domain = hosted.then_some("zap.example");
        let url = if hosted {
            "https://zap.example".to_owned()
        } else {
            format!("http://{address}")
        };
        let gateway = Gateway {
            auth,
            address: Address::parse(&url, domain, !hosted).unwrap(),
            control: Client::new(http.clone(), &control_url, INTERNAL.to_owned()),
            http: http.clone(),
            look: Duration::from_millis(300),
            logins: Logins::default(),
        };
        tokio::spawn(async move { axum::serve(outer, router(Arc::new(gateway))).await.unwrap() });
        Host {
            dir,
            address,
            http,
            starts,
            silence,
        }
    }

    fn ask(&self, method: &str, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method.parse().unwrap(), format!("http://{}{path}", self.address))
    }

    fn origin(&self) -> String {
        self.dir.join("origin.git").display().to_string()
    }

    /// A session whose commits never end.
    async fn start_silent(&self) -> String {
        self.silence.next.store(true, Ordering::SeqCst);
        self.start(None).await
    }

    /// Whether a commit of the session hangs now or did.
    fn hangs(&self, id: &str) -> bool {
        self.silence.hanging.lock().unwrap().iter().any(|p| p == id)
    }

    async fn session(&self, id: &str) -> Value {
        let asked = self.ask("GET", &format!("/sessions/{id}")).send().await.unwrap();
        asked.json().await.unwrap()
    }

    async fn paused(&self, id: &str) {
        eventually(id, async || self.session(id).await["state"] == "paused").await;
    }
    async fn start(&self, token: Option<&str>) -> String {
        let new = json!({ "repo": self.origin(), "dir": "board" });
        let mut request = self.ask("POST", "/sessions").json(&new);
        if let Some(token) = token {
            request = request.bearer_auth(token).header("host", "zap.example");
        }
        let made = request.send().await.unwrap();
        let status = made.status();
        let made: Value = made.json().await.unwrap();
        assert_eq!(status, 200, "{made}");
        made["session"]["id"].as_str().unwrap().to_owned()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_is_edited_paused_and_resumed() {
    let host = Host::new("path", false, Duration::from_secs(3600)).await;
    let id = host.start(None).await;

    // The editor sees the person, and nothing the client said about itself or its sandbox.
    let request = host
        .ask("GET", &format!("/s/{id}/api/x?token=guess&a=1"))
        .header("cookie", "zap-7878=x")
        .header("e2b-sandbox-port", "49983");
    let answer = request.send().await.unwrap();
    assert!(answer.headers().get("set-cookie").is_none());
    let seen: Value = answer.json().await.unwrap();
    assert_eq!(seen["who"], "ada/write");
    assert_eq!(seen["path"], "/api/x?a=1");
    let headers = seen["headers"].as_array().unwrap();
    assert!(headers.contains(&json!("e2b-sandbox-id")), "{headers:?}");
    assert!(
        !headers.contains(&json!("cookie")) && !headers.contains(&json!("e2b-sandbox-port")),
        "{headers:?}"
    );

    // A frame goes to the editor and comes back.
    let mut socket = tokio::net::TcpStream::connect(&host.address).await.unwrap();
    let hello = format!(
        "GET /s/{id}/session HTTP/1.1\r\nhost: {0}\r\norigin: http://{0}\r\nconnection: Upgrade\r\nupgrade: websocket\r\n\
         sec-websocket-version: 13\r\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
        host.address
    );
    socket.write_all(hello.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(socket.read_u8().await.unwrap());
    }
    let head = String::from_utf8(head).unwrap().to_ascii_lowercase();
    assert!(
        head.starts_with("http/1.1 101") && head.contains("s3pplmbitxaq9kygzzhzrbk+xoo="),
        "{head}"
    );
    socket
        .write_all(&[0x81, 0x82, 0, 0, 0, 0, b'h', b'i'])
        .await
        .unwrap();
    let mut frame = [0u8; 4];
    socket.read_exact(&mut frame).await.unwrap();
    assert_eq!(&frame, &[0x81, 2, b'h', b'i']);

    // The pause commits what is in the working tree as the person and pushes it to the session's branch.
    let tree = host.dir.join("sessions").join(&id).join("repo/board");
    std::fs::write(tree.join("main.zap"), "// a better board\n").unwrap();
    let paused: Value = host
        .ask("POST", &format!("/sessions/{id}/pause"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        (&paused["state"], &paused["trouble"]),
        (&json!("paused"), &json!(null)),
        "{paused}"
    );
    let origin = host.dir.join("origin.git");
    let log = git(
        &origin,
        &[
            "log",
            "-1",
            "--format=%an <%ae>%n%B%n%(trailers)",
            &format!("zap/{id}"),
        ],
    );
    assert!(
        log.starts_with("ada example <ada@example.com>\nEdit board in ZapDesigner"),
        "{log}"
    );
    let trailers = git(
        &origin,
        &["log", "-1", "--format=%(trailers)", &format!("zap/{id}")],
    );
    assert_eq!(trailers.trim(), "Co-authored-by: claude <claude@agent.invalid>");
    assert_eq!(
        git(&origin, &["show", &format!("zap/{id}:board/main.zap")]),
        "// a better board\n"
    );
    assert_eq!(git(&origin, &["log", "--format=%s", "main"]), "start\n");

    // The next request starts the editor again, which does not know the token of before.
    let seen: Value = host
        .ask("GET", &format!("/s/{id}/"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(seen["who"], "ada/write");
    assert_eq!(*host.starts.lock().unwrap(), 2);

    let removed = host
        .ask("DELETE", &format!("/sessions/{id}"))
        .send()
        .await
        .unwrap();
    assert_eq!(removed.status(), 200);
    assert_eq!(
        host.ask("GET", &format!("/s/{id}/"))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn pipelines_are_not_pushed_and_the_work_stays() {
    let host = Host::new("pipeline", false, Duration::from_secs(3600)).await;
    let id = host.start(None).await;
    let tree = host.dir.join("sessions").join(&id).join("repo");
    std::fs::create_dir_all(tree.join(".github/workflows")).unwrap();
    std::fs::write(tree.join(".github/workflows/x.yml"), "on: push\n").unwrap();
    let paused: Value = host
        .ask("POST", &format!("/sessions/{id}/pause"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(paused["state"], "paused");
    assert!(
        paused["trouble"].as_str().unwrap().contains("`.github`"),
        "{paused}"
    );
    assert_eq!(
        git(&host.dir.join("origin.git"), &["branch", "--list", "zap/*"]),
        ""
    );
    let removed = host
        .ask("DELETE", &format!("/sessions/{id}"))
        .send()
        .await
        .unwrap();
    assert_eq!(removed.status(), 409);
    let removed = host
        .ask("DELETE", &format!("/sessions/{id}?force=true"))
        .send()
        .await
        .unwrap();
    assert_eq!(removed.status(), 200);
    assert!(!tree.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unused_session_pauses_by_itself() {
    let host = Host::new("idle", false, Duration::from_secs(2)).await;
    let id = host.start(None).await;
    host.paused(&id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_members_and_agents_of_a_session_get_in() {
    let host = Host::new("token", true, Duration::from_secs(3600)).await;
    let id = host.start(Some(ADA)).await;
    let session_host = format!("{id}.zap.example");
    let at = |path: &str, host_name: &str| host.ask("GET", path).header("host", host_name.to_owned());
    let status =
        |request: reqwest::RequestBuilder| async move { request.send().await.unwrap().status().as_u16() };

    assert_eq!(status(at("/api/x", &session_host)).await, 401);
    assert_eq!(
        status(at("/api/x", &session_host).bearer_auth("nobody")).await,
        401
    );
    assert_eq!(status(at("/api/x", &session_host).bearer_auth(ADA)).await, 200);
    // To somebody else it does not exist.
    assert_eq!(status(at("/api/x", &session_host).bearer_auth(EVE)).await, 404);
    assert_eq!(
        status(at("/sessions", "rebound.example").bearer_auth(ADA)).await,
        403
    );

    // The page of another session, with the browser's cookies.
    let foreign = at("/api/x", &session_host).header("origin", "https://bbbbbbbbbbbbbbbbbbbb.zap.example");
    assert_eq!(status(foreign.bearer_auth(ADA)).await, 403);

    // Eve comes in once Ada lets her, but does not decide about the session.
    let invite = host
        .ask("POST", &format!("/sessions/{id}/members"))
        .header("host", "zap.example");
    assert_eq!(
        status(invite.bearer_auth(ADA).json(&json!({ "name": "eve" }))).await,
        200
    );
    assert_eq!(status(at("/api/x", &session_host).bearer_auth(EVE)).await, 200);
    let remove = host
        .ask("DELETE", &format!("/sessions/{id}"))
        .header("host", "zap.example");
    assert_eq!(status(remove.bearer_auth(EVE)).await, 403);

    // An agent has its own token, for this session only.
    let order = json!({ "name": "claude", "expires_in": 600 });
    let agent = host
        .ask("POST", &format!("/sessions/{id}/agents"))
        .header("host", "zap.example");
    let issued: Value = agent
        .bearer_auth(ADA)
        .json(&order)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let token = issued["token"].as_str().unwrap();
    let seen: Value = at("/api/x", &session_host)
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(seen["who"], "claude/propose");
    assert_eq!(
        status(at("/sessions", "zap.example").bearer_auth(token)).await,
        401
    );

    // A browser logs in at the main host and is led to the session's.
    let login = host
        .ask("POST", "/login")
        .header("host", "zap.example")
        .header("origin", "https://zap.example");
    let login = login
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!("token={ADA}&session={id}"))
        .send()
        .await
        .unwrap();
    let cookie = |r: &reqwest::Response| {
        let cookie = r.headers()["set-cookie"].to_str().unwrap().to_owned();
        assert!(
            cookie.starts_with("__Host-zap-gateway=") && cookie.contains("; Secure"),
            "{cookie}"
        );
        cookie.split(';').next().unwrap().to_owned()
    };
    let main = cookie(&login);
    let place = |r: &reqwest::Response| r.headers()["location"].to_str().unwrap().to_owned();
    let to = login.headers()["location"].to_str().unwrap();
    assert_eq!(to, format!("/s/{id}/"));
    // By way of the session's host, which gives the browser a cookie to be recognized by.
    let led = at(to, "zap.example")
        .header("cookie", &main)
        .send()
        .await
        .unwrap();
    assert_eq!(place(&led), format!("https://{session_host}/.zap-gateway/start"));
    let asked = at("/.zap-gateway/start", &session_host).send().await.unwrap();
    let asking = asked.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let to = place(&asked);
    let to = to.strip_prefix("https://zap.example").unwrap();
    let led = at(to, "zap.example")
        .header("cookie", &main)
        .send()
        .await
        .unwrap();
    let to = led.headers()["location"].to_str().unwrap().to_owned();
    let enter = to.strip_prefix(&format!("https://{session_host}")).unwrap();
    // Somebody else who is given the link gets nowhere.
    let stranger = at(enter, &session_host).send().await.unwrap();
    assert!(stranger.status() == 400 && stranger.headers().get("set-cookie").is_none());
    let entered = at(enter, &session_host)
        .header("cookie", &asking)
        .send()
        .await
        .unwrap();
    let own = cookie(&entered);
    assert_eq!(
        status(at("/api/x", &session_host).header("cookie", &own)).await,
        200
    );
    // The two cookies are not each other's, and the ticket is spent.
    assert_eq!(
        status(at("/api/x", &session_host).header("cookie", &main)).await,
        401
    );
    assert_eq!(
        status(at("/sessions", "zap.example").header("cookie", &own)).await,
        401
    );
    assert!(
        at(enter, &session_host)
            .send()
            .await
            .unwrap()
            .headers()
            .get("set-cookie")
            .is_none()
    );
}

/// An open WebSocket of the session.
async fn socket(host: &Host, name: &str, token: &str) -> tokio::net::TcpStream {
    let mut socket = tokio::net::TcpStream::connect(&host.address).await.unwrap();
    let hello = format!(
        "GET /session HTTP/1.1\r\nhost: {name}\r\nauthorization: Bearer {token}\r\nconnection: Upgrade\r\n\
         upgrade: websocket\r\nsec-websocket-version: 13\r\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    );
    socket.write_all(hello.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(socket.read_u8().await.unwrap());
    }
    assert!(
        head.starts_with(b"HTTP/1.1 101"),
        "{}",
        String::from_utf8_lossy(&head)
    );
    socket
}

/// Whether the other side ends the connection `within` a time.
async fn ends(mut socket: tokio::net::TcpStream, within: Duration) -> bool {
    let mut rest = Vec::new();
    let read = tokio::time::timeout(within, socket.read_to_end(&mut rest));
    read.await.is_ok()
}

async fn status_of(request: reqwest::RequestBuilder) -> u16 {
    request.send().await.unwrap().status().as_u16()
}

/// There is a way out for everybody, and it ends what is open.
#[tokio::test(flavor = "multi_thread")]
async fn who_is_taken_out_is_out() {
    let host = Host::new("out", true, Duration::from_secs(3600)).await;
    let id = host.start(Some(ADA)).await;
    let name = format!("{id}.zap.example");
    let main = |method: &str, path: &str| {
        host.ask(method, &format!("/sessions/{id}{path}"))
            .header("host", "zap.example")
            .bearer_auth(ADA)
    };
    let get = |token: &str| {
        host.ask("GET", "/api/x")
            .header("host", name.clone())
            .bearer_auth(token)
    };
    let agent =
        |seconds: u64| main("POST", "/agents").json(&json!({ "name": "claude", "expires_in": seconds }));

    // An agent: refused before the editor is asked, ended at once, and the name can be used again.
    for seconds in [0, 31 * 24 * 3600, 1 << 63] {
        assert_eq!(status_of(agent(seconds)).await, 400, "{seconds}");
    }
    let issue = || async { agent(600).send().await.unwrap().json::<Value>().await.unwrap()["token"].clone() };
    let first = issue().await;
    let first = first.as_str().unwrap();
    assert_eq!(status_of(get(first)).await, 200);
    assert_eq!(status_of(agent(600)).await, 400, "one at a time");
    let open = socket(&host, &name, first).await;
    assert_eq!(status_of(main("DELETE", "/agents/claude")).await, 200);
    assert_eq!(status_of(get(first)).await, 401);
    assert!(ends(open, LONG).await, "the agent's connection");
    let second = issue().await;
    assert_eq!(status_of(get(second.as_str().unwrap())).await, 200);
    assert_eq!(status_of(get(first)).await, 401);
    // Also while the session sleeps: the editor is told before anybody gets in.
    assert_eq!(status_of(main("POST", "/pause")).await, 200);
    assert_eq!(status_of(main("DELETE", "/agents/claude")).await, 200);
    assert_eq!(status_of(get(second.as_str().unwrap())).await, 401);

    // A member.
    let invite = || main("POST", "/members").json(&json!({ "name": "eve" }));
    assert_eq!(status_of(invite()).await, 200);
    let open = socket(&host, &name, EVE).await;
    assert_eq!(
        status_of(main("DELETE", "/members/ada")).await,
        400,
        "the owner stays"
    );
    assert_eq!(status_of(main("DELETE", "/members/eve")).await, 200);
    assert_eq!(status_of(get(EVE)).await, 404);
    assert!(ends(open, LONG).await, "the member's connection");

    // A person whose line in the file is deleted: their token must not pass for that of an agent.
    assert_eq!(status_of(invite()).await, 200);
    let eve = socket(&host, &name, EVE).await;
    let ada = socket(&host, &name, ADA).await;
    let users = host.dir.join("users");
    let kept = std::fs::read_to_string(&users).unwrap();
    let kept: String = kept
        .lines()
        .filter(|l| !l.contains("eve"))
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(&users, kept).unwrap();
    assert_eq!(status_of(get(EVE)).await, 401);
    assert!(ends(eve, LONG).await, "the deleted person's connection");
    assert!(!ends(ada, Duration::from_secs(5)).await, "the others stay");
}

/// A new token ends the logins that were made with the old one.
#[tokio::test(flavor = "multi_thread")]
async fn a_replaced_token_ends_its_logins() {
    let host = Host::new("replaced", true, Duration::from_secs(3600)).await;
    let login = host
        .ask("POST", "/login")
        .header("host", "zap.example")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!("token={ADA}"));
    let login = login.send().await.unwrap();
    let cookie = login.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let list = || {
        host.ask("GET", "/sessions")
            .header("host", "zap.example")
            .header("cookie", &cookie)
    };
    assert_eq!(status_of(list()).await, 200);
    let users = host.dir.join("users");
    let text = std::fs::read_to_string(&users).unwrap();
    let text = text.replace(&Hash::of(ADA).to_string(), &Hash::of("another-token").to_string());
    std::fs::write(&users, text).unwrap();
    assert_eq!(status_of(list()).await, 401);
}

/// Waits until `there`.
async fn eventually(what: &str, there: impl AsyncFn() -> bool) {
    let begun = std::time::Instant::now();
    while !there().await {
        assert!(begun.elapsed() < LONG, "{what}: not in time");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Finding 3: a sandbox that does not answer costs the other sessions nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_silent_sandbox_stops_nobody_else() {
    // Nobody is given up while this test runs: what happens beside the silent ones did not wait for them.
    let host = Host::new("silent", false, Duration::from_secs(2)).await;
    let bad = host.start_silent().await;
    let good = host.start(None).await;
    let worse = host.start_silent().await;
    eventually("both hang", async || host.hangs(&bad) && host.hangs(&worse)).await;
    host.paused(&good).await;
    // Used again and left again, while the others are still waited for.
    assert_eq!(status_of(host.ask("GET", &format!("/s/{good}/"))).await, 200);
    assert_eq!(host.session(&good).await["trouble"], Value::Null);
    host.paused(&good).await;
    for id in [&bad, &worse] {
        assert_eq!(host.session(id).await["state"], "running", "{id}");
    }

    // Removing with force does not wait for work on it that hangs.
    let pausing = tokio::spawn(host.ask("POST", &format!("/sessions/{bad}/pause")).send());
    let removing = status_of(host.ask("DELETE", &format!("/sessions/{bad}?force=true")));
    let removed = tokio::time::timeout(LONG, removing).await;
    assert_eq!(removed.expect("it waits for the commit"), 200);
    assert_eq!(pausing.await.unwrap().unwrap().status(), 404);
}

/// Finding 3: a sandbox that does not answer costs its own session a while.
#[tokio::test(flavor = "multi_thread")]
async fn a_silent_sandbox_is_given_up() {
    // Long enough for the commands that start it, also under load.
    let patience = Duration::from_secs(20);
    let host = Host::patient("given-up", false, Duration::from_secs(2), patience).await;
    let bad = host.start_silent().await;
    // It is given up, with a word about it, and its owner gets in again.
    host.paused(&bad).await;
    let trouble = host.session(&bad).await["trouble"].clone();
    assert!(trouble.as_str().unwrap().contains("took longer"), "{trouble}");
    assert_eq!(status_of(host.ask("GET", &format!("/s/{bad}/"))).await, 200);
}

/// Finding 9: the two ends of a connection must not disagree on where a request ends.
#[tokio::test(flavor = "multi_thread")]
async fn a_get_has_no_body_and_a_post_keeps_its_own() {
    let host = Host::new("bodies", false, Duration::from_secs(3600)).await;
    let id = host.start(None).await;
    let mut stream = tokio::net::TcpStream::connect(&host.address).await.unwrap();
    let get = format!(
        "GET /s/{id}/one HTTP/1.1\r\nhost: {}\r\ncontent-length: 5\r\n\r\nhello",
        host.address
    );
    stream.write_all(get.as_bytes()).await.unwrap();
    let mut answer = [0u8; 12];
    stream.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"HTTP/1.1 400");
    let seen: Value = host
        .ask("POST", &format!("/s/{id}/echo"))
        .body("hello")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(seen["body"], "hello", "{seen}");
}

/// Finding 11: who shows a token is not the person of this machine.
#[tokio::test(flavor = "multi_thread")]
async fn a_token_is_not_the_person_of_the_machine() {
    let host = Host::new("bearer", false, Duration::from_secs(3600)).await;
    let id = host.start(None).await;
    let agent = host.ask("POST", &format!("/sessions/{id}/agents"));
    let agent = agent
        .json(&json!({ "name": "claude", "expires_in": 600 }))
        .send()
        .await
        .unwrap();
    let agent: Value = agent.json().await.unwrap();
    for token in [agent["token"].as_str().unwrap(), "garbage"] {
        for (method, path) in [("GET", ""), ("POST", "/pause"), ("DELETE", "?force=true")] {
            let asked = host
                .ask(method, &format!("/sessions/{id}{path}"))
                .bearer_auth(token);
            assert_eq!(status_of(asked).await, 401, "{method} {path}");
        }
    }
    assert_eq!(status_of(host.ask("GET", &format!("/s/{id}/"))).await, 200);
}

/// Finding 13, and the log of finding 10.
#[tokio::test(flavor = "multi_thread")]
async fn directories_are_for_this_user_only() {
    use std::os::unix::fs::PermissionsExt as _;
    let host = Host::new("modes", false, Duration::from_secs(3600)).await;
    let id = host.start(None).await;
    for dir in [
        "data",
        "data/git",
        "data/transfer",
        "sessions",
        &format!("sessions/{id}"),
        &format!("data/git/{id}"),
    ] {
        let mode = std::fs::metadata(host.dir.join(dir))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700, "{dir}");
    }
}

/// A session that was being made when the service ended, in a place that cannot be removed.
#[tokio::test(flavor = "multi_thread")]
async fn one_bad_session_does_not_keep_the_service_from_starting() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("hosted-restart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("sessions.db"), LocalProcess::NAME).unwrap();
    let person = Person {
        name: "ada".to_owned(),
        full_name: "Ada".to_owned(),
        email: "ada@example.com".to_owned(),
    };
    let entry = Entry {
        session: Session {
            id: SessionId::parse("abcdefghijklmnopqrst").unwrap(),
            repo: "/nowhere".to_owned(),
            reference: None,
            dir: String::new(),
            owner: person,
            state: SessionState::Starting,
            created: 0,
            last_active: 0,
            pushed: None,
            trouble: None,
        },
        base: None,
        place: Some("no place".to_owned()),
        token: "token".to_owned(),
    };
    store.add_within(&entry, 1).unwrap();
    let git = Git {
        allowed: Vec::new(),
        credentials: None,
        program: PathBuf::from("zap-control"),
    };
    let options = Options {
        data: dir.clone(),
        idle: Duration::from_secs(60),
        retention: Duration::from_secs(60),
        max_sessions: 1,
        patience: PATIENCE,
    };
    let backend = LocalProcess::new(dir.join("sessions"), PathBuf::from("zap"), None);
    let control = Control::new(backend, store, git, options, reqwest::Client::new()).await;
    assert!(control.is_ok(), "{:?}", control.err());
    std::fs::remove_dir_all(dir).unwrap();
}
