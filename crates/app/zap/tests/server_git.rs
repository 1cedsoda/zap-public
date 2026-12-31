// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! A session on a real repository while the `git` program runs next to it: the marks of the files, a merge conflict
//! settled by statement, and the project at an earlier revision.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::common::MANIFEST;
use zap::server::watch::watch;
use zap::server::{Host, InProcess, drain, load_dir};
use zap_base::world::{CommitDisk, Date, Inputs, Root, VPath, Vcs as _, World as _};
use zap_build::project::Project;
use zap_client::{Client, Event};
use zap_fs::GitRepository;
use zap_protocol::{Hello, MarkState, MergeChoice, Reply, Role, Subscription, VcsState};
use zap_session::editor::{Editor, ProjectFiles};

const WAIT: Duration = Duration::from_secs(30);

const MAIN: &str = "\
use std::electrical::Net

component R(value: Int, size: Int = 1) {
  port a: Net
}

module Main() {
  port vin: Net

  let r1 = R(value: 1, size: 1) { a: vin }
}
";

/// A repository with the project in its subdirectory `within`.
struct Repo {
    root: PathBuf,
    dir: PathBuf,
}

impl Repo {
    fn new(name: &str, within: &str) -> Repo {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("git-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let repo = Repo {
            dir: root.join(within),
            root,
        };
        repo.git(&["init", "-q", "-b", "main"]);
        repo.write("zap.toml", MANIFEST);
        repo.write("src/main.zap", MAIN);
        repo.commit("start");
        repo
    }

    fn try_git(&self, args: &[&str]) -> (bool, String) {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
            .args(args)
            .current_dir(&self.root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_COMMITTER_DATE", "2026-03-01T12:00:00Z")
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8(out.stdout).unwrap())
    }

    fn git(&self, args: &[&str]) -> String {
        let (ok, out) = self.try_git(args);
        assert!(ok, "git {args:?}: {out}");
        out
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn main(&self) -> String {
        fs::read_to_string(self.dir.join("src/main.zap")).unwrap()
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-qm", message]);
    }

    /// `main` and `side` each change the value of `r1` and add a part after it.
    fn diverge(&self) {
        let part = |value: &str, name: &str| {
            MAIN.replace("value: 1", value).replace(
                "a: vin }\n",
                &format!("a: vin }}\n  let {name} = R(value: 3) {{ a: vin }}\n"),
            )
        };
        self.git(&["checkout", "-q", "-b", "side"]);
        self.write("src/main.zap", &part("value: 20", "other"));
        self.commit("side");
        self.git(&["checkout", "-q", "main"]);
        self.write("src/main.zap", &part("value: 10", "mine"));
        self.commit("mine");
    }

    fn start(&self) -> Host {
        let editor = Editor::open(ProjectFiles {
            name: "p".to_owned(),
            root: "src/main.zap".to_owned(),
            files: load_dir(&self.dir).unwrap(),
            std: zap_lang::project::stdlib::embedded(),
            ..ProjectFiles::default()
        })
        .unwrap();
        Host::start(editor, Some(self.dir.clone()))
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn join(host: &Host) -> Client<InProcess> {
    let mut client = Client::new(host.handle().in_process());
    client.hello(Hello::new("ada", Role::Writer)).unwrap();
    client.subscribe(Subscription::all(Vec::new())).unwrap();
    drain(&mut client, WAIT, |events| {
        events.iter().any(|e| matches!(e, Event::Synced(_)))
    });
    client
}

/// Waits until the client was told a state for which `holds`.
fn until(client: &mut Client<InProcess>, what: &str, holds: impl Fn(&VcsState) -> bool) -> VcsState {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(state) = client.replica().vcs.as_ref().filter(|s| holds(s)) {
            return state.clone();
        }
        assert!(Instant::now() < deadline, "{what}: {:#?}", client.replica().vcs);
        drain(client, Duration::from_millis(100), |events| {
            events.contains(&Event::Vcs)
        });
    }
}

fn marks(state: &VcsState) -> Vec<(&str, &MarkState)> {
    state.files.iter().map(|f| (f.path.as_str(), &f.state)).collect()
}

/// A merge in conflict while the session is open, settled in it. Not `watched`, the session hears of Git's state only:
/// the order in which that comes before the texts, every time.
fn settles(repo: &Repo, watched: bool) {
    repo.diverge();
    let host = repo.start();
    let _watcher = watched.then(|| watch(&repo.dir, host.handle()).unwrap());
    let mut ada = join(&host);
    until(&mut ada, "a clean start", |s| {
        s.files.is_empty() && s.branch.as_deref() == Some("main")
    });

    assert!(!repo.try_git(&["merge", "side"]).0);
    assert!(repo.main().contains("<<<<<<<"));
    host.handle().look_at_repository();
    let state = until(&mut ada, "the conflict", |s| s.merge.is_some());
    assert_eq!(marks(&state), [("src/main.zap", &MarkState::Conflicted)]);
    let merge = state.merge.unwrap();
    let [value] = &merge.conflicts[..] else {
        panic!("{merge:#?}")
    };
    assert_eq!(
        (value.ours.as_deref(), value.theirs.as_deref()),
        (Some("value: 10"), Some("value: 20"))
    );

    let asked = ada.resolve(merge.id, vec![MergeChoice::Theirs]).unwrap();
    let is_answer = |e: &Event| matches!(e, Event::Replied { id, .. } if *id == asked);
    let events = drain(&mut ada, WAIT, |events| events.iter().any(is_answer));
    let answer = events.into_iter().find(is_answer);
    assert!(
        matches!(
            &answer,
            Some(Event::Replied {
                reply: Reply::Done { .. },
                ..
            })
        ),
        "{answer:?}"
    );
    let text = repo.main();
    assert!(
        text.contains("value: 20") && text.contains("let mine") && text.contains("let other"),
        "{text}"
    );
    assert!(!text.contains("<<<<<<<") && !text.contains(">>>>>>>"), "{text}");
    assert_eq!(repo.git(&["ls-files", "--unmerged"]), "");
    assert_eq!(repo.git(&["diff", "--name-only"]), "", "staged as it is on disk");
    let state = until(&mut ada, "the merge is settled", |s| s.merge.is_none());
    assert_eq!(marks(&state), [("src/main.zap", &MarkState::Modified)]);

    repo.git(&["commit", "-qm", "merged"]);
    host.handle().look_at_repository();
    until(&mut ada, "nothing is left", |s| s.files.is_empty());
}

#[test]
fn a_merge_conflict_is_settled_before_the_watcher_tells_of_its_texts() {
    settles(&Repo::new("settle-unwatched", "."), false);
}

#[test]
fn a_merge_conflict_is_settled_written_and_staged() {
    settles(&Repo::new("settle", "."), true);
}

#[test]
fn a_project_below_the_root_of_its_repository_is_settled_too() {
    settles(&Repo::new("settle-below", "boards/one"), true);
}

#[test]
fn the_marks_follow_git_and_the_disk() {
    let repo = Repo::new("marks", "boards/one");
    repo.write("src/a.zap", "let a = 1\n// one\n// two\n// three\n");
    repo.write("src/b.zap", "let b = 1\n");
    repo.commit("more");
    let host = repo.start();
    let _watcher = watch(&repo.dir, host.handle()).unwrap();
    let mut ada = join(&host);
    until(&mut ada, "clean", |s| s.files.is_empty());

    repo.write("src/main.zap", &MAIN.replace("value: 1", "value: 2"));
    repo.write("src/new.zap", "let new = 1\n");
    fs::remove_file(repo.dir.join("src/b.zap")).unwrap();
    let state = until(&mut ada, "three marks", |s| s.files.len() == 3);
    assert_eq!(
        marks(&state),
        [
            ("src/b.zap", &MarkState::Deleted),
            ("src/main.zap", &MarkState::Modified),
            ("src/new.zap", &MarkState::Added),
        ]
    );
    repo.commit("all of it");
    until(&mut ada, "clean again", |s| {
        s.files.is_empty() && s.commit != state.commit
    });

    repo.git(&["mv", "boards/one/src/a.zap", "boards/one/src/c.zap"]);
    let from = "src/a.zap".to_owned();
    let state = until(&mut ada, "moved", |s| s.files.len() == 1);
    assert_eq!(marks(&state), [("src/c.zap", &MarkState::Moved { from })]);
    repo.git(&["commit", "-qm", "moved"]);

    repo.git(&["checkout", "-q", "-b", "next"]);
    until(&mut ada, "another branch", |s| {
        s.branch.as_deref() == Some("next")
    });
}

/// Reading the state opens files, which must not count as a change of them.
#[test]
fn a_quiet_repository_is_not_read_again_and_again() {
    let repo = Repo::new("quiet", ".");
    let host = repo.start();
    let (tx, rx) = std::sync::mpsc::channel();
    let _watcher = watch(&repo.dir, host.handle()).unwrap();
    let mut other = notify::recommended_watcher(move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    notify::Watcher::watch(&mut other, &repo.dir, notify::RecursiveMode::Recursive).unwrap();
    let mut ada = join(&host);
    repo.write("src/new.zap", "let new = 1\n");
    until(&mut ada, "a mark", |s| s.files.len() == 1);
    // Far longer than the watcher waits for quiet.
    std::thread::sleep(Duration::from_secs(1));
    while rx.try_recv().is_ok() {}
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(rx.try_iter().count(), 0, "somebody still reads the project");
}

#[test]
fn the_project_at_an_earlier_revision_is_a_world() {
    let repo = Repo::new("revision", "boards/one");
    let manifest = "[package]\nname = \"p\"\n\n[dependencies]\nshared = { path = \"../shared\" }\n";
    repo.write("zap.toml", manifest);
    repo.write("../shared/zap.toml", "[package]\nname = \"shared\"\n");
    repo.write("../shared/src/lib.zap", "connection Old {}\n");
    repo.commit("with a dependency");
    repo.git(&["tag", "v1"]);
    repo.write("src/main.zap", "// all new\n");
    fs::remove_dir_all(repo.root.join("boards/shared")).unwrap();
    repo.commit("later");

    let git = GitRepository::open(&repo.dir).unwrap();
    let commit = git.commit("v1").unwrap();
    let disk = CommitDisk::new(&git, commit.id);
    let project = Project::discover(&disk, &repo.dir).unwrap();
    let linked = project.link(&disk, None).unwrap();
    let inputs = Inputs::new().with_today(commit.date);
    let world = project.world(&disk, &linked, inputs).unwrap();
    assert_eq!(world.inputs().today(), Some(Date::new(2026, 3, 1).unwrap()));
    let read = |root: &Root, path: &str| {
        let id = world.resolve(root, &VPath::new(path).unwrap()).unwrap();
        world.source(id).unwrap().text().to_owned()
    };
    assert_eq!(read(&Root::Project, &project.main), MAIN);
    let [shared] = &linked.dirs.keys().collect::<Vec<_>>()[..] else {
        panic!("{linked:?}")
    };
    assert_eq!(
        read(&Root::Dependency((*shared).clone()), "src/lib.zap"),
        "connection Old {}\n"
    );
}
