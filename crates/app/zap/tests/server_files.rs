// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The file system as a participant (docs 19, "The file system is a peer"), with a real directory: what the session
//! writes and when, other tools writing at the same time, `zap batch`, and Git moving `HEAD`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::common::MANIFEST;
use zap::server::watch::{hold_file, watch};
use zap::server::{Host, InProcess, load_dir};
use zap_client::Connection as _;
use zap_protocol::op::{ObjectPath, Operation, Side};
use zap_protocol::{
    Apply, Cause, Change, ClientMessage, Delta, EditText, FileChange, Hello, Reply, Request, RequestId,
    Revision, Role, ServerMessage, Subscription, TextRange,
};
use zap_session::editor::{Editor, ProjectFiles};

const WAIT: Duration = Duration::from_secs(30);

const MAIN: &str = "\
use std::electrical::Net

component R(value: Int, size: Int = 1) {
  port a: Net
  port b: Net
}

module Main() {
  port vin: Net
  net gnd: Net

  let r1 = R(value: 1, size: 1) { a: vin, b: gnd }
  let r2 = R(value: 2, size: 1) { a: vin, b: gnd }
}
";
const BOARD: &str = "place(r1, at: (1mm, 1mm))\nplace(r2, at: (2mm, 1mm))\n";

fn project(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("files-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("zap.toml"), MANIFEST).unwrap();
    fs::write(dir.join("src/main.zap"), MAIN).unwrap();
    fs::write(dir.join("src/main.pcb.zap"), BOARD).unwrap();
    dir
}

fn main_of(dir: &Path) -> String {
    fs::read_to_string(dir.join("src/main.zap")).unwrap()
}

struct Person {
    link: InProcess,
    next: u64,
    revision: Revision,
    deltas: Vec<Delta>,
}

impl Person {
    fn join(host: &Host) -> Person {
        let mut person = Person {
            link: host.handle().in_process(),
            next: 0,
            revision: Revision(0),
            deltas: Vec::new(),
        };
        person.send(Request::Hello(Hello::new("ada", Role::Writer)));
        person.ask(Request::Subscribe(Subscription::all(Vec::new())));
        person
    }

    fn send(&mut self, request: Request) -> RequestId {
        self.next += 1;
        let id = RequestId(self.next);
        self.link.send(ClientMessage { id, request }).unwrap();
        id
    }

    fn take(&mut self, message: &ServerMessage) {
        if let ServerMessage::Delta(delta) = message {
            self.revision = delta.revision;
            self.deltas.push(delta.clone());
        }
    }

    fn ask(&mut self, request: Request) -> Option<Reply> {
        let wanted = self.send(request);
        loop {
            let message = self.link.recv_timeout(WAIT).expect("an answer");
            self.take(&message);
            match message {
                ServerMessage::Reply { id, reply } if id == wanted => return Some(reply),
                ServerMessage::Snapshot { id, snapshot } if id == wanted => {
                    self.revision = snapshot.revision;
                    return None;
                }
                _ => {}
            }
        }
    }

    fn done(&mut self, request: Request) {
        let reply = self.ask(request).unwrap();
        assert!(reply.is_done(), "{reply:?}");
    }

    /// The next delta with this cause.
    fn wait_for(&mut self, cause: &Cause) -> Delta {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(i) = self.deltas.iter().position(|d| d.cause == *cause) {
                return self.deltas.drain(..=i).next_back().unwrap();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let message = self
                .link
                .recv_timeout(left)
                .unwrap_or_else(|| panic!("no {cause:?}"));
            self.take(&message);
        }
    }

    fn typed(&mut self, dir: &Path, from: &str, to: &str) {
        let text = main_of(dir);
        let start = u32::try_from(text.find(from).unwrap()).unwrap();
        let edit = TextRange {
            start,
            end: start + u32::try_from(from.len()).unwrap(),
            insert: to.to_owned(),
        };
        let file = FileChange {
            path: "src/main.zap".to_owned(),
            change: Change::Edit { edits: vec![edit] },
        };
        self.done(Request::EditText(EditText {
            live: true,
            ..EditText::new(self.revision, vec![file])
        }));
    }
}

fn start(dir: &Path) -> Host {
    let editor = Editor::open(ProjectFiles {
        name: "p".to_owned(),
        root: "src/main.zap".to_owned(),
        files: load_dir(dir).unwrap(),
        std: zap_lang::project::stdlib::embedded(),
        ..ProjectFiles::default()
    })
    .unwrap();
    Host::start(editor, Some(dir.to_path_buf()))
}

fn set(instance: &str, value: &str) -> Operation {
    Operation::SetArgument {
        instance: ObjectPath::parse(instance),
        param: "value".to_owned(),
        value_text: value.to_owned(),
    }
}

fn until(what: &str, holds: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !holds() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_change_is_on_disk_when_it_is_answered() {
    let dir = project("answered");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(dir.join("src/main.zap"), fs::Permissions::from_mode(0o640)).unwrap();
    }
    let host = start(&dir);
    let mut ada = Person::join(&host);
    let place = Operation::SetPlacement {
        instance: ObjectPath::parse("Main.r1"),
        x_nm: 7_000_000,
        y_nm: 1_000_000,
        rot_udeg: 0,
        side: Side::Top,
        locked: false,
    };
    ada.done(Request::Apply(Apply::new(vec![set("Main.r1", "10"), place])));
    assert!(main_of(&dir).contains("value: 10"));
    let board = fs::read_to_string(dir.join("src/main.pcb.zap")).unwrap();
    assert!(board.starts_with("place(r1, at: (7mm, 1mm))\n"), "{board}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(dir.join("src/main.zap"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o640);
    }
    let left: Vec<_> = fs::read_dir(dir.join("src"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left.len(), 2, "{left:?}");
}

#[test]
fn a_statement_being_typed_is_written_after_a_pause_and_when_the_server_stops() {
    let dir = project("typed");
    let host = start(&dir);
    let mut ada = Person::join(&host);
    ada.typed(&dir, "value: 1,", "value: (,");
    assert_eq!(main_of(&dir), MAIN);
    until("the pause", || main_of(&dir).contains("value: (,"));
    ada.typed(&dir, "value: 2,", "value: ((,");
    assert!(!main_of(&dir).contains("value: ((,"));
    drop(host);
    assert!(main_of(&dir).contains("value: ((,"));
}

#[test]
fn a_file_someone_else_wrote_is_merged_not_overwritten() {
    let dir = project("clash");
    // Nobody watches: the server only finds out when it writes.
    let host = start(&dir);
    let mut ada = Person::join(&host);
    fs::write(dir.join("src/main.zap"), MAIN.replace("value: 2", "value: 5")).unwrap();
    ada.done(Request::Apply(Apply::new(vec![set("Main.r1", "10")])));
    assert!(!main_of(&dir).contains("value: 10"));
    ada.wait_for(&Cause::Disk);
    until("both changes", || {
        let text = main_of(&dir);
        text.contains("value: 10") && text.contains("value: 5")
    });
}

#[test]
fn what_is_held_goes_in_as_one_change() {
    let dir = project("held");
    let host = start(&dir);
    let _watcher = watch(&dir, host.handle()).unwrap();
    let mut ada = Person::join(&host);
    zap::server::state::file(&dir, "")
        .map(fs::create_dir_all)
        .unwrap()
        .unwrap();
    fs::write(hold_file(&dir).unwrap(), "").unwrap();
    fs::write(dir.join("src/main.zap"), MAIN.replace("value: 2", "value: 5")).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    fs::write(dir.join("src/main.pcb.zap"), BOARD.replace("(2mm", "(5mm")).unwrap();
    fs::remove_file(hold_file(&dir).unwrap()).unwrap();
    let delta = ada.wait_for(&Cause::Disk);
    assert_eq!(delta.files.len(), 2, "{delta:?}");
    assert!(ada.deltas.iter().all(|d| d.cause != Cause::Disk));
}

/// The system tells of the last file of a batch later than the hold is gone. The pauses end at any point of the watcher's own.
#[test]
fn a_batch_is_one_change_however_soon_it_ends() {
    let dir = project("batches");
    let host = start(&dir);
    let _watcher = watch(&dir, host.handle()).unwrap();
    let mut ada = Person::join(&host);
    let hold = hold_file(&dir).unwrap();
    fs::create_dir_all(hold.parent().unwrap()).unwrap();
    for round in 0..20_u64 {
        fs::write(&hold, "").unwrap();
        let value = format!("value: {}", round + 10);
        fs::write(dir.join("src/main.zap"), MAIN.replace("value: 2", &value)).unwrap();
        std::thread::sleep(Duration::from_millis(50 + 7 * round));
        let at = format!("({}mm", round + 10);
        fs::write(dir.join("src/main.pcb.zap"), BOARD.replace("(2mm", &at)).unwrap();
        fs::remove_file(&hold).unwrap();
        let delta = ada.wait_for(&Cause::Disk);
        assert_eq!(delta.files.len(), 2, "round {round}: {delta:?}");
    }
}
fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `dir` is edited while its branch `other` is checked out; a commit before that closes no undo history.
fn head_moves(dir: &Path) {
    git(dir, &["checkout", "-q", "-b", "other"]);
    fs::write(dir.join("src/main.zap"), MAIN.replace("value: 2", "value: 5")).unwrap();
    git(dir, &["commit", "-qam", "other"]);
    git(dir, &["checkout", "-q", "-"]);

    let host = start(dir);
    let _watcher = watch(dir, host.handle()).unwrap();
    let mut ada = Person::join(&host);
    ada.done(Request::Apply(Apply::new(vec![set("Main.r1", "10")])));
    git(dir, &["commit", "-qam", "mine"]);
    // Longer than the watcher waits for quiet.
    std::thread::sleep(Duration::from_millis(500));
    ada.done(Request::Undo);
    ada.done(Request::Redo);

    git(dir, &["checkout", "-q", "other"]);
    let delta = ada.wait_for(&Cause::Git);
    assert_eq!(delta.files.len(), 1);
    assert!(main_of(dir).contains("value: 5"));
    let reply = ada.ask(Request::Undo).unwrap();
    assert!(
        matches!(&reply, Reply::Failed { code, .. } if code == "ops.nothing_to_undo"),
        "{reply:?}"
    );
}

#[test]
fn a_checkout_is_gits_and_a_commit_changes_nothing() {
    let dir = project("git");
    git(&dir, &["init", "-q"]);
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-qm", "start"]);
    head_moves(&dir);
}

#[test]
fn a_checkout_that_moves_head_late_is_gits_as_well() {
    let dir = project("git-late");
    git(&dir, &["init", "-q"]);
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-qm", "start"]);
    git(&dir, &["checkout", "-q", "-b", "other"]);
    fs::write(dir.join("src/main.zap"), MAIN.replace("value: 2", "value: 5")).unwrap();
    git(&dir, &["commit", "-qam", "other"]);
    git(&dir, &["checkout", "-q", "-"]);

    let host = start(&dir);
    let _watcher = watch(&dir, host.handle()).unwrap();
    let mut ada = Person::join(&host);
    // The two halves of a checkout: files and index, then `HEAD`.
    git(&dir, &["read-tree", "-m", "-u", "HEAD", "other"]);
    std::thread::sleep(3 * zap::server::watch::QUIET);
    fs::write(dir.join(".git/HEAD"), "ref: refs/heads/other\n").unwrap();
    let delta = ada.wait_for(&Cause::Git);
    assert_eq!(delta.files.len(), 1);
}

#[test]
fn a_checkout_in_a_linked_worktree_is_gits_too() {
    let main = project("git-main");
    git(&main, &["init", "-q"]);
    git(&main, &["add", "."]);
    git(&main, &["commit", "-qm", "start"]);
    let dir = main.with_file_name(format!("files-git-linked-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    git(
        &main,
        &["worktree", "add", "-q", "-b", "linked", dir.to_str().unwrap()],
    );
    head_moves(&dir);
}
