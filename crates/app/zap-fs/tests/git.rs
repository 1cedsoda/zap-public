#![allow(clippy::unwrap_used, clippy::panic)]
//! `GitRepository` against repositories the `git` program makes, and `git` against what it stages.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use zap_base::world::{CommitDisk, Date, Disk as _, FileState, VPath, Vcs as _, VcsErrorKind};
use zap_fs::GitRepository;

struct Repo(PathBuf);

impl Repo {
    fn new(name: &str) -> Repo {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("git-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let repo = Repo(dir.canonicalize().unwrap());
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    /// Runs `git`, whatever its exit status, without the configuration of the machine.
    fn try_git(&self, args: &[&str]) -> (bool, String) {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
            .args(args)
            .current_dir(&self.0)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_COMMITTER_DATE", "2026-03-01T00:30:00+02:00")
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
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-qm", message]);
    }

    fn open(&self) -> GitRepository {
        GitRepository::open(&self.0).unwrap()
    }

    /// The status below `within`: `M path`, `R from -> path`.
    fn status(&self, within: &str) -> Vec<String> {
        let status = self.open().status(&path(within)).unwrap();
        status
            .into_iter()
            .map(|s| match s.state {
                FileState::Added => format!("A {}", s.path),
                FileState::Modified => format!("M {}", s.path),
                FileState::Moved { from } => format!("R {from} -> {}", s.path),
                FileState::Deleted => format!("D {}", s.path),
                FileState::Conflicted => format!("U {}", s.path),
            })
            .collect()
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn path(text: &str) -> VPath {
    VPath::new(text).unwrap()
}

const LONG: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";

#[test]
fn the_status_is_the_difference_to_the_commit_staged_or_not() {
    let repo = Repo::new("status");
    for file in ["same", "changed", "staged", "gone", "gone_staged", "back"] {
        repo.write(&format!("board/{file}.zap"), &format!("{file}\n"));
    }
    repo.write("board/moved.zap", LONG);
    repo.write("board/renamed.zap", &LONG.replace("one", "1"));
    repo.write("other/file.zap", "x\n");
    repo.write(".gitignore", "out/\n");
    repo.commit("first");
    assert_eq!(repo.status(""), Vec::<String>::new());

    repo.write("board/changed.zap", "new\n");
    repo.write("board/staged.zap", "new\n");
    repo.git(&["add", "board/staged.zap"]);
    fs::remove_file(repo.0.join("board/gone.zap")).unwrap();
    repo.git(&["rm", "-q", "board/gone_staged.zap"]);
    // Out of the index, but still there with another text.
    repo.git(&["rm", "-q", "--cached", "board/back.zap"]);
    repo.write("board/back.zap", "again\n");
    // By a file manager, and by Git with a change after it.
    fs::rename(repo.0.join("board/moved.zap"), repo.0.join("board/there.zap")).unwrap();
    repo.git(&["mv", "board/renamed.zap", "board/named.zap"]);
    repo.write("board/named.zap", &LONG.replace("one", "1").replace("two", "2"));
    repo.write("board/new.zap", "brand new\n");
    repo.write("board/new_staged.zap", "also\n");
    repo.git(&["add", "board/new_staged.zap"]);
    // Staged and thrown away again.
    repo.write("board/brief.zap", "brief\n");
    repo.git(&["add", "board/brief.zap"]);
    fs::remove_file(repo.0.join("board/brief.zap")).unwrap();
    repo.write("board/out/generated.zap", "ignored\n");
    repo.write("other/file.zap", "y\n");

    assert_eq!(
        repo.status("board"),
        [
            "M board/back.zap",
            "M board/changed.zap",
            "D board/gone.zap",
            "D board/gone_staged.zap",
            "R board/renamed.zap -> board/named.zap",
            "A board/new.zap",
            "A board/new_staged.zap",
            "M board/staged.zap",
            "R board/moved.zap -> board/there.zap",
        ]
    );
    assert_eq!(repo.status("other"), ["M other/file.zap"]);
}

#[test]
fn a_repository_without_a_commit_has_only_new_files() {
    let repo = Repo::new("unborn");
    repo.write("a.zap", "a\n");
    let head = repo.open().head().unwrap();
    assert_eq!((head.branch.as_deref(), head.commit), (Some("main"), None));
    assert_eq!(repo.status(""), ["A a.zap"]);
    let unknown = repo.open().commit("HEAD").unwrap_err();
    assert!(
        matches!(unknown.kind(), VcsErrorKind::UnknownRevision { .. }),
        "{unknown:?}"
    );
}

#[test]
fn a_past_revision_is_a_directory() {
    let repo = Repo::new("revision");
    repo.write("board/src/main.zap", "old\n");
    repo.write("shared/a.zap", "shared\n");
    repo.commit("first version\n\nwith a body");
    repo.git(&["tag", "v1"]);
    repo.write("board/src/main.zap", "new\n");
    fs::remove_file(repo.0.join("shared/a.zap")).unwrap();
    repo.commit("second");

    let git = repo.open();
    let first = git.commit("v1").unwrap();
    assert_eq!(first, git.commit("main~1").unwrap());
    assert_eq!(first.summary, "first version");
    // Still February in UTC.
    assert_eq!(first.date, Date::new(2026, 3, 1).unwrap());
    assert_eq!(git.head().unwrap().commit, Some(git.commit("HEAD").unwrap().id));

    let disk = CommitDisk::new(&git, first.id);
    assert_eq!(disk.read(&repo.0.join("board/src/main.zap")).unwrap(), b"old\n");
    assert_eq!(
        disk.read(&repo.0.join("board/../shared/a.zap")).unwrap(),
        b"shared\n"
    );
    assert!(disk.read(&repo.0.join("board/src")).is_err());
    assert_eq!(disk.list(&repo.0).unwrap().len(), 2);
}

#[test]
fn the_history_of_a_directory_leaves_out_what_did_not_touch_it() {
    let repo = Repo::new("history");
    repo.write("shared/a.zap", "a\n");
    repo.commit("only shared");
    repo.write("board/main.zap", "1\n");
    repo.commit("board one");
    repo.git(&["switch", "-qc", "side"]);
    repo.write("board/main.zap", "2\n");
    repo.commit("board two");
    repo.git(&["switch", "-q", "main"]);
    repo.write("shared/a.zap", "b\n");
    repo.commit("shared again");
    repo.git(&["merge", "-q", "--no-ff", "-m", "merge", "side"]);

    let git = repo.open();
    let of = |within: &str, count: usize| -> Vec<String> {
        let commits = git.history("HEAD", &path(within), count).unwrap();
        commits.into_iter().map(|c| c.summary).collect()
    };
    assert_eq!(of("board", 9), ["board two", "board one"]);
    assert_eq!(of("board", 1), ["board two"]);
    assert_eq!(of("nowhere", 9), Vec::<String>::new());
    assert_eq!(of("", 9).len(), 5);
    let unknown = git.history("v9", &path("board"), 1).unwrap_err();
    assert!(matches!(unknown.kind(), VcsErrorKind::UnknownRevision { .. }));
}
/// `main` and `side` changed the same line, and `main` removed a file `side` changed.
fn conflicted(name: &str) -> Repo {
    let repo = Repo::new(name);
    repo.write("a.zap", "base\n");
    repo.write("b.zap", "base\n");
    repo.write("dir/kept.zap", "kept\n");
    repo.commit("base");
    repo.git(&["switch", "-qc", "side"]);
    repo.write("a.zap", "theirs\n");
    repo.write("b.zap", "theirs\n");
    repo.commit("side");
    repo.git(&["switch", "-q", "main"]);
    repo.write("a.zap", "ours\n");
    fs::remove_file(repo.0.join("b.zap")).unwrap();
    repo.commit("main");
    let (merged, _) = repo.try_git(&["merge", "side"]);
    assert!(!merged);
    repo
}

#[test]
fn a_conflict_has_three_sides_and_staging_settles_it() {
    let repo = conflicted("conflict");
    assert_eq!(repo.status(""), ["U a.zap", "U b.zap"]);
    let conflicts = repo.open().conflicts(&VPath::root()).unwrap();
    let text = |t: &Option<Vec<u8>>| t.as_ref().map(|t| String::from_utf8(t.clone()).unwrap());
    let sides: Vec<_> = conflicts
        .iter()
        .map(|c| (c.path.as_str(), text(&c.base), text(&c.ours), text(&c.theirs)))
        .collect();
    let some = |t: &str| Some(t.to_owned());
    assert_eq!(
        sides,
        [
            ("a.zap", some("base\n"), some("ours\n"), some("theirs\n")),
            ("b.zap", some("base\n"), None, some("theirs\n")),
        ]
    );
    assert!(repo.open().conflicts(&path("dir")).unwrap().is_empty());

    repo.write("a.zap", "both\n");
    fs::remove_file(repo.0.join("b.zap")).unwrap();
    repo.open().stage(&[path("a.zap"), path("b.zap")]).unwrap();
    assert_eq!(repo.git(&["ls-files", "--unmerged"]), "");
    assert_eq!(repo.git(&["status", "--porcelain"]), "M  a.zap\n");
    // The commit has what was staged, and the directory nobody touched.
    repo.git(&["commit", "-qm", "merged"]);
    assert_eq!(repo.git(&["show", "HEAD:a.zap"]), "both\n");
    assert_eq!(
        repo.git(&["ls-tree", "-r", "--name-only", "HEAD"]),
        "a.zap\ndir/kept.zap\n"
    );
    repo.git(&["fsck", "--strict"]);
    assert_eq!(repo.status(""), Vec::<String>::new());
}

#[test]
fn staging_applies_the_line_ends_git_is_told_to() {
    let repo = conflicted("crlf");
    repo.write(".gitattributes", "*.zap text\n");
    repo.write("a.zap", "one\r\ntwo\r\n");
    repo.open().stage(&[path("a.zap")]).unwrap();
    assert_eq!(repo.git(&["cat-file", "blob", ":a.zap"]), "one\ntwo\n");
}

#[test]
fn staging_waits_for_nobody_forever_and_changes_nothing_then() {
    let repo = conflicted("locked");
    fs::write(repo.0.join(".git/index.lock"), "").unwrap();
    let refused = repo.open().stage(&[path("a.zap")]).unwrap_err();
    assert!(
        matches!(refused.kind(), VcsErrorKind::Failed { .. }),
        "{refused:?}"
    );
    assert!(repo.0.join(".git/index.lock").exists());
    fs::remove_file(repo.0.join(".git/index.lock")).unwrap();
    assert_eq!(repo.status(""), ["U a.zap", "U b.zap"]);
}

#[test]
fn a_linked_worktree_has_its_own_head() {
    let repo = Repo::new("linked");
    repo.write("a.zap", "a\n");
    repo.commit("first");
    let linked = repo.0.join("linked");
    repo.git(&["worktree", "add", "-q", "-b", "agent", "linked"]);
    fs::write(linked.join("a.zap"), "b\n").unwrap();
    let git = GitRepository::open(&linked).unwrap();
    assert_eq!(git.root(), linked);
    assert_eq!(git.head().unwrap().branch.as_deref(), Some("agent"));
    assert_eq!(
        git.git_dir().canonicalize().unwrap(),
        repo.0.join(".git/worktrees/linked")
    );
    assert_eq!(git.status(&VPath::root()).unwrap().len(), 1);
    assert_eq!(git.relative(&linked.join("a.zap")), Some(path("a.zap")));
}
