//! An agent as a participant of the session: a [`zap_client::Client`] with a replica of files and
//! findings, driven synchronously (send a request, wait for its answer, take in every message that comes
//! before it). The person sees the agent in the participant list (kind `agent`), its selection and the
//! view it looks at, and every change it makes in the history.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::net::TcpStream;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::server::{HostHandle, InProcess};
use serde::Serialize;
use zap_base::diag::Report;
use zap_client::{Client, Connection, ConnectionError};
use zap_protocol::op::Operation;
use zap_protocol::registry::Args;
use zap_protocol::{
    Answer, Apply, ClientMessage, CommandId, Delta, EditText, Hello, Presence, ProposalId, Query, Reply,
    Request, RequestId, Revision, ServerMessage, SessionInfo, Subscription, ViewKey,
};
use zap_session::rights::{Authority, TokenHash};

use crate::api::ApiError;
use crate::api::access::Credential;
use crate::api::http::Caller;

/// How long an agent waits for the answer to one request.
const WAIT: Duration = Duration::from_secs(120);

const NEXT: &str = "sent; accepting it is not your work. Repair the errors in `findings`, make what the task still needs, then ask `ready`";

/// A request the session refused or could not answer, as data (the shape of
/// [`zap_protocol::Reply::Failed`]): HTTP returns it with status 4xx, MCP as a tool error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Failure {
    /// A diagnostic code: the session's (`session.read_only`, `ops.rejected`, `session.stale`) or the
    /// API's (`api.closed`, `api.timeout`, `api.bad_request`, `api.unknown_file`, `api.render`).
    pub code: String,
    pub message: String,
    /// The findings that explain a refusal (an operation that would break the design).
    pub findings: Vec<Report>,
}

impl Failure {
    pub fn new(code: &str, message: impl Into<String>) -> Failure {
        Failure {
            code: code.to_owned(),
            message: message.into(),
            findings: Vec::new(),
        }
    }

    /// The request itself is malformed (`api.bad_request`).
    pub fn bad_request(message: impl Into<String>) -> Failure {
        Failure::new("api.bad_request", message)
    }
}

/// Both directions of a connection to the editor server.
pub trait Link: Send {
    fn send(&mut self, message: ClientMessage) -> Result<(), ConnectionError>;
    /// The next message from the server, waiting up to `timeout`; `None` when none came.
    fn recv(&mut self, timeout: Duration) -> Option<ServerMessage>;

    /// Whether messages can still come.
    fn is_open(&self) -> bool {
        true
    }
}

impl Link for InProcess {
    fn send(&mut self, message: ClientMessage) -> Result<(), ConnectionError> {
        Connection::send(self, message)
    }
    fn recv(&mut self, timeout: Duration) -> Option<ServerMessage> {
        if timeout.is_zero() {
            self.try_recv()
        } else {
            self.recv_timeout(timeout)
        }
    }
}

/// A WebSocket to a running editor server (`ws://127.0.0.1:7461/session`), for agents in another process.
#[derive(Debug)]
pub struct WebSocketLink {
    socket: tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>,
    /// The other side is gone.
    closed: bool,
}

impl WebSocketLink {
    pub fn connect(url: &str) -> Result<WebSocketLink, ApiError> {
        let (socket, _) = tungstenite::connect(url).map_err(|e| ApiError::connect(url.to_owned(), e))?;
        Ok(WebSocketLink {
            socket,
            closed: false,
        })
    }

    fn set_timeout(&mut self, timeout: Duration) {
        if let tungstenite::stream::MaybeTlsStream::Plain(stream) = self.socket.get_mut() {
            // A zero timeout means "block forever" to the OS; the shortest real wait stands in for it.
            let _ = stream.set_read_timeout(Some(timeout.max(Duration::from_millis(1))));
        }
    }
}

impl Link for WebSocketLink {
    fn send(&mut self, message: ClientMessage) -> Result<(), ConnectionError> {
        let text = zap_protocol::encode(&message).map_err(|e| ConnectionError::closed(e.to_string()))?;
        self.socket
            .send(tungstenite::Message::Text(text.into()))
            .map_err(|e| ConnectionError::closed(e.to_string()))
    }

    fn recv(&mut self, timeout: Duration) -> Option<ServerMessage> {
        let deadline = Instant::now() + timeout;
        loop {
            self.set_timeout(deadline.saturating_duration_since(Instant::now()));
            match self.socket.read() {
                Ok(tungstenite::Message::Text(text)) => {
                    if let Ok(message) = zap_protocol::decode_server(text.as_str()) {
                        return Some(message);
                    }
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                    ) =>
                {
                    return None;
                }
                Err(_) => {
                    self.closed = true;
                    return None;
                }
            }
            if Instant::now() >= deadline {
                return None;
            }
        }
    }

    fn is_open(&self) -> bool {
        !self.closed
    }
}

/// The [`Connection`] half of a [`Link`], for the client core.
struct Conn {
    link: Box<dyn Link>,
    /// The operations sent last: what a proposal made of them would cause is asked with them again.
    last: Option<Vec<Operation>>,
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Conn")
    }
}

impl Connection for Conn {
    fn send(&mut self, message: ClientMessage) -> Result<(), ConnectionError> {
        if let Request::Apply(apply) = &message.request {
            self.last = Some(apply.ops.clone());
        }
        self.link.send(message)
    }
}

/// What a change did, as the agent saw it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Outcome {
    /// The session's revision after the change.
    pub revision: Revision,
    /// The files the change touched.
    pub changed_files: Vec<String>,
    /// For a dry run the findings the operations would cause, for an export those about what is made; else the session's
    /// findings after the change.
    pub findings: Vec<Report>,
    /// Set when nothing was committed: the change waits as this proposal, for a person to accept or reject. That is so
    /// for every change of an agent. The findings are then those the change would cause.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposal: Option<ProposalId>,
    /// What to do after a proposal. Small models took one that waits for the end of their work.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<&'static str>,
    /// What an export wrote, project-relative.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub written: Vec<String>,
    /// What an edit of many parts left as it is, with the reason, and which others it changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Report>,
}

/// One agent in the session.
#[derive(Debug)]
pub struct Agent {
    client: Client<Conn>,
    views: BTreeSet<ViewKey>,
    presence: Presence,
    /// The files the agent has read, and of those somebody changed since: the revision and length it read.
    read: BTreeSet<String>,
    missed: BTreeMap<String, (Revision, usize)>,
}

impl Agent {
    /// Joins the session over `link` as the agent `name` (made unique by the server), asking to write, and
    /// subscribes to files and findings.
    pub fn join(link: Box<dyn Link>, name: &str) -> Result<Agent, Failure> {
        Agent::join_as(link, Hello::agent(name))
    }

    /// [`Agent::join`] as whoever `hello` says.
    pub fn join_as(link: Box<dyn Link>, hello: Hello) -> Result<Agent, Failure> {
        let mut agent = Agent {
            client: Client::new(Conn { link, last: None }),
            views: BTreeSet::new(),
            presence: Presence::default(),
            read: BTreeSet::new(),
            missed: BTreeMap::new(),
        };
        let id = agent.client.hello(hello).map_err(closed)?;
        match agent.wait(id)?.0 {
            ServerMessage::Welcome { .. } => {}
            ServerMessage::Reply {
                reply: Reply::Failed { code, message, .. },
                ..
            } => return Err(Failure::new(&code, message)),
            _ => return Err(Failure::new("api.protocol", "no welcome")),
        }
        agent.resubscribe()?;
        Ok(agent)
    }

    /// The session as the agent joined it (project, root component, its own name).
    pub fn info(&self) -> Option<&SessionInfo> {
        self.client.info()
    }

    /// Takes in what the server sent since the last request (changes by others), without waiting.
    pub fn sync(&mut self) {
        while let Some(message) = self.client.connection_mut().link.recv(Duration::ZERO) {
            self.receive(message);
        }
    }

    /// Waits for `time` or until something happens in the session.
    pub fn pause(&mut self, time: Duration) {
        if let Some(message) = self.client.connection_mut().link.recv(time) {
            self.receive(message);
        }
    }

    /// Whether the session may still say something; `false` once its server is gone.
    pub fn is_open(&self) -> bool {
        self.client.connection().link.is_open()
    }
    pub fn replica(&self) -> &zap_client::Replica {
        self.client.replica()
    }

    fn receive(&mut self, message: ServerMessage) {
        if let ServerMessage::Delta(delta) = &message {
            let me = self.client.info().map(|i| i.you.name.as_str());
            let own = delta.cause.by().is_some_and(|by| Some(by) == me);
            for file in delta.files.iter().filter(|f| !own && self.read.contains(&f.path)) {
                if let Some(text) = self.client.replica().text(&file.path) {
                    let seen = (delta.base, text.len());
                    self.missed.entry(file.path.clone()).or_insert(seen);
                }
            }
        }
        self.client.receive(message);
    }

    /// The agent knows the current text of the file.
    pub fn has_read(&mut self, path: &str) {
        self.read.insert(path.to_owned());
        self.missed.remove(path);
    }

    /// The revision and length of the file when the agent read it, if someone else changed it since. A whole new text
    /// is a change of that one, or it would take back what the agent has not seen.
    pub fn last_read(&self, path: &str) -> Option<(Revision, usize)> {
        self.missed.get(path).copied()
    }

    /// Waits for the answer to `id`, taking in everything before it. Returns the answer and the deltas
    /// that arrived meanwhile.
    fn wait(&mut self, id: RequestId) -> Result<(ServerMessage, Vec<Delta>), Failure> {
        let deadline = Instant::now() + WAIT;
        let mut deltas = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Failure::new(
                    "api.timeout",
                    "the editor server did not answer in time",
                ));
            }
            let Some(message) = self.client.connection_mut().link.recv(left) else {
                if Instant::now() < deadline {
                    return Err(Failure::new(
                        "api.closed",
                        "the connection to the editor server closed",
                    ));
                }
                continue;
            };
            let answers = match &message {
                ServerMessage::Welcome { id: i, .. }
                | ServerMessage::Snapshot { id: i, .. }
                | ServerMessage::Reply { id: i, .. }
                | ServerMessage::Answer { id: i, .. }
                | ServerMessage::Opened { id: i, .. } => *i == id,
                ServerMessage::Delta(delta) => {
                    deltas.push(delta.clone());
                    false
                }
                ServerMessage::Participants { .. }
                | ServerMessage::Documents { .. }
                | ServerMessage::Vcs { .. }
                | ServerMessage::Solids { .. }
                | ServerMessage::Contexts { .. }
                | ServerMessage::Modules { .. }
                | ServerMessage::Command { .. }
                | ServerMessage::Fault { .. } => false,
            };
            self.receive(message.clone());
            if answers {
                return Ok((message, deltas));
            }
        }
    }

    fn resubscribe(&mut self) -> Result<(), Failure> {
        let id = self
            .client
            .subscribe(Subscription::all(self.views.iter().cloned().collect()))
            .map_err(closed)?;
        match self.wait(id)?.0 {
            ServerMessage::Snapshot { .. } => Ok(()),
            ServerMessage::Reply {
                reply: Reply::Failed { code, message, .. },
                ..
            } => Err(Failure::new(&code, message)),
            _ => Err(Failure::new("api.protocol", "no snapshot")),
        }
    }

    /// Opens the document `path` (`zap.lock`), so that the replica holds its text; `false` when the project has none.
    pub fn open(&mut self, path: &str) -> Result<bool, Failure> {
        self.sync();
        if self.replica().text(path).is_some() {
            return Ok(true);
        }
        let id = self.client.open(path).map_err(closed)?;
        match self.wait(id)?.0 {
            ServerMessage::Opened { .. } => Ok(true),
            // Not asked of the listing, which comes some time after the snapshot.
            ServerMessage::Reply {
                reply: Reply::Failed { code, .. },
                ..
            } if code == zap_session::editor::codes::UNREADABLE => Ok(false),
            ServerMessage::Reply {
                reply: Reply::Failed { code, message, .. },
                ..
            } => Err(Failure::new(&code, message)),
            _ => Err(Failure::new("api.protocol", "an unexpected answer")),
        }
    }

    /// Subscribes to `view` (once), so the replica holds its scene from now on.
    pub fn watch(&mut self, view: &ViewKey) -> Result<(), Failure> {
        if self.views.insert(view.clone())
            && let Err(failure) = self.resubscribe()
        {
            self.views.remove(view);
            return Err(failure);
        }
        Ok(())
    }

    /// Sends a change request and waits for its reply.
    pub fn change(&mut self, request: Request) -> Result<Outcome, Failure> {
        // Asked before: who watches the proposals may accept one at once, and then it causes nothing any more.
        let foreseen = match &request {
            Request::Apply(apply) if !apply.dry_run => Some(Request::Apply(Apply {
                dry_run: true,
                ..apply.clone()
            })),
            Request::EditText(edit) if !edit.dry_run => Some(Request::EditText(EditText {
                dry_run: true,
                ..edit.clone()
            })),
            _ => None,
        };
        // What is refused here the request itself is refused for.
        let foreseen = foreseen.and_then(|dry| {
            let id = self.send(dry).ok()?;
            self.settled(id, true).ok()
        });
        let dry_run = match &request {
            Request::Apply(apply) => apply.dry_run,
            Request::EditText(edit) => edit.dry_run,
            _ => false,
        };
        let id = self.send(request)?;
        let mut outcome = self.settled(id, dry_run)?;
        if let Some(foreseen) = foreseen.filter(|_| outcome.proposal.is_some()) {
            outcome.findings = foreseen.findings;
        }
        Ok(outcome)
    }

    /// Runs the command `command` that changes the design, with arguments in place of a selection.
    pub fn perform(&mut self, command: CommandId, args: &Args) -> Result<Outcome, Failure> {
        for view in zap_client::command::views(command, args) {
            self.watch(&view)?;
        }
        self.sync();
        if zap_client::command::needs_layout(command)
            && let Some(id) = self.client.refresh_layout().map_err(closed)?
        {
            self.wait(id)?;
        }
        let id = zap_client::command::perform(&mut self.client, command, args)
            .map_err(|e| Failure::new(e.code(), e.message()))?;
        let outcome = self.settled(id, false)?;
        Ok(self.foreseen(outcome))
    }

    /// Who proposed operations should know what they would cause, not only that they wait.
    fn foreseen(&mut self, mut outcome: Outcome) -> Outcome {
        let ops = self.client.connection_mut().last.take();
        if let Some(ops) = ops.filter(|_| outcome.proposal.is_some()) {
            let dry = self.send(Request::Apply(Apply::dry(ops)));
            if let Ok(dry) = dry.and_then(|id| self.settled(id, true)) {
                outcome.findings = dry.findings;
            }
        }
        outcome
    }

    fn settled(&mut self, id: RequestId, dry_run: bool) -> Result<Outcome, Failure> {
        let (message, deltas) = self.wait(id)?;
        match message {
            ServerMessage::Reply {
                reply:
                    Reply::Done {
                        revision,
                        findings,
                        written,
                        notes,
                    },
                ..
            } => {
                let changed: BTreeSet<String> = deltas
                    .iter()
                    .filter(|d| d.revision <= revision)
                    .flat_map(|d| d.files.iter().map(|f| f.path.clone()))
                    .collect();
                Ok(Outcome {
                    revision,
                    changed_files: changed.into_iter().collect(),
                    findings: if dry_run || !written.is_empty() {
                        findings
                    } else {
                        self.client.replica().findings.clone()
                    },
                    proposal: None,
                    next: None,
                    written,
                    notes,
                })
            }
            ServerMessage::Reply {
                reply:
                    Reply::Proposed {
                        revision,
                        proposal,
                        notes,
                    },
                ..
            } => Ok(Outcome {
                revision,
                changed_files: Vec::new(),
                findings: Vec::new(),
                proposal: Some(proposal),
                next: Some(NEXT),
                written: Vec::new(),
                notes,
            }),
            ServerMessage::Reply {
                reply:
                    Reply::Failed {
                        code,
                        message,
                        findings,
                    },
                ..
            } => Err(Failure {
                code,
                message,
                findings,
            }),
            _ => Err(Failure::new("api.protocol", "an unexpected answer")),
        }
    }

    /// Asks about the elaborated design.
    pub fn query(&mut self, query: Query) -> Result<Answer, Failure> {
        let id = self.client.query(query).map_err(closed)?;
        match self.wait(id)?.0 {
            ServerMessage::Answer { answer, .. } => Ok(*answer),
            ServerMessage::Reply {
                reply:
                    Reply::Failed {
                        code,
                        message,
                        findings,
                    },
                ..
            } => Err(Failure {
                code,
                message,
                findings,
            }),
            _ => Err(Failure::new("api.protocol", "an unexpected answer")),
        }
    }

    /// Shows the others what the agent looks at: `selection` (design paths) and, when given, the view.
    pub fn look(&mut self, selection: Vec<String>, view: Option<ViewKey>) {
        let file = self.presence.file.clone().filter(|_| view.is_none());
        let view = view.or_else(|| self.presence.view.clone());
        self.show(selection, view, file);
    }

    /// [`Agent::look`] at the text of `file`.
    pub fn look_in(&mut self, file: Option<&str>) {
        self.show(Vec::new(), None, file.map(str::to_owned));
    }

    fn show(&mut self, selection: Vec<String>, view: Option<ViewKey>, file: Option<String>) {
        let mut presence = Presence {
            selection,
            view,
            viewport: None,
            file,
        };
        if presence.selection.is_empty() {
            presence.selection.clone_from(&self.presence.selection);
        }
        if presence == self.presence {
            return;
        }
        self.presence = presence.clone();
        if let Ok(id) = self.send(Request::Presence(presence)) {
            let _ = self.wait(id);
        }
    }

    fn send(&mut self, request: Request) -> Result<RequestId, Failure> {
        // Ids far above the client's own counter, so the two never meet.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 48);
        let id = RequestId(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        self.client
            .connection_mut()
            .send(ClientMessage { id, request })
            .map_err(closed)?;
        Ok(id)
    }
}

fn closed(error: ConnectionError) -> Failure {
    Failure::new("api.closed", error.to_string())
}

/// An agent shared between requests.
pub type Shared = Arc<Mutex<Agent>>;

/// Locks an agent, also after a panic in another request (the agent's state is the server's).
pub fn lock(agent: &Shared) -> std::sync::MutexGuard<'_, Agent> {
    agent.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How agents reach the session.
#[derive(Clone)]
pub enum Session {
    /// The editor core in this process.
    Local(HostHandle),
    /// The same for the holder of a token, or whatever else the [`Authority`] says.
    As(HostHandle, Authority),
    /// A running editor server, by its WebSocket URL.
    Remote(String),
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Session::Local(_) | Session::As(..) => f.write_str("Local"),
            // The address carries the token.
            Session::Remote(url) => write!(f, "Remote({})", url.split('?').next().unwrap_or_default()),
        }
    }
}

impl Session {
    fn link(&self) -> Result<Box<dyn Link>, Failure> {
        match self {
            Session::Local(handle) => Ok(Box::new(handle.in_process())),
            Session::As(handle, authority) => Ok(Box::new(handle.in_process_as(*authority))),
            Session::Remote(url) => WebSocketLink::connect(url)
                .map(|l| Box::new(l) as Box<dyn Link>)
                .map_err(|e| Failure::new("api.closed", e.to_string())),
        }
    }

    /// A new agent named `name` in the session.
    pub fn join(&self, name: &str) -> Result<Shared, Failure> {
        self.join_as(Hello::agent(name))
    }

    /// Whoever `hello` says in the session.
    pub fn join_as(&self, hello: Hello) -> Result<Shared, Failure> {
        Ok(Arc::new(Mutex::new(Agent::join_as(self.link()?, hello)?)))
    }
}

/// Agents the HTTP API keeps at once: each is a participant of the session with its own replica, and the
/// agent header is free text, so without a bound any client could make the server hold unlimited replicas.
pub const MAX_AGENTS: usize = 32;

/// The longest agent name (`x-zap-agent`).
pub const MAX_AGENT_NAME: usize = 64;

/// The agents of the HTTP API, by the name they asked for (`x-zap-agent`, default `agent`); each joins on
/// its first request and stays while the server runs.
#[derive(Clone, Debug)]
pub struct Agents {
    handle: HostHandle,
    agents: Arc<Mutex<BTreeMap<Key, Shared>>>,
}

/// Whose agent it is: the hash of the token it came with, and without one the name it asked for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    token: Option<String>,
    name: String,
}

impl Key {
    pub fn new(credential: Credential, name: &str) -> Key {
        match credential {
            Credential::Token(hash) => Key {
                token: Some(hash.to_string()),
                name: String::new(),
            },
            Credential::Owner | Credential::Browser => Key {
                token: None,
                name: name.to_owned(),
            },
        }
    }

    /// Whether its token still has rights. Waits for the core.
    pub fn is_live(&self, handle: &HostHandle) -> bool {
        let hash = self.token.as_deref().and_then(TokenHash::parse);
        hash.is_none_or(|hash| {
            let held = handle.ask(move |core| core.editor.holder(&hash).is_some());
            held.unwrap_or(false)
        })
    }
}

impl Agents {
    pub fn new(handle: HostHandle) -> Agents {
        Agents {
            handle,
            agents: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    /// The agent of `caller`, joining it on first use.
    pub fn get(&self, caller: &Caller) -> Result<Shared, Failure> {
        let key = Key::new(caller.credential, &caller.name);
        let mut agents = self.agents.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(agent) = agents.get(&key) {
            return Ok(agent.clone());
        }
        if key.name.len() > MAX_AGENT_NAME {
            return Err(Failure::new(
                "api.bad_request",
                format!("an agent name has at most {MAX_AGENT_NAME} bytes"),
            ));
        }
        if agents.len() >= MAX_AGENTS {
            agents.retain(|key, _| key.is_live(&self.handle));
        }
        if agents.len() >= MAX_AGENTS {
            return Err(Failure::new(
                "api.too_many_agents",
                format!("the HTTP API serves at most {MAX_AGENTS} agents; reuse a name (x-zap-agent)"),
            ));
        }
        let session = Session::As(self.handle.clone(), caller.credential.authority());
        let agent = session.join(&caller.name)?;
        agents.insert(key, agent.clone());
        Ok(agent)
    }
}
