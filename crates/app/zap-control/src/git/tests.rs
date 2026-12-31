use super::*;

fn git(allowed: &[&str]) -> Git {
    Git {
        allowed: allowed.iter().map(|a| (*a).to_owned()).collect(),
        credentials: None,
        program: PathBuf::from("zap-control"),
    }
}

#[test]
fn only_the_named_repositories_are_opened() {
    let git = git(&[
        "https://github.com/ada/",
        "https://example.com/one.git",
        "/srv/git/",
    ]);
    for repo in [
        "https://github.com/ada/board",
        "https://example.com/one.git",
        "/srv/git/board.git",
    ] {
        assert!(git.allows(repo), "{repo}");
    }
    for repo in [
        "https://github.com/adam/board",
        "https://github.com/ada/",
        "https://github.com/ada/../eve/board",
        "https://user:secret@github.com/ada/board",
        "https://github.com/ada/board?x",
        "https://github.com/ada/%2e%2e/board",
        "http://github.com/ada/board",
        "https://example.com/one.git/more",
        "ext::sh -c id",
        "file:///srv/git/board.git",
        "/etc/passwd",
        "--upload-pack=id",
        "",
    ] {
        assert!(!git.allows(repo), "{repo}");
    }
}

#[test]
fn a_reference_is_a_name() {
    for name in ["main", "feature/x-1", "v1.4", "3f2a9c"] {
        assert!(is_reference(name), "{name}");
    }
    for name in [
        "",
        "-f",
        "+main",
        "a:b",
        "a..b",
        "a b",
        "refs/heads/*",
        "a\nb",
        "x.lock",
    ] {
        assert!(!is_reference(name), "{name}");
    }
}

#[test]
fn the_helper_answers_for_its_repository_only() {
    let dir = std::env::var_os("CARGO_TARGET_TMPDIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let file = dir.join(format!("zap-control-credentials-{}", std::process::id()));
    std::fs::write(&file, "https://x:one@example.com/ada\nhttps://y:two@github.com\n").unwrap();
    let ask = |repo: &str, question: &str| {
        let mut out = Vec::new();
        credential(repo, &file, question.as_bytes(), &mut out).unwrap();
        String::from_utf8(out).unwrap()
    };
    let question = "protocol=https\nhost=github.com\npath=ada/board\n\n";
    assert_eq!(
        ask("https://github.com/ada/board", question),
        "username=y\npassword=two\n"
    );
    let elsewhere = [
        "protocol=https\nhost=evil.example\npath=ada/board\n",
        "protocol=http\nhost=github.com\npath=ada/board\n",
        "protocol=https\nhost=github.com\npath=ada/other\n",
        "protocol=https\nhost=github.com\n",
    ];
    for question in elsewhere {
        assert_eq!(ask("https://github.com/ada/board", question), "", "{question}");
    }
    // `ada` does not cover `adam`.
    let question = "protocol=https\nhost=example.com\npath=adam/x\n";
    assert_eq!(ask("https://example.com/adam/x", question), "");
    std::fs::remove_file(file).unwrap();
}

/// A repository at a Git host, with a branch `main`, and the commits of a stranger's pull request.
struct Remote {
    dir: PathBuf,
}

impl Drop for Remote {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Remote {
    fn new(name: &str) -> Remote {
        let dir = std::env::var_os("CARGO_TARGET_TMPDIR").map_or_else(std::env::temp_dir, PathBuf::from);
        let dir = dir.join(format!("zap-control-git-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("origin.git")).unwrap();
        let remote = Remote { dir };
        remote.git(
            &["init", "--quiet", "--bare", "--initial-branch", "main", "."],
            "",
        );
        let file = remote.git(&["hash-object", "-w", "--stdin"], "// a board\n");
        let tree = remote.git(&["mktree"], &format!("100644 blob {file}\tmain.zap\n"));
        remote.commit("main", &tree, &[]);
        remote
    }

    fn git(&self, args: &[&str], input: &str) -> String {
        let mut child = std::process::Command::new("git")
            .args(["-c", "user.name=O", "-c", "user.email=o@example.com"])
            .args(args)
            .current_dir(self.dir.join("origin.git"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "git {args:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    /// Commits `tree` on `parents` as the branch `name`, or as the reference if it starts with `refs/`.
    fn commit(&self, name: &str, tree: &str, parents: &[&str]) -> String {
        let parents: Vec<&str> = parents.iter().flat_map(|p| ["-p", *p]).collect();
        let commit = self.git(&[&["commit-tree", tree, "-m", name], &parents[..]].concat(), "");
        let name = if name.starts_with("refs/") {
            name.to_owned()
        } else {
            format!("refs/heads/{name}")
        };
        self.git(&["update-ref", &name, &commit], "");
        commit
    }

    /// The tree of `commit` with a workflow.
    fn with_workflow(&self, commit: &str, dir: &str) -> String {
        let file = self.git(&["hash-object", "-w", "--stdin"], "on: push\n");
        let inner = self.git(&["mktree"], &format!("100644 blob {file}\tx.yml\n"));
        let all = self.git(&["ls-tree", commit], "");
        self.git(&["mktree"], &format!("{all}\n040000 tree {inner}\t{dir}\n"))
    }

    fn address(&self) -> String {
        self.dir.join("origin.git").display().to_string()
    }

    async fn open(&self, reference: Option<&str>) -> Result<Repository> {
        let session = SessionId::parse(&crate::secret::name().unwrap()).unwrap();
        let git = git(&[&format!("{}/", self.dir.display())]);
        let mirror = self.dir.join(session.as_str());
        let opened = git.open(&mirror, &self.address(), reference, &session).await;
        opened.map(|(repository, _)| repository)
    }

    /// What a sandbox gives back: the commit `made` on the branch of the session.
    async fn bundle(&self, repository: &Repository, made: &str) -> PathBuf {
        let known = repository.head().await.unwrap();
        self.git(&["update-ref", &repository.branch, made], "");
        let file = self.dir.join("out.bundle");
        let range = format!("{known}..{}", repository.branch);
        self.git(
            &["bundle", "create", "--quiet", file.to_str().unwrap(), &range],
            "",
        );
        self.git(&["update-ref", "-d", &repository.branch], "");
        file
    }

    async fn pushed(&self, repository: &Repository) -> bool {
        let heads = self.git(&["for-each-ref", "--format=%(refname)"], "");
        heads.lines().any(|h| h == repository.branch)
    }
}

/// What only a pull request has is neither a start nor pushed.
#[tokio::test]
async fn a_session_does_not_start_from_a_pull_request() {
    let remote = Remote::new("pull");
    let main = remote.git(&["rev-parse", "main"], "");
    let tree = remote.with_workflow(&main, ".github");
    let stranger = remote.commit("refs/pull/7/head", &tree, &[&main]);
    for reference in [
        "refs/pull/7/head",
        "pull/7/head",
        &stranger,
        &stranger[..12],
        "refs/heads/none",
        "nothing",
    ] {
        let error = remote.open(Some(reference)).await.unwrap_err();
        assert_eq!(error.code(), "control.bad_request", "{reference}");
    }
    for reference in [None, Some("main"), Some("refs/heads/main"), Some(&main[..10])] {
        let repository = remote.open(reference).await.unwrap();
        assert_eq!(repository.head().await.unwrap(), main, "{reference:?}");
    }
}

#[tokio::test]
async fn only_what_a_branch_of_the_host_has_may_bring_a_pipeline() {
    let remote = Remote::new("pipelines");
    let main = remote.git(&["rev-parse", "main"], "");
    let plain = remote.git(&["rev-parse", "main^{tree}"], "");
    let running = remote.with_workflow(&main, ".GitHub");
    // On a tag only: whoever made it need not have been allowed to change the branches.
    let tagged = remote.commit("refs/tags/v1", &running, &[&main]);
    let repository = remote.open(Some("v1")).await.unwrap();
    assert_eq!(repository.head().await.unwrap(), tagged);
    assert_eq!(repository.push().await.unwrap_err().code(), "control.git_refused");

    // Added and taken back, on a side that is merged.
    let repository = remote.open(None).await.unwrap();
    let added = remote.commit("refs/scratch/1", &running, &[&main]);
    let back = remote.commit("refs/scratch/2", &plain, &[&added]);
    let merged = remote.commit("refs/scratch/3", &plain, &[&main, &back]);
    let bundle = remote.bundle(&repository, &merged).await;
    assert_eq!(repository.take(&bundle).await.unwrap(), merged);
    let refused = repository.push().await.unwrap_err();
    assert!(refused.answer().1.contains(".GitHub"), "{:?}", refused.answer());
    assert!(!remote.pushed(&repository).await);

    // The host's own branch has one: a session from it changes nothing about that.
    let own = remote.commit("ci", &running, &[&main]);
    let repository = remote.open(Some("ci")).await.unwrap();
    let edited = remote.commit("refs/scratch/4", &running, &[&own]);
    let bundle = remote.bundle(&repository, &edited).await;
    repository.take(&bundle).await.unwrap();
    repository.push().await.unwrap();
    assert!(remote.pushed(&repository).await);
}

/// Finding 4: a few objects that stand for 32^6 directories of 100 files.
#[tokio::test]
async fn a_tree_bomb_costs_nothing_here() {
    let remote = Remote::new("bomb");
    let main = remote.git(&["rev-parse", "main"], "");
    let file = remote.git(&["hash-object", "-w", "--stdin"], "x\n");
    let files: String = (0..100)
        .map(|i| format!("100644 blob {file}\tf{i:02}\n"))
        .collect();
    let mut tree = remote.git(&["mktree"], &files);
    for _ in 0..6 {
        let level: String = (0..32)
            .map(|i| format!("040000 tree {tree}\td{i:02}\n"))
            .collect();
        tree = remote.git(&["mktree"], &level);
    }
    let bomb = remote.commit("refs/scratch/bomb", &tree, &[&main]);
    let repository = remote.open(None).await.unwrap();
    let bundle = remote.bundle(&repository, &bomb).await;
    let begun = std::time::Instant::now();
    assert_eq!(repository.take(&bundle).await.unwrap(), bomb);
    repository.push().await.unwrap();
    assert!(begun.elapsed() < Duration::from_secs(20), "{:?}", begun.elapsed());
}

#[tokio::test]
async fn a_rewritten_branch_is_refused() {
    let remote = Remote::new("rewritten");
    let plain = remote.git(&["rev-parse", "main^{tree}"], "");
    let repository = remote.open(None).await.unwrap();
    let known = repository.head().await.unwrap();
    let other = remote.commit("refs/scratch/other", &plain, &[]);
    let bundle = remote.bundle(&repository, &other).await;
    assert_eq!(
        repository.take(&bundle).await.unwrap_err().code(),
        "control.git_refused"
    );
    assert_eq!(repository.head().await.unwrap(), known);
}
