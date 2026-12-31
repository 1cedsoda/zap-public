// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic, dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use zap::api::agent::{Link, WebSocketLink};
use zap::server::{Host, InProcess, load_dir};
use zap_client::Connection;
use zap_protocol::{ClientMessage, Hello, ProposalId, Reply, Request, RequestId, Role, ServerMessage};
use zap_session::editor::{Editor, ProjectFiles};
use zap_solvers::solver::PinFile;
use zap_solvers::supply::{Lock, LockedPart};

/// The manifest of a project without settings of its own.
pub const MANIFEST: &str = "[package]\nname = \"p\"\n";

/// A copy of the example `sensor-node` for one test.
pub fn copy_example(name: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
    let to = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&to);
    let _ = zap::server::state::forget(&to);
    for (path, text) in load_dir(&from).unwrap() {
        let target = to.join(&path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, text).unwrap();
    }
    to
}

/// An empty directory for one test.
pub fn fresh(name: &str) -> PathBuf {
    let to = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&to);
    let _ = zap::server::state::forget(&to);
    fs::create_dir_all(&to).unwrap();
    to
}
/// A copy of `from`, a project of the repository, with every file that is committed there.
pub fn copy(from: &str, name: &str) -> PathBuf {
    fn all(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let (path, file) = entry.map(|e| (e.path(), e.file_name())).unwrap();
            // What somebody made there by hand, and the source of a module that is built already.
            if ["out", ".zap", "gen"].iter().any(|n| file == *n) {
                continue;
            }
            match path.is_dir() {
                true => all(&path, &to.join(file)),
                false => fs::copy(&path, to.join(file)).map(|_| ()).unwrap(),
            }
        }
    }
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").join(from);
    let to = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&to);
    let _ = zap::server::state::forget(&to);
    all(&from, &to);
    to
}

/// [`copy`] with the examples it takes as `../<name>` beside it.
pub fn copy_with(from: &str, name: &str, beside: &[&str]) -> PathBuf {
    let dir = copy(from, name);
    let manifest = dir.join("zap.toml");
    let mut text = fs::read_to_string(&manifest).unwrap();
    for other in beside {
        let there = copy(&format!("examples/{other}"), &format!("{name}-{other}"));
        let there = there.file_name().unwrap().to_str().unwrap();
        text = text.replace(&format!("../{other}\""), &format!("../{there}\""));
    }
    fs::write(&manifest, text).unwrap();
    dir
}
/// The editor server core on the copy in `dir`, saving into it.
pub fn host(dir: &Path) -> Host {
    let editor = Editor::open(ProjectFiles {
        name: "sensor-node".to_owned(),
        root: "src/main.zap".to_owned(),
        files: load_dir(dir).unwrap(),
        std: zap_lang::project::stdlib::embedded(),

        ..ProjectFiles::default()
    })
    .unwrap();
    Host::start(editor, Some(dir.to_path_buf()))
}

/// Stops the program when a test ends, also by a failure.
pub struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `zap edit` on the project in `dir`, once it answers.
pub fn serve(dir: &Path) -> Server {
    let _ = fs::remove_file(zap::server::server_file(dir).unwrap());
    let mut child = Command::new(env!("CARGO_BIN_EXE_zap"))
        .arg("edit")
        .arg(dir)
        .args(["--listen", "127.0.0.1:0"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let server = Server(child);
    // Read to the end, or the program writes into a closed pipe.
    std::thread::spawn(move || while lines.next().is_some() {});
    until("the server", || zap::server::running(dir).map(|_| ()));
    server
}

pub fn until<T>(what: &str, mut get: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(value) = get() {
            return value;
        }
        assert!(Instant::now() < deadline, "{what} in time");
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// The person at the keyboard, who decides on proposals.
pub struct Person {
    link: InProcess,
    next: u64,
}

impl Person {
    pub fn new(host: &Host) -> Person {
        let mut person = Person {
            link: host.handle().in_process(),
            next: 0,
        };
        person.ask(Request::Hello(Hello::new("ada", Role::Writer)));
        person
    }

    /// Sends `request` and waits for nothing; [`Person::answer`] has what comes of it.
    pub fn tell(&mut self, request: Request) -> RequestId {
        self.next += 1;
        let id = RequestId(self.next);
        Connection::send(&mut self.link, ClientMessage { id, request }).unwrap();
        id
    }
    /// The answer to `request`.
    pub fn ask(&mut self, request: Request) -> ServerMessage {
        let id = self.tell(request);
        self.answer(id)
    }

    /// What the server says next.
    pub fn next(&mut self, wait: Duration) -> ServerMessage {
        self.link.recv_timeout(wait).expect("a message in time")
    }
    pub fn answer(&mut self, id: RequestId) -> ServerMessage {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let message = self.link.recv_timeout(left).expect("an answer in time");
            match &message {
                ServerMessage::Welcome { id: i, .. }
                | ServerMessage::Snapshot { id: i, .. }
                | ServerMessage::Reply { id: i, .. }
                | ServerMessage::Answer { id: i, .. }
                    if *i == id =>
                {
                    return message;
                }
                _ => {}
            }
        }
    }

    pub fn done(&mut self, request: Request) {
        let answer = self.ask(request);
        let done = matches!(
            &answer,
            ServerMessage::Reply {
                reply: Reply::Done { .. },
                ..
            }
        );
        assert!(done, "{answer:?}");
    }

    /// Accepts the proposal an [`zap::api::Outcome`] names.
    pub fn accept(&mut self, outcome: &serde_json::Value) {
        let id = outcome["proposal"].as_u64();
        let id = id.unwrap_or_else(|| panic!("no proposal: {outcome}"));
        self.done(Request::Accept {
            proposal: ProposalId(id),
        });
    }

    pub fn undo(&mut self) {
        self.done(Request::Undo);
    }
}

/// A participant that speaks the protocol's messages and nothing else.
pub struct Raw {
    link: WebSocketLink,
    next: u64,
}

impl Raw {
    pub fn join(url: &str, hello: Hello) -> Raw {
        let link = WebSocketLink::connect(url).unwrap();
        let mut raw = Raw { link, next: 0 };
        let welcome = raw.ask(Request::Hello(hello));
        assert!(matches!(welcome, ServerMessage::Welcome { .. }), "{welcome:?}");
        raw
    }

    fn recv(&mut self, deadline: Instant) -> ServerMessage {
        let left = deadline.saturating_duration_since(Instant::now());
        self.link.recv(left).expect("a message in time")
    }

    pub fn ask(&mut self, request: Request) -> ServerMessage {
        self.next += 1;
        let id = RequestId(self.next);
        self.link.send(ClientMessage { id, request }).unwrap();
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let message = self.recv(deadline);
            match &message {
                ServerMessage::Welcome { id: i, .. }
                | ServerMessage::Snapshot { id: i, .. }
                | ServerMessage::Opened { id: i, .. }
                | ServerMessage::Reply { id: i, .. }
                | ServerMessage::Answer { id: i, .. }
                    if *i == id =>
                {
                    return message;
                }
                _ => {}
            }
        }
    }

    /// The next command somebody else sent this window.
    pub fn told(&mut self) -> (String, String, Value) {
        self.until(|m| match m {
            ServerMessage::Command { by, command, args } => Some((by, command, json!(args))),
            _ => None,
        })
    }

    /// The first of the messages from now on that `wanted` takes.
    pub fn until<T>(&mut self, mut wanted: impl FnMut(ServerMessage) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(found) = wanted(self.recv(deadline)) {
                return found;
            }
        }
    }
}

/// `git args` in `dir`, by nobody in particular and without the configuration of this machine.
pub fn git(dir: &Path, args: &[&str]) {
    let done = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .status()
        .unwrap();
    assert!(done.success(), "git {args:?}");
}

/// Makes `dir` a repository with everything in its first commit.
pub fn repository(dir: &Path) {
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "start"]);
}
/// A project of `files` in a directory of its own.
pub fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for (path, text) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

/// What a command said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub code: u8,
    pub out: String,
    pub err: String,
}

/// `zap args` in `dir`, in this process.
pub fn zap(dir: &Path, args: &[String]) -> Run {
    let env = zap::cli::Env {
        cwd: dir.to_path_buf(),
        zap_std: None,
        source_date: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = std::iter::once("zap").chain(args.iter().map(String::as_str));
    let code = zap::cli::run(args, &env, &mut out, &mut err);
    Run {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

/// The parts pinned for the context `user`.
pub fn locked(dir: &Path, user: &str) -> Lock {
    let file = fs::read_to_string(dir.join("zap.lock/select/Main.toml")).unwrap();
    let file = PinFile::from_text(&file).unwrap();
    let claim = file.for_user(user).unwrap();
    let pins = claim.read::<LockedPart>().unwrap();
    let mut lock = Lock::new(0);
    let parts = pins.results().map(|(path, part)| (path.to_owned(), part.clone()));
    lock.parts = parts.collect();
    lock
}
