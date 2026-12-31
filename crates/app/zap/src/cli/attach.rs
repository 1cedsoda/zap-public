//! Attaching a command to the project's running editor server (docs 11, "Versions between processes"; docs 12, "The
//! CLI attaches"): it then answers from the build the editor keeps warm, and what it changes is a change of the session.

use std::io::Write;
use std::path::Path;
use std::sync::{MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use zap_protocol::context::ContextList;
use zap_protocol::query::FindingList;
use zap_protocol::{Hello, ParticipantKind, Query, QueryResult, Role};

use crate::api::agent::{Agent, Session, Shared};
use crate::api::calls::{self, EditRequest};
use crate::api::{Failure, access};
use crate::cli::Env;
use crate::cli::commands::write_file;
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::write_all;
use crate::server::owner::{self, LockOwner};
use crate::server::{Found, Host, Running, ws::SESSION_PATH};
use zap_base::files::LOCK;
use zap_build::project::Project;
use zap_lang::project::discover;

/// How long a command waits for the editor to lay the board out.
const LAYOUT: Duration = Duration::from_secs(600);
/// A command's place in a session.
pub struct Seat {
    agent: Shared,
    /// The session of a command that found none to join: it ends with the command.
    _own: Option<Host>,
}

impl std::fmt::Debug for Seat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Seat").finish_non_exhaustive()
    }
}

impl Seat {
    pub fn agent(&self) -> MutexGuard<'_, Agent> {
        self.agent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The sources as the session has them now.
    pub fn texts(&self) -> Vec<(String, String)> {
        let mut agent = self.agent();
        agent.sync();
        let files = agent.replica().files.values();
        let sources = files.filter(|f| discover::is_project_file(&f.path));
        sources.map(|f| (f.path.clone(), f.text.clone())).collect()
    }
}

impl From<Failure> for CliError {
    fn from(failure: Failure) -> CliError {
        CliError::agent(failure.code, failure.message)
    }
}

fn hello(role: Role) -> Hello {
    Hello {
        kind: ParticipantKind::Cli,
        ..Hello::new("cli", role)
    }
}

/// Joins the running session of the project in `dir`. `None` when there is none to join: nobody edits the project, `dir`
/// is the worktree of an agent, whose files are not those of the session, or the server speaks another protocol, which
/// `err` is told.
pub fn running(dir: &Path, role: Role, err: &mut dyn Write) -> Result<Option<Seat>, CliError> {
    join(dir, hello(role), err)
}

/// [`running`] as whoever `hello` says.
pub fn join(dir: &Path, hello: Hello, err: &mut dyn Write) -> Result<Option<Seat>, CliError> {
    if crate::server::trees::agent_of(dir).is_some() {
        return Ok(None);
    }
    let cold = |err: &mut dyn Write, why: String| {
        write_all(err, &format!("note: {why}; compiling from the files on disk\n")).map(|()| None)
    };
    let server = match crate::server::find(dir) {
        Found::Nothing => return Ok(None),
        Found::Foreign { version, protocol } => {
            let ours = zap_protocol::PROTOCOL_VERSION;
            let why = format!(
                "the running editor is zap {version} with protocol {protocol}, this is protocol {ours}"
            );
            return cold(err, why);
        }
        Found::Running(server) => server,
    };
    match remote(&server).join_as(hello) {
        Ok(agent) => Ok(Some(Seat { agent, _own: None })),
        Err(failure) => cold(
            err,
            format!("the running editor did not let this in: {}", failure.message),
        ),
    }
}

fn remote(server: &Running) -> Session {
    let url = format!("ws://{}{SESSION_PATH}", server.address);
    Session::Remote(match &server.token {
        Some(token) => format!("{url}?{}={token}", access::TOKEN_PARAM),
        None => url,
    })
}

/// Whether the session builds something else than the default of the project, because somebody chose to.
pub fn shows_a_choice(agent: &mut Agent) -> Result<bool, CliError> {
    Ok(contexts(agent)?.chosen)
}

/// The contexts of the project and what the session builds.
pub fn contexts(agent: &mut Agent) -> Result<ContextList, CliError> {
    match agent.query(Query::Contexts)?.result {
        QueryResult::Contexts(list) => Ok(*list),
        _ => Err(Failure::new("api.protocol", "an unexpected answer").into()),
    }
}
/// The findings of the session with their text once the rules of the board have spoken too; `None` when they do not
/// come, and when the session is
/// about another root file than `main`.
pub fn findings(agent: &mut Agent, main: &str) -> Result<Option<FindingList>, CliError> {
    if agent.info().is_none_or(|info| info.root != main) {
        return Ok(None);
    }
    let query = Query::Findings {
        severity: None,
        path: None,
        file: None,
        code: None,
        rendered: Some(true),
        context: None,
    };
    let deadline = Instant::now() + LAYOUT;
    loop {
        let answer = agent.query(query.clone())?;
        match answer.result {
            QueryResult::Findings(list) if answer.current => return Ok(Some(list)),
            QueryResult::Findings(_) if Instant::now() > deadline => return Ok(None),
            QueryResult::Findings(_) => agent.pause(Duration::from_millis(50)),
            _ => return Err(Failure::new("api.protocol", "an unexpected answer").into()),
        }
    }
}

/// How long a command waits for another one that writes the lock.
const OWNER: Duration = Duration::from_secs(5);

/// The way to write `zap.lock`: only its owner does (docs 20, "One lock writer").
#[derive(Debug)]
pub enum LockWriter {
    /// The running editor server is the owner; it writes what this command changes in the session.
    Session(Seat),
    /// Nobody else is: the command itself.
    Own(LockOwner),
}

impl LockWriter {
    pub fn claim(dir: &Path, err: &mut dyn Write) -> Result<LockWriter, CliError> {
        if let Some(seat) = running(dir, Role::Writer, err)? {
            return Ok(LockWriter::Session(seat));
        }
        match owner::own(dir, OWNER).map_err(|e| CliError::at(dir, e))? {
            Some(owner) => Ok(LockWriter::Own(owner)),
            None => Err(CliError::lock_owner(dir.join(LOCK).display().to_string())),
        }
    }

    pub fn seat(&self) -> Option<&Seat> {
        match self {
            LockWriter::Session(seat) => Some(seat),
            LockWriter::Own(_) => None,
        }
    }

    /// Writes the file `path` of the lock, relative to the project directory.
    pub fn write_at(&self, dir: &Path, path: &str, text: &str) -> Result<(), CliError> {
        match self {
            LockWriter::Session(seat) => {
                let mut agent = seat.agent();
                // One that is not there yet is made by the edit.
                if dir.join(path).exists() {
                    agent.open(path)?;
                }
                let edit = EditRequest {
                    path: path.to_owned(),
                    text: Some(text.to_owned()),
                    intent: Some("write the lock".to_owned()),
                    ..EditRequest::default()
                };
                match calls::edit(&mut agent, &edit)?.proposal {
                    None => Ok(()),
                    Some(_) => Err(CliError::agent(
                        "session.conflict".to_owned(),
                        format!(
                            "somebody changed `{path}` meanwhile; the new one waits in the editor as a proposal"
                        ),
                    )),
                }
            }
            LockWriter::Own(_) => write_file(&dir.join(path), text),
        }
    }
}
/// [`running`], else a session of the command's own on the files on disk, which writes what it changes.
pub fn session(project: &Project, env: &Env, role: Role, err: &mut dyn Write) -> Result<Seat, CliError> {
    if let Some(seat) = running(&project.dir, role, err)? {
        return Ok(seat);
    }
    let files = crate::server::project_files(project, project::zap_std(env).as_deref())
        .map_err(|e| CliError::server(e))?;
    let editor = crate::server::editor(files, &project.dir)
        .map_err(|e| CliError::api(crate::api::ApiError::editor(e)))?;
    let host = Host::start(editor, Some(project.dir.clone()));
    let agent = Session::Local(host.handle()).join_as(hello(role))?;
    Ok(Seat {
        agent,
        _own: Some(host),
    })
}
