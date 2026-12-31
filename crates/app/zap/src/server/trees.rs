//! The participants with tokens of their own and the working trees of agents, as the adapter manages them (docs 12,
//! "Agents in the session"): makes tokens, Git worktrees in `.zap/agents/<name>`, watches them, and keeps what must
//! survive a restart of the server in the project's [`state`], of tokens only the hashes.
//!
//! Git never runs *in* a tree: its `.git` file is the agent's to write and could name a repository whose
//! configuration runs programs. The administrative directory is looked up in the main repository instead.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};

use notify::RecommendedWatcher;
use serde::{Deserialize, Serialize};
use zap_lang::project::discover;
use zap_protocol::{ParticipantId, ParticipantKind, Rights};
use zap_session::editor::{Input, PeerBase, PeerStatus, Remembered};
use zap_session::rights::{Authority, Grant, TokenHash, is_name};

use crate::api::participants::{Checkpoint, Contributor};
use crate::date::now as unix_time;
use crate::server::confined::Confined;
use crate::server::{HostHandle, ServerInfo, state, watch};

/// Why a participant or a working tree could not be made or removed.
#[inception::error]
pub enum TreeError {
    /// The session refused, with its own code.
    #[code("agent.refused")]
    #[description("The session refused the rights.")]
    Refused { code: String, message: String },
    #[code("agent.unknown")]
    #[description("There is no participant with a token and no working tree of that name.")]
    Unknown { name: String },
    #[code("agent.exists")]
    #[description("There is a working tree of that name already; `zap agent stop` removes it.")]
    Exists { path: String },
    #[code("agent.unsaved")]
    #[description("The working tree has changes nothing else has; `--force` drops them.")]
    Unsaved { left: String },
    #[code("agent.git")]
    #[description("Git could not do it. A working tree needs a Git repository with a commit.")]
    Git { command: String, output: String },
    #[code("agent.io")]
    #[description("Reading or writing the working tree failed.")]
    Io {
        path: String,
        #[caused_by]
        source: std::io::Error,
    },
    #[code("agent.unwritten")]
    #[description("Some changes of the session could not be written to disk yet; try again.")]
    Unwritten,
    #[code("agent.server")]
    #[description("The editor server is stopping or has no random numbers.")]
    Server { reason: String },
}

impl TreeError {
    #[track_caller]
    fn at(path: &Path, error: std::io::Error) -> TreeError {
        TreeError::io(path.display().to_string(), error)
    }

    /// The code and one readable line, for an answer.
    pub fn answer(&self) -> (String, String) {
        let what = match self.kind() {
            TreeErrorKind::Refused { code, message } => return (code.clone(), message.clone()),
            TreeErrorKind::Unknown { name } => name.clone(),
            TreeErrorKind::Exists { path } => path.clone(),
            TreeErrorKind::Unsaved { left } => left.clone(),
            TreeErrorKind::Git { command, output } => format!("`git {command}`: {output}"),
            TreeErrorKind::Io { path, source } => format!("{path}: {source}"),
            TreeErrorKind::Server { reason } => reason.clone(),
            TreeErrorKind::Unwritten => return (self.code().to_owned(), self.to_string()),
        };
        (self.code().to_owned(), format!("{self} ({what})"))
    }
}

/// Who gets a token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub name: String,
    #[serde(default = "agent")]
    pub kind: ParticipantKind,
    #[serde(flatten)]
    pub rights: Rights,
    /// The rights end so many seconds from now (instead of `expires`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<u64>,
}

fn agent() -> ParticipantKind {
    ParticipantKind::Agent
}

/// What the one who ordered it gets. The token is told here and nowhere else.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issued {
    pub participant: String,
    pub token: String,
    pub rights: Rights,
    /// The project in the agent's working tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
}

impl std::fmt::Debug for Issued {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Issued")
            .field("participant", &self.participant)
            .field("rights", &self.rights)
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

/// A participant with a token, without it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub name: String,
    pub kind: ParticipantKind,
    pub rights: Rights,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
}

/// The tokens and trees of one running server.
#[derive(Debug)]
pub struct Trees {
    dir: PathBuf,
    handle: HostHandle,
    address: SocketAddr,
    watchers: Mutex<BTreeMap<String, RecommendedWatcher>>,
}

impl Trees {
    /// For the server of the project in `dir` listening at `address`; takes up the participants it had before.
    pub fn open(dir: &Path, handle: HostHandle, address: SocketAddr) -> Trees {
        let trees = Trees {
            dir: dir.canonicalize().unwrap_or_else(|_| dir.to_owned()),
            handle,
            address,
            watchers: Mutex::default(),
        };
        let kept = super::proposals::load(&trees.dir);
        trees.handle.ask(move |core| core.editor.restore_proposals(kept));
        for Remembered { hash, grant, tree } in load(&trees.dir) {
            let id = grant.id.clone();
            // Rights that ended meanwhile are not given again.
            let given = trees
                .handle
                .ask(move |core| core.editor.grant(Authority::Owner, grant, hash));
            if let (Some(Ok(())), Some(base)) = (given, tree) {
                // Without its tree the agent still has its token.
                let _ = trees.resume(&id, base, &hash);
            }
        }
        trees
    }

    fn watchers(&self) -> MutexGuard<'_, BTreeMap<String, RecommendedWatcher>> {
        self.watchers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where the worktree of `name` is.
    fn worktree(&self, name: &str) -> PathBuf {
        self.dir.join(".zap").join("agents").join(name)
    }

    /// Makes a token.
    pub fn issue(&self, order: Order) -> Result<Issued, TreeError> {
        let token = crate::api::login::secret().map_err(|e| TreeError::server(e.to_string()))?;
        let token = format!("zap_{token}");
        let mut rights = order.rights;
        if let Some(seconds) = order.expires_in {
            rights.expires = Some(unix_time().saturating_add(seconds));
        }
        let grant = Grant {
            id: ParticipantId::new(order.name.clone()),
            kind: order.kind,
            rights: rights.clone(),
        };
        let hash = TokenHash::of(&token);
        self.ask(move |core| core.editor.grant(Authority::Owner, grant, hash))?
            .map_err(|d| TreeError::refused(d.code.as_str().to_owned(), d.message))?;
        Ok(Issued {
            participant: order.name,
            token,
            rights,
            dir: None,
        })
    }

    /// Makes a token for an agent and a working tree that starts with what the session has.
    pub fn start(&self, order: Order) -> Result<Issued, TreeError> {
        let mut issued = self.issue(Order {
            kind: ParticipantKind::Agent,
            ..order
        })?;
        match self.make(&issued) {
            Ok(dir) => {
                issued.dir = Some(dir);
                Ok(issued)
            }
            Err(error) => {
                self.revoke(&issued.participant);
                Err(error)
            }
        }
    }

    fn make(&self, issued: &Issued) -> Result<PathBuf, TreeError> {
        let worktree = self.worktree(&issued.participant);
        if worktree.symlink_metadata().is_ok() {
            return Err(TreeError::exists(worktree.display().to_string()));
        }
        let prefix = git(&self.dir, &["rev-parse", "--show-prefix"])?;
        // Before the worktree is there: `.zap/` must be ignored, or Git would show it as a nested repository.
        crate::server::keep_out_of_git(&self.dir).map_err(|e| TreeError::at(&self.dir, e))?;
        let path = worktree.display().to_string();
        git(
            &self.dir,
            &["worktree", "add", "--quiet", "--detach", &path, "HEAD"],
        )?;
        let made = self.fill(issued, &project_in(&worktree, &prefix));
        if made.is_err() {
            let _ = self.drop_worktree(&worktree);
        }
        made
    }

    fn fill(&self, issued: &Issued, dir: &Path) -> Result<PathBuf, TreeError> {
        let at = |e| TreeError::at(dir, e);
        fs::create_dir_all(dir).map_err(at)?;
        let tree = Confined::open(dir).map_err(at)?;
        // What is typed and not written yet belongs to the session's files too.
        let shared = self.ask(|core| {
            core.handle(Input::Idle);
            core.editor.shared_files()
        })?;
        for path in tree.list().map_err(at)? {
            if !shared.contains_key(&path) {
                tree.write(&path, None, 0).map_err(at)?;
            }
        }
        for (path, text) in &shared {
            if tree.read(path).map_err(at)?.as_ref() != Some(text) {
                tree.write(path, Some(text), 0o644).map_err(at)?;
            }
        }
        let info = ServerInfo {
            token: Some(issued.token.clone()),
            participant: Some(issued.participant.clone()),
            ..ServerInfo::here(self.address)
        };
        announce(&tree, &info).map_err(at)?;
        let base = PeerBase {
            files: shared,
            held: BTreeSet::new(),
        };
        self.follow(&ParticipantId::new(issued.participant.clone()), base, tree)?;
        Ok(dir.to_owned())
    }

    /// Follows a tree that was there when the server stopped.
    fn resume(&self, id: &ParticipantId, base: PeerBase, hash: &TokenHash) -> Result<(), TreeError> {
        let prefix = git(&self.dir, &["rev-parse", "--show-prefix"])?;
        let dir = project_in(&self.worktree(&id.0), &prefix);
        let tree = Confined::open(&dir).map_err(|e| TreeError::at(&dir, e))?;
        // The server may be at another address now. The token itself is only in what the tree's tools read.
        if let Some(token) = crate::server::info(&dir)
            .and_then(|i| i.token)
            .filter(|t| TokenHash::of(t).matches(hash))
        {
            let info = ServerInfo {
                token: Some(token),
                participant: Some(id.0.clone()),
                ..ServerInfo::here(self.address)
            };
            announce(&tree, &info).map_err(|e| TreeError::at(&dir, e))?;
        }
        self.follow(id, base, tree)
    }

    fn follow(&self, id: &ParticipantId, base: PeerBase, tree: Confined) -> Result<(), TreeError> {
        let dir = tree.path().to_owned();
        let who = id.clone();
        self.ask(move |core| core.add_tree(who, base, tree))?;
        let watcher = watch::watch_tree(
            &dir,
            self.handle.clone(),
            id.clone(),
            self.admin(&self.worktree(&id.0)),
        )
        .map_err(|e| TreeError::server(e.to_string()))?;
        self.watchers().insert(id.0.clone(), watcher);
        // What was written before the watcher was there.
        self.handle.tree(id);
        Ok(())
    }

    /// Has everything written to disk and says who changed what since the last commit.
    /// The first view of whoever comes next is ready then as well.
    pub fn checkpoint(&self) -> Result<Checkpoint, TreeError> {
        let (uncommitted, scenes) = self.ask(|core| (core.checkpoint(), core.first_view()))?;
        let uncommitted = uncommitted.ok_or_else(TreeError::unwritten)?;
        for scene in &scenes {
            // Only for speed: what fails here is packed, or fails, when a client asks.
            let _ = self.handle.packed.stream(&scene.flat);
            let _ = self.handle.packed.stream(&scene.solids);
        }
        let contributors = uncommitted.contributors.into_iter();
        Ok(Checkpoint {
            contributors: contributors
                .map(|(id, kind)| Contributor { name: id.0, kind })
                .collect(),
            intents: uncommitted.intents,
        })
    }

    /// Who has a token.
    pub fn list(&self) -> Result<Vec<Known>, TreeError> {
        self.ask(|core| {
            let remembered = core.editor.remembered();
            remembered
                .into_iter()
                .map(|r| Known {
                    dir: core.tree(&r.grant.id).map(Path::to_owned),
                    name: r.grant.id.0,
                    kind: r.grant.kind,
                    rights: r.grant.rights,
                })
                .collect()
        })
    }

    /// Takes the token of `name` back; `false` when it has none.
    pub fn revoke(&self, name: &str) -> bool {
        self.watchers().remove(name);
        let id = ParticipantId::new(name);
        self.handle.ask(move |core| core.revoke(&id)).unwrap_or(false)
    }

    /// Ends the agent: its token, and its working tree with all that is only there. That is refused without `force`
    /// when it is more than open proposals already have.
    pub fn stop(&self, name: &str, force: bool) -> Result<(), TreeError> {
        // The name becomes a path that is deleted.
        if !is_name(name) {
            return Err(TreeError::unknown(name.to_owned()));
        }
        let worktree = self.worktree(name);
        let has_tree = fs::symlink_metadata(&worktree).is_ok_and(|m| m.is_dir());
        if has_tree && !force {
            let left = self.left(name, &worktree)?;
            if !left.is_empty() {
                return Err(TreeError::unsaved(left.join(", ")));
            }
        }
        let known = self.revoke(name);
        if has_tree {
            // Where the tools of the tree were told its token; its number is the only thing that would be left there.
            let prefix = git(&self.dir, &["rev-parse", "--show-prefix"]).unwrap_or_default();
            self.drop_worktree(&worktree)?;
            let _ = state::forget(&project_in(&worktree, &prefix));
        }
        if known || has_tree {
            Ok(())
        } else {
            Err(TreeError::unknown(name.to_owned()))
        }
    }

    /// What is only in the worktree: files the session does not take from it, changes it refused, commits no branch
    /// has.
    fn left(&self, name: &str, worktree: &Path) -> Result<Vec<String>, TreeError> {
        let id = ParticipantId::new(name);
        let status = self.ask(move |core| {
            core.read_tree(&id);
            core.editor.peer_status(&id).cloned()
        })?;
        let followed = status.is_some();
        let refused = status.unwrap_or_default().refused;
        let mut left: Vec<String> = refused
            .into_iter()
            .map(|r| r.path)
            .filter(|p| !p.is_empty())
            .collect();
        let Some(admin) = self.admin(worktree) else {
            return Ok(left);
        };
        let prefix = git(&self.dir, &["rev-parse", "--show-prefix"])?;
        let git_dir = format!("--git-dir={}", admin.display());
        let work_tree = format!("--work-tree={}", worktree.display());
        let changed = git(
            &self.dir,
            &[
                &git_dir,
                &work_tree,
                "-c",
                "core.fsmonitor=false",
                "status",
                "--porcelain=v1",
                "-z",
                "--no-renames",
                "--untracked-files=all",
                "--ignore-submodules=all",
            ],
        )?;
        for entry in changed.split('\0') {
            let Some(path) = entry.get(3..) else {
                continue;
            };
            let shared = path
                .strip_prefix(prefix.as_str())
                .is_some_and(discover::is_loaded);
            if !(followed && shared) {
                left.push(path.to_owned());
            }
        }
        let main = git(&self.dir, &["rev-parse", "HEAD"])?;
        let commits = git(
            &self.dir,
            &[
                &git_dir,
                "rev-list",
                "--count",
                "HEAD",
                "--not",
                "--branches",
                "--tags",
                "--remotes",
                &main,
            ],
        )?;
        if commits != "0" {
            left.push(format!("{commits} commit(s) on no branch"));
        }
        Ok(left)
    }

    /// The administrative directory of a worktree, found by what the main repository says.
    fn admin(&self, worktree: &Path) -> Option<PathBuf> {
        let common = git(&self.dir, &["rev-parse", "--git-common-dir"]).ok()?;
        let pointer = worktree.join(".git");
        fs::read_dir(self.dir.join(common).join("worktrees"))
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .find(|admin| {
                fs::read_to_string(admin.join("gitdir")).is_ok_and(|text| Path::new(text.trim()) == pointer)
            })
    }

    fn drop_worktree(&self, worktree: &Path) -> Result<(), TreeError> {
        let admin = self.admin(worktree);
        // Does not follow links in the tree.
        fs::remove_dir_all(worktree).map_err(|e| TreeError::at(worktree, e))?;
        if let Some(admin) = admin {
            fs::remove_dir_all(&admin).map_err(|e| TreeError::at(&admin, e))?;
        }
        Ok(())
    }

    fn ask<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut crate::server::host::Core) -> T + Send + 'static,
    ) -> Result<T, TreeError> {
        self.handle
            .ask(f)
            .ok_or_else(|| TreeError::server("the editor server stopped".to_owned()))
    }
}

/// What an agent is told about its changes, in its tree.
const STATUS_FILE: &str = ".zap/status.json";

/// Tells the tools that run in the tree (`zap mcp`) where the server is, with the agent's token: beside the tree, where
/// neither the agent nor a commit writes it. `.zap/` of the tree is kept out of Git for the status.
fn announce(tree: &Confined, info: &ServerInfo) -> std::io::Result<()> {
    tree.write(".zap/.gitignore", Some("*\n"), 0o644)?;
    crate::server::announce(tree.path(), info).map(drop)
}

/// Whose working tree the project in `dir` is: `zap agent start` made it.
pub fn agent_of(dir: &Path) -> Option<String> {
    crate::server::info(dir)?.participant
}

#[derive(Serialize)]
struct StatusFile<'a> {
    /// The number of the proposal that holds the changes in this tree.
    proposal: Option<u64>,
    /// Changes that are not part of it, and why.
    refused: Vec<Refused<'a>>,
}

#[derive(Serialize)]
struct Refused<'a> {
    path: &'a str,
    code: &'a str,
    message: &'a str,
}

/// Leaves the status of its changes in the agent's tree.
pub(super) fn tell(tree: &Confined, status: &PeerStatus) -> std::io::Result<()> {
    let file = StatusFile {
        proposal: status.proposal.map(|p| p.0),
        refused: status
            .refused
            .iter()
            .map(|r| Refused {
                path: &r.path,
                code: &r.code,
                message: &r.message,
            })
            .collect(),
    };
    let text = format!("{}\n", serde_json::to_string_pretty(&file)?);
    tree.write(STATUS_FILE, Some(&text), 0o644)
}

#[derive(Serialize, Deserialize)]
struct Stored {
    name: String,
    kind: ParticipantKind,
    rights: Rights,
    /// The SHA-256 of the token.
    token_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tree: Option<StoredTree>,
}

#[derive(Serialize, Deserialize)]
struct StoredTree {
    files: BTreeMap<String, String>,
    #[serde(default)]
    held: BTreeSet<String>,
}

const STORE: &str = "participants.json";

/// Keeps the participants with tokens for the next start.
pub(super) fn save(dir: &Path, all: Vec<Remembered>) -> std::io::Result<()> {
    if all.is_empty() && !state::file(dir, STORE)?.exists() {
        return Ok(());
    }
    let stored: Vec<Stored> = all
        .into_iter()
        .map(|r| Stored {
            name: r.grant.id.0,
            kind: r.grant.kind,
            rights: r.grant.rights,
            token_sha256: r.hash.to_string(),
            tree: r.tree.map(|t| StoredTree {
                files: t.files,
                held: t.held,
            }),
        })
        .collect();
    state::write(dir, STORE, &serde_json::to_string(&stored)?).map(drop)
}

fn load(dir: &Path) -> Vec<Remembered> {
    let text = state::read(dir, STORE).unwrap_or_default();
    let stored: Vec<Stored> = serde_json::from_str(&text).unwrap_or_default();
    stored
        .into_iter()
        .filter_map(|s| {
            Some(Remembered {
                hash: TokenHash::parse(&s.token_sha256)?,
                grant: Grant {
                    id: ParticipantId::new(s.name),
                    kind: s.kind,
                    rights: s.rights,
                },
                tree: s.tree.map(|t| PeerBase {
                    files: t.files,
                    held: t.held,
                }),
            })
        })
        .collect()
}

/// The project in a worktree, `prefix` below its root as Git writes it (`boards/power/`, or nothing).
fn project_in(worktree: &Path, prefix: &str) -> PathBuf {
    match prefix.trim_end_matches('/') {
        "" => worktree.to_owned(),
        prefix => worktree.join(prefix),
    }
}
/// Runs Git for the repository `dir` is in and returns what it prints, without the last line end.
fn git(dir: &Path, args: &[&str]) -> Result<String, TreeError> {
    let shown = args
        .iter()
        .filter(|a| !a.starts_with("--git-dir") && !a.starts_with("--work-tree"));
    let command = shown.copied().collect::<Vec<_>>().join(" ");
    let mut run = Command::new("git");
    // Hooks and the like of a repository somebody else may have set up have no part in this.
    run.args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false"]);
    // Set by hooks: they would name another repository than the one of `dir`.
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_PREFIX",
    ] {
        run.env_remove(name);
    }
    let output = run
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| TreeError::git(command.clone(), e.to_string()))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(TreeError::git(command, said));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text.trim_end_matches('\n').to_owned())
}
