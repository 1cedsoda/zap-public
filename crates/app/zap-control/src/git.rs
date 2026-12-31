//! The commits of the sessions on this side of the sandbox: a bare repository per session that takes them from the Git
//! host and from the sandbox, and gives them back.
//!
//! - *The credential stays here.* The sandbox gets and gives bundles, which are files; it talks to no Git host with
//!   anything of ours. Git asks for the credential through a helper ([`credential`]) that answers for the one
//!   repository of the session only.
//! - *Only `zap/<session>` is written,* never by force: what a session pushed stays. Git does not tell a helper which
//!   branch a push is for, so the branch is fixed by the one push command here ([`Repository::push`]).
//! - *A bundle is hostile input.* Its objects are checked (`transfer.fsckObjects`), nothing of it is checked out, and no
//!   hook or configuration of it runs. A few objects can describe a tree with billions of files, so no command here
//!   walks through all files of a commit, and every one has an end in time, output and memory ([`crate::process`]).
//! - *Only what the Git host has on a branch is taken for granted.* Every other commit is looked at before the push
//!   ([`Repository::push`]), wherever the session started: a pull request of a stranger is at the host, too.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::process::Command;

use crate::error::{ControlError, Result};
use crate::process::{self, Limits};
use crate::secret::private_dir;
use crate::session::SessionId;

/// A command that reads and writes here.
const LOCAL: Limits = Limits {
    time: Duration::from_secs(120),
    output: 1 << 20,
    memory: Some(3 << 30),
    file: Some(1 << 30),
};

/// One that talks to the Git host. The size of a repository is limited by its largest file, the pack.
const REMOTE: Limits = Limits {
    time: Duration::from_secs(300),
    ..LOCAL
};

/// New objects of one pause.
const MOST_OBJECTS: u64 = 200_000;

/// What a session's repository may take on disk here, with all its pauses.
const LARGEST: u64 = 3 << 30;

/// The branches of the Git host, as they were when the session began.
const HOSTS: &str = "refs/remotes/origin/";
/// Its default branch.
const DEFAULT: &str = "refs/zap/default";
/// What came out of the sandbox and is not looked at yet.
const INCOMING: &str = "refs/zap/incoming";

/// Files that make the Git host run something with the secrets of the repository when they are pushed to any branch.
/// Names in any case, files or directories.
const PIPELINES: [&str; 29] = [
    ".github",
    ".gitea",
    ".forgejo",
    ".gitlab",
    ".gitlab-ci.yml",
    ".circleci",
    ".woodpecker",
    ".woodpecker.yml",
    ".woodpecker.yaml",
    ".drone.yml",
    ".drone.yaml",
    ".drone.star",
    ".drone.jsonnet",
    ".travis.yml",
    ".buildkite",
    ".semaphore",
    ".cirrus.yml",
    ".cirrus.star",
    ".teamcity",
    ".builds",
    ".build.yml",
    ".azure-pipelines",
    ".azuredevops",
    "azure-pipelines.yml",
    "azure-pipelines.yaml",
    "bitbucket-pipelines.yml",
    "Jenkinsfile",
    "appveyor.yml",
    ".appveyor.yml",
];

/// The repositories sessions may be made from, and how this server gets at them.
#[derive(Clone, Debug)]
pub struct Git {
    /// Each a repository or a prefix that ends with `/`.
    pub allowed: Vec<String>,
    /// Lines of `https://user:token@host/path`, as `git credential-store` keeps them.
    pub credentials: Option<PathBuf>,
    /// This program: the credential helper is one of its commands.
    pub program: PathBuf,
}

impl Git {
    /// Whether sessions may be made from `repo`. Only plain HTTPS addresses and, for tests and local use, absolute
    /// paths: Git has transports that run commands (`ext::`), and an address with a password would show it.
    pub fn allows(&self, repo: &str) -> bool {
        let plain = repo
            .chars()
            .all(|c| c.is_ascii_graphic() && !"@\\?#%'\"".contains(c));
        let shaped = repo.starts_with("https://") || repo.starts_with('/');
        let climbs = repo.split('/').any(|part| part == ".." || part == ".");
        let covered = self.allowed.iter().any(|allowed| {
            if allowed.ends_with('/') {
                repo.len() > allowed.len() && repo.starts_with(allowed.as_str())
            } else {
                repo == allowed
            }
        });
        plain && shaped && !climbs && covered
    }

    fn command(&self, dir: &Path) -> Command {
        let mut git = Command::new("git");
        git.current_dir(dir)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "transfer.fsckObjects=true",
            ]);
        git
    }

    /// A command that talks to the host of `repo`, with the credential for it.
    fn remote(&self, dir: &Path, repo: &str) -> Command {
        let mut git = self.command(dir);
        git.env(
            "GIT_ALLOW_PROTOCOL",
            if repo.starts_with('/') { "file" } else { "https" },
        );
        // An empty helper forgets those before it.
        git.args(["-c", "credential.helper=", "-c", "credential.useHttpPath=true"]);
        if let (Some(file), true) = (&self.credentials, repo.starts_with("https://")) {
            let helper = format!(
                "credential.helper=!{} credential --repo {} --file {}",
                quoted(&self.program.to_string_lossy()),
                quoted(repo),
                quoted(&file.to_string_lossy()),
            );
            git.args(["-c", &helper]);
        }
        git
    }

    /// Fetches `reference` of `repo` (its default branch when `None`) into a new repository at `dir`, where it becomes
    /// the branch of `session`.
    pub async fn open(
        &self,
        dir: &Path,
        repo: &str,
        reference: Option<&str>,
        session: &SessionId,
    ) -> Result<(Repository, String)> {
        if !self.allows(repo) {
            return Err(ControlError::repo_not_allowed(repo.to_owned()));
        }
        let reference = reference.map(Reference::parse).transpose()?;
        private_dir(dir)?;
        let repository = self.repository(dir, repo, session);
        local("init", self.command(dir).args(["init", "--quiet", "--bare", "."])).await?;
        // All branches: what is on one of them is the host's own, see `push`.
        let branches = format!("+refs/heads/*:{HOSTS}*");
        let default = format!("+HEAD:{DEFAULT}");
        let mut fetch = self.remote(dir, repo);
        fetch.args(["fetch", "--quiet", "--no-tags", "--", repo, &branches, &default]);
        process(&mut fetch, "fetch", REMOTE).await?;
        let base = match reference {
            None => repository.commit(DEFAULT).await?,
            Some(reference) => repository.find(&reference).await?,
        };
        let base = base.ok_or_else(|| {
            ControlError::bad_request(format!(
                "the repository has no such branch or tag, and no such commit on a branch: `{}`",
                reference.map_or("HEAD", |r| r.name)
            ))
        })?;
        let mut set = self.command(dir);
        local("update-ref", set.args(["update-ref", &repository.branch, &base])).await?;
        Ok((repository, base))
    }

    /// The repository [`Git::open`] made at `dir`.
    pub fn repository(&self, dir: &Path, repo: &str, session: &SessionId) -> Repository {
        Repository {
            git: self.clone(),
            dir: dir.to_owned(),
            repo: repo.to_owned(),
            branch: format!("refs/heads/{}", session.branch()),
        }
    }
}

/// The commits of one session.
#[derive(Clone, Debug)]
pub struct Repository {
    git: Git,
    dir: PathBuf,
    repo: String,
    branch: String,
}

impl Repository {
    /// The commit `revision` names here.
    async fn commit(&self, revision: &str) -> Result<Option<String>> {
        let name = format!("{revision}^{{commit}}");
        let mut git = self.git.command(&self.dir);
        git.args(["rev-parse", "--verify", "--quiet", "--end-of-options", &name]);
        let output = process::run("git rev-parse", &mut git, LOCAL).await?;
        let commit = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        Ok((output.status.success() && !commit.is_empty()).then_some(commit))
    }

    /// The commit a session starts from. A commit by its number is found only on a branch of the host: nothing else was
    /// fetched, and the host would also give out those of a stranger's pull request.
    async fn find(&self, reference: &Reference<'_>) -> Result<Option<String>> {
        let name = reference.name;
        if reference.branch
            && let Some(commit) = self.commit(&format!("{HOSTS}{name}")).await?
        {
            return Ok(Some(commit));
        }
        let number = (7..=40).contains(&name.len()) && name.chars().all(|c| c.is_ascii_hexdigit());
        if reference.branch
            && reference.tag
            && number
            && let Some(commit) = self.commit(name).await?
        {
            return Ok(Some(commit));
        }
        if !reference.tag {
            return Ok(None);
        }
        let tag = format!("refs/tags/{name}");
        let mut fetch = self.git.remote(&self.dir, &self.repo);
        fetch.args([
            "fetch",
            "--quiet",
            "--no-tags",
            "--",
            &self.repo,
            &format!("+{tag}:{tag}"),
        ]);
        match process(&mut fetch, "fetch", REMOTE).await {
            Ok(_) => self.commit(&tag).await,
            // The branches came a moment ago, so it is the tag that is missing.
            Err(e) if e.code() == "control.git" => Ok(None),
            Err(e) => Err(e),
        }
    }
    /// The last commit of the session's branch.
    pub async fn head(&self) -> Result<String> {
        let mut git = self.git.command(&self.dir);
        local("rev-parse", git.args(["rev-parse", "--verify", &self.branch])).await
    }

    /// Writes the branch as a bundle.
    pub async fn bundle(&self, file: &Path) -> Result<()> {
        let mut git = self.git.command(&self.dir);
        git.args(["bundle", "create", "--quiet"])
            .arg(file)
            .arg(&self.branch);
        local("bundle", &mut git).await.map(drop)
    }

    /// Takes the commits of a bundle the sandbox made. They must go on from the ones that are here.
    pub async fn take(&self, bundle: &Path) -> Result<String> {
        if size(&self.dir) > LARGEST {
            return Err(ControlError::limit(format!(
                "the session's repository has more than {} GB; start a new session",
                LARGEST >> 30
            )));
        }
        let mut git = self.git.command(&self.dir);
        // Paths are a transport of their own.
        git.env("GIT_ALLOW_PROTOCOL", "file")
            .args(["fetch", "--quiet", "--no-tags", "--"])
            .arg(bundle)
            .arg(format!("+{}:{INCOMING}", self.branch));
        local("fetch", &mut git).await?;
        let mut git = self.git.command(&self.dir);
        git.args([
            "rev-list",
            "--objects",
            "--count",
            INCOMING,
            "--not",
            &self.branch,
        ]);
        let new = local("rev-list", &mut git).await?;
        if new.parse::<u64>().unwrap_or(u64::MAX) > MOST_OBJECTS {
            return Err(ControlError::git_refused(format!(
                "a pause with more than {MOST_OBJECTS} new objects"
            )));
        }
        let mut git = self.git.command(&self.dir);
        git.args(["merge-base", "--is-ancestor", &self.branch, INCOMING]);
        if !process::run("git merge-base", &mut git, LOCAL)
            .await?
            .status
            .success()
        {
            return Err(ControlError::git_refused(
                "the branch in the sandbox was rewritten and does not go on from what is pushed".to_owned(),
            ));
        }
        let mut git = self.git.command(&self.dir);
        local("update-ref", git.args(["update-ref", &self.branch, INCOMING])).await?;
        self.head().await
    }

    /// Pushes the branch to the Git host, unless a commit that is on none of the host's own branches changes what the
    /// host runs.
    pub async fn push(&self) -> Result<()> {
        let mut git = self.git.command(&self.dir);
        // Every commit is looked at, also of merged branches: one that takes the change back has still pushed it.
        git.args([
            "log",
            "-1",
            "--format=%h %an",
            "--full-history",
            "-m",
            &self.branch,
            "--not",
        ])
        .arg(format!("--glob={HOSTS}*"))
        .arg("--")
        .args(PIPELINES.map(|name| format!(":(icase){name}")));
        let found = local("log", &mut git).await?;
        if !found.is_empty() {
            let mut git = self.git.command(&self.dir);
            let commit = found.split(' ').next().unwrap_or_default();
            git.args([
                "diff-tree",
                "--root",
                "-m",
                "--no-commit-id",
                "--name-only",
                commit,
                "--",
            ])
            .args(PIPELINES.map(|name| format!(":(icase){name}")));
            let names = local("diff-tree", &mut git).await?;
            return Err(ControlError::git_refused(format!(
                "`{}` (commit {commit}) makes the Git host run something with the repository's secrets; change it \
                 outside of sessions",
                names.lines().next().unwrap_or_default()
            )));
        }
        let to = format!("{0}:{0}", self.branch);
        let mut git = self.git.remote(&self.dir, &self.repo);
        git.args(["push", "--quiet", "--no-verify", "--", &self.repo, &to]);
        process(&mut git, "push", REMOTE).await.map(drop)
    }
}

/// What a session starts from, as somebody wrote it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reference<'a> {
    name: &'a str,
    branch: bool,
    tag: bool,
}

impl<'a> Reference<'a> {
    fn parse(text: &'a str) -> Result<Reference<'a>> {
        let (name, branch, tag) = match (text.strip_prefix("refs/heads/"), text.strip_prefix("refs/tags/")) {
            (Some(name), _) => (name, true, false),
            (_, Some(name)) => (name, false, true),
            _ => (text, true, true),
        };
        // The host has more below `refs/`: pull requests, which anybody makes.
        if name.starts_with("refs/") || !is_reference(name) {
            return Err(ControlError::bad_request(format!(
                "`{text}` is no branch, tag or commit"
            )));
        }
        Ok(Reference { name, branch, tag })
    }
}

/// The bytes of the files below `dir`; links are not followed.
fn size(dir: &Path) -> u64 {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| Some((entry.path(), entry.metadata().ok()?)))
        .map(|(path, meta)| if meta.is_dir() { size(&path) } else { meta.len() })
        .sum()
}

/// Whether `name` can be asked of a Git host and is nothing else than a name there.
fn is_reference(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
    !name.is_empty()
        && name.len() <= 200
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(plain)
        && !name.contains("..")
        && !name.ends_with(".lock")
}

/// For the shell Git runs a helper with.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

async fn local(name: &str, git: &mut Command) -> Result<String> {
    process(git, name, LOCAL).await
}

/// Runs Git and returns what it prints, without the last line end.
async fn process(git: &mut Command, name: &str, limits: Limits) -> Result<String> {
    let output = process::run(&format!("git {name}"), git, limits).await?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(ControlError::git(name.to_owned(), said));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_end_matches('\n')
        .to_owned())
}

/// The credential helper: answers Git's `get` with the line of `file` for `repo`, when Git asks for exactly that
/// repository. Whatever else it asks for (a redirect to another host, a submodule) gets no answer.
pub fn credential(repo: &str, file: &Path, input: impl BufRead, out: &mut dyn Write) -> Result<()> {
    let mut asked = [String::new(), String::new(), String::new()];
    for line in input.lines() {
        let line = line.map_err(|e| ControlError::io("standard input".to_owned(), e))?;
        for (i, name) in ["protocol=", "host=", "path="].iter().enumerate() {
            if let (Some(value), Some(slot)) = (line.strip_prefix(name), asked.get_mut(i)) {
                *slot = value.to_owned();
            }
        }
    }
    let [protocol, host, path] = asked;
    if protocol != "https" || format!("https://{host}/{path}") != repo {
        return Ok(());
    }
    let text = std::fs::read_to_string(file).map_err(|e| ControlError::at(file, e))?;
    let line = text.lines().find_map(|line| {
        let (user, rest) = line.trim().strip_prefix("https://")?.split_once(':')?;
        let (token, place) = rest.split_once('@')?;
        let place = format!("https://{place}");
        let covers = repo == place || repo.starts_with(&format!("{}/", place.trim_end_matches('/')));
        covers.then_some((user, token))
    });
    if let Some((user, token)) = line {
        writeln!(out, "username={user}\npassword={token}")
            .map_err(|e| ControlError::io("standard output".to_owned(), e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
