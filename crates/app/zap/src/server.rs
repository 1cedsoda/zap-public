//! The editor server's adapters (native only): the [`zap_session::editor::Editor`] core runs on its own thread
//! ([`Host`]) and is reached through an in-process channel ([`InProcess`], a [`zap_client::Connection`]) or
//! WebSocket ([`ws`], one JSON message per text frame at `/session`); file watching ([`watch`]) feeds
//! changes on disk into the session, whose own are written to the project directory at once. `zap edit`
//! is [`run`]. A running server says where it is in [`server_file`].

mod confined;
mod disk;
pub(crate) mod documents;
mod error;
mod host;
pub mod owner;
mod packed;
mod proposals;
pub mod queued;
mod repository;
pub mod state;
pub mod trees;
pub mod watch;
pub mod ws;

#[cfg(test)]
mod tests;

use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};

pub use error::ServerError;
pub use host::{Host, HostHandle, InProcess, drain};
use serde::{Deserialize, Serialize};
pub use ws::Limits;

use zap_base::world::{MANIFEST, Root, RootedPath, VPath};
pub use zap_build::project::Project;
use zap_build::project::{Linked, ProjectError};
use zap_fs::OsDisk;
use zap_lang::code::MAX_MODULE;
use zap_lang::project::discover;
use zap_session::editor::{Dependencies, Editor, ProjectFiles};

/// The project files under `dir` (sources, `zap.toml`, and the data the design checks read: `zap.lock`,
/// `supply/*.json`; skipping hidden, build and dependency
/// directories), as (path relative to `dir` with `/`, text), in path order. Files that are not UTF-8 are
/// left out.
pub fn load_dir(dir: &Path) -> Result<Vec<(String, String)>, ServerError> {
    Ok(load_dir_with(dir, &LoadLimits::default())?.files)
}

/// The project of `path` ([`Project::discover`]).
pub fn open(path: &Path) -> Result<Project, ServerError> {
    Project::discover(&OsDisk, path).map_err(|e| ServerError::project(e))
}

/// What an editor session opens for `project`: its files ([`load_dir`]), std (`zap_std` is the directory
/// `ZAP_STD` names), and the files of the projects it depends on, which the session only reads.
pub fn project_files(project: &Project, zap_std: Option<&Path>) -> Result<ProjectFiles, ServerError> {
    let failed = |e| ServerError::project(e);
    let linked = crate::deps::link(project).map_err(failed)?;
    let own = load_dir_with(&project.dir, &LoadLimits::default())?;
    Ok(ProjectFiles {
        name: project.name(),
        root: project.main.clone(),
        files: own.files,
        std: project.std_files(&OsDisk, zap_std).map_err(failed)?,
        dependencies: dependencies(linked).map_err(failed)?,
        modules: own.modules,
        code: crate::code::for_preview(&project.dir),
        releases: Some(crate::releases::GitReleases::new(&project.dir, zap_std)),
        models: None,
        libraries: Some(crate::libraries::KeptLibraries::new()),
        date: crate::date::of_session(crate::date::from_process().as_deref())
            .map_err(|e| ServerError::date(e))?,
    })
}

/// What the projects of `linked` have for a session: their WebAssembly modules, and the other files a build reads.
pub(crate) fn dependencies(linked: Linked) -> Result<Dependencies, ProjectError> {
    let (modules, files) = zap_build::project::dependency_files(&OsDisk, &linked)?
        .into_iter()
        .partition(|(path, _)| discover::is_module(path.path.as_str()));
    Ok(Dependencies {
        files,
        dirs: linked
            .packages
            .keys()
            .filter_map(|id| Some((id.clone(), linked.dirs.get(id)?.clone())))
            .collect(),
        modules,
        links: linked.links,
    })
}

/// How much of a project directory the server takes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadLimits {
    /// More project files than this and the project is refused (`server.too_many_files`): a directory that
    /// big is almost certainly not the project the user meant (a home directory, a checkout of everything).
    pub max_files: usize,
    /// Larger files are left out ([`SkipReason::TooLarge`]); design sources are kilobytes.
    pub max_file_bytes: u64,
}

impl Default for LoadLimits {
    fn default() -> LoadLimits {
        LoadLimits {
            max_files: 10_000,
            max_file_bytes: 8 * 1024 * 1024,
        }
    }
}

/// Why a project file was left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkipReason {
    NotUtf8,
    TooLarge {
        bytes: u64,
    },
    /// A name the project's paths cannot express (a backslash).
    BadName,
    /// The file or directory could not be read (permissions, a race with a delete).
    Unreadable {
        reason: String,
    },
}

/// A file or directory [`load_dir_with`] left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub path: String,
    pub reason: SkipReason,
}

/// The project files of a directory and what was left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    /// As [`load_dir`] returns them.
    pub files: Vec<(String, String)>,
    /// The WebAssembly modules, in path order.
    pub modules: Vec<(RootedPath, Vec<u8>)>,
    /// In path order.
    pub skipped: Vec<Skipped>,
}

/// [`load_dir`] within `limits`, reporting what it left out. Only an unreadable `dir` itself or more than
/// [`LoadLimits::max_files`] files fail.
pub fn load_dir_with(dir: &Path, limits: &LoadLimits) -> Result<Loaded, ServerError> {
    let mut loaded = Loaded::default();
    let entries = fs::read_dir(dir).map_err(|e| ServerError::at(dir, e))?;
    walk(dir, entries, String::new(), limits, &mut loaded)?;
    loaded.files.sort();
    loaded.modules.sort_by(|a, b| a.0.cmp(&b.0));
    loaded.skipped.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(loaded)
}

fn walk(
    dir: &Path,
    entries: fs::ReadDir,
    prefix: String,
    limits: &LoadLimits,
    out: &mut Loaded,
) -> Result<(), ServerError> {
    let skip =
        |out: &mut Loaded, path: String, reason: SkipReason| out.skipped.push(Skipped { path, reason });
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                skip(
                    out,
                    prefix.clone(),
                    SkipReason::Unreadable {
                        reason: e.to_string(),
                    },
                );
                continue;
            }
        };
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let path = entry.path();
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if !zap_lang::project::discover::enters_dir(&name, || path.join(MANIFEST).is_file()) {
                continue;
            }
            match fs::read_dir(&path) {
                Ok(entries) => walk(&path, entries, relative, limits, out)?,
                Err(e) => skip(
                    out,
                    relative,
                    SkipReason::Unreadable {
                        reason: e.to_string(),
                    },
                ),
            }
        } else if kind.is_file() && (discover::is_loaded(&relative) || discover::is_module(&relative)) {
            if name.contains('\\') {
                skip(out, relative, SkipReason::BadName);
                continue;
            }
            let is_module = discover::is_module(&relative);
            let most = if is_module {
                MAX_MODULE as u64
            } else {
                limits.max_file_bytes
            };
            let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if bytes > most {
                skip(out, relative, SkipReason::TooLarge { bytes });
                continue;
            }
            if out.files.len() + out.modules.len() >= limits.max_files {
                return Err(ServerError::too_many_files(
                    dir.display().to_string(),
                    limits.max_files,
                ));
            }
            match fs::read(&path) {
                Ok(data) if is_module => match VPath::new(&relative) {
                    Ok(path) => out.modules.push((RootedPath::new(Root::Project, path), data)),
                    Err(_) => skip(out, relative, SkipReason::BadName),
                },
                Ok(data) => match String::from_utf8(data) {
                    Ok(text) => out.files.push((relative, text)),
                    Err(_) => skip(out, relative, SkipReason::NotUtf8),
                },
                Err(e) => skip(
                    out,
                    relative,
                    SkipReason::Unreadable {
                        reason: e.to_string(),
                    },
                ),
            }
        }
    }
    Ok(())
}

/// What `zap edit` serves.
#[derive(Debug)]
pub struct Serve {
    /// The project directory: changes are written here and it is watched.
    pub dir: PathBuf,
    pub project: ProjectFiles,
    pub listen: SocketAddr,
    /// Take in changes other tools make to the files.
    pub watch: bool,
    /// The token `routes` asks for, left in [`server_file`] for the tools of the same user.
    pub token: String,
    /// Leave the token out of [`server_file`]: only who started the server has it.
    pub secret: bool,
}

/// Where a running editor server of the project in `dir` leaves a [`ServerInfo`], so other tools (`zap mcp`) attach
/// to it instead of starting their own: in the user's [`state`], never in the project.
pub fn server_file(dir: &Path) -> std::io::Result<PathBuf> {
    state::file(dir, SERVER_FILE)
}

const SERVER_FILE: &str = "server.json";

/// The content of [`server_file`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    /// Where the server listens (`127.0.0.1:7461`).
    pub address: SocketAddr,
    pub pid: u32,
    /// Of the `zap` that serves.
    pub version: String,
    /// [`zap_protocol::PROTOCOL_VERSION`] of the server; a client of another one does not attach.
    pub protocol: u32,
    /// What the server asks every client for, if it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// Whom the token was made for; `None` for the owner of the server. Set in the working trees of agents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub participant: Option<String>,
}

impl ServerInfo {
    /// This process, serving at `address`, without a token.
    pub(crate) fn here(address: SocketAddr) -> ServerInfo {
        ServerInfo {
            address,
            pid: std::process::id(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            protocol: zap_protocol::PROTOCOL_VERSION,
            token: None,
            participant: None,
        }
    }
}

impl std::fmt::Debug for ServerInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerInfo")
            .field("address", &self.address)
            .field("pid", &self.pid)
            .field("version", &self.version)
            .field("protocol", &self.protocol)
            .field("token", &self.token.as_ref().map(|_| "<set>"))
            .field("participant", &self.participant)
            .finish()
    }
}

/// The [`server_file`] of this process, readable by its owner only; removed when dropped.
#[derive(Debug)]
pub struct Published {
    path: PathBuf,
    /// The server is the one who writes `zap.lock`.
    _owner: Option<owner::LockOwner>,
}

/// Leaves the [`server_file`] of a server this process runs for the project in `dir`.
pub fn publish(dir: &Path, address: SocketAddr, token: Option<String>) -> std::io::Result<Published> {
    let info = ServerInfo {
        token,
        ..ServerInfo::here(address)
    };
    // First of all: whoever finds the file takes the server for the one who writes `zap.lock`. A command may be writing
    // it right now; it is done soon. A project nobody may write in has a server all the same.
    let owner = owner::own(dir, std::time::Duration::from_secs(5)).ok().flatten();
    let path = announce(dir, &info)?;
    // Last: it goes over every project there ever was.
    state::prune();
    Ok(Published { path, _owner: owner })
}

/// Leaves `info` for the tools that work on the project in `dir`.
pub(crate) fn announce(dir: &Path, info: &ServerInfo) -> std::io::Result<PathBuf> {
    state::write(
        dir,
        SERVER_FILE,
        &format!("{}\n", serde_json::to_string_pretty(info)?),
    )
}

/// What was left for the project in `dir`.
pub(crate) fn info(dir: &Path) -> Option<ServerInfo> {
    serde_json::from_str(&state::read(dir, SERVER_FILE)?).ok()
}

fn read_info(path: &Path) -> Option<ServerInfo> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

impl Drop for Published {
    fn drop(&mut self) {
        // Another server of the project may have started since and left its own.
        if read_info(&self.path).is_some_and(|info| info.pid == std::process::id()) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Makes `.zap/` of the project in `project` and keeps it out of Git. A link there would lead what is written into it
/// somewhere else.
pub(crate) fn keep_out_of_git(project: &Path) -> std::io::Result<()> {
    let dir = project.join(".zap");
    for part in [dir.clone(), dir.join("agents"), dir.join(".gitignore")] {
        if fs::symlink_metadata(&part).is_ok_and(|m| m.is_symlink()) {
            return Err(std::io::Error::other(format!("{} is a link", part.display())));
        }
    }
    fs::create_dir_all(&dir)?;
    let ignore = dir.join(".gitignore");
    if fs::read(&ignore).is_ok_and(|there| there == b"*\n") {
        return Ok(());
    }
    fs::write(ignore, "*\n")
}
/// A running editor server, as its [`server_file`] names it.
#[derive(Clone, PartialEq, Eq)]
pub struct Running {
    /// Where it is reached from this machine.
    pub address: SocketAddr,
    pub token: Option<String>,
}

impl std::fmt::Debug for Running {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Running")
            .field("address", &self.address)
            .field("token", &self.token.as_ref().map(|_| "<set>"))
            .finish()
    }
}

/// What a look at the [`server_file`] of a project finds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Nothing,
    Running(Running),
    /// A server whose protocol is not ours.
    Foreign {
        version: String,
        protocol: u32,
    },
}

/// The editor server of the project in `dir`, if one left its address and answers (a server that was killed leaves its
/// file behind).
pub fn find(dir: &Path) -> Found {
    let Some(info) = info(dir) else {
        return Found::Nothing;
    };
    let address = reachable(info.address);
    let wait = std::time::Duration::from_millis(300);
    if std::net::TcpStream::connect_timeout(&address, wait).is_err() {
        return Found::Nothing;
    }
    if info.protocol != zap_protocol::PROTOCOL_VERSION {
        return Found::Foreign {
            version: info.version,
            protocol: info.protocol,
        };
    }
    Found::Running(Running {
        address,
        token: info.token,
    })
}

/// The running editor server of the project in `dir`, if it speaks this protocol.
pub fn running(dir: &Path) -> Option<Running> {
    match find(dir) {
        Found::Running(running) => Some(running),
        Found::Nothing | Found::Foreign { .. } => None,
    }
}
/// Where this machine reaches a server listening at `address`: loopback when it listens everywhere.
pub(crate) fn reachable(address: SocketAddr) -> SocketAddr {
    let ip = match address.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    SocketAddr::new(ip, address.port())
}

/// Until Ctrl-C or, on Unix, SIGTERM. Without a signal handler the server runs until the process is killed.
async fn stopped() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// The editor core of the project in `dir`, with the CAD kernel of this process for its STEP files.
pub fn editor(files: ProjectFiles, dir: &Path) -> Result<Editor, zap_session::editor::EditorError> {
    let settings = crate::cad::Settings::from_process().in_project(dir);
    Editor::open(ProjectFiles {
        models: Some(std::sync::Arc::new(crate::cad::Importer::new(&settings))),
        ..files
    })
}

/// Opens the project and serves it at `serve.listen` until it is told to stop with the routes `routes` makes from the
/// session and the bound address (`zap::api::router_with`). Clients can connect once `routes` is called; they
/// are answered when it returns.
pub fn run(
    serve: Serve,
    routes: impl FnOnce(HostHandle, SocketAddr) -> Result<axum::Router, ServerError>,
) -> Result<(), ServerError> {
    let editor = editor(serve.project, &serve.dir).map_err(|e| ServerError::editor(e))?;
    let host = Host::start(editor, Some(serve.dir.clone()));
    let _watcher = if serve.watch {
        Some(watch::watch(&serve.dir, host.handle())?)
    } else {
        None
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| ServerError::at(&serve.dir, e))?;
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind(serve.listen)
            .await
            .map_err(|e| ServerError::bind(serve.listen.to_string(), e))?;
        let address = listener
            .local_addr()
            .map_err(|e| ServerError::bind(serve.listen.to_string(), e))?;
        // Before anybody connects: agents of the last run go on with their tokens.
        let app = routes(host.handle(), address)?;
        // Without the file the server is only harder to find.
        let token = (!serve.secret).then_some(serve.token);
        let _published = publish(&serve.dir, address, token).ok();
        axum::serve(ws::no_delay(listener), app)
            .with_graceful_shutdown(stopped())
            .await
            .map_err(|e| ServerError::bind(address.to_string(), e))
    })
}
