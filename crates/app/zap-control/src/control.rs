//! The life of a session: made from a repository, running while somebody uses it, paused after a commit and a push,
//! resumed by the next request, removed after a while.
//!
//! What happens to one session happens one after the other ([`Control::turn`]): a request that comes while the session
//! is being paused waits and then resumes it.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zap_protocol::ParticipantKind;

use crate::backend::{Bounded, Said, SessionBackend};
use crate::error::{ControlError, Result};
use crate::git::{Git, Repository};
use crate::secret::{self, Hash};
use crate::session::{NewSession, Person, Session, SessionId, SessionState, Upstream, is_participant, now};
use crate::store::{Entry, Store};

/// How long an editor has to answer after its start: it checks the whole project first.
const READY: Duration = Duration::from_secs(90);
/// How long to wait before an editor that does not answer yet is asked again.
const LOOK: Duration = Duration::from_millis(50);
/// One question to an editor.
const ANSWER: Duration = Duration::from_secs(30);
/// What an editor may answer to such a question. The answer comes out of the sandbox.
const LONGEST_ANSWER: usize = 1 << 20;
/// The commits of one pause.
const LARGEST_BUNDLE: u64 = 512 << 20;
/// What a sandbox lives longer than the idle time: long enough for the commit and the push, so that this service pauses
/// it and not the timeout of the sandbox, which does neither.
const MARGIN: Duration = Duration::from_secs(900);
/// How many times [`Options::patience`] the commit and the push of a pause may take together: the owner of a session
/// waits so long at most for a sandbox that answers slowly or never.
const PAUSE: u32 = 4;
/// The longest an agent's token lives: a forgotten one ends by itself.
const LONGEST_AGENT: u64 = 30 * 24 * 3600;
/// `last_active` is written to the database at most this often.
const NOTED: u64 = 10;

#[derive(Clone, Debug)]
pub struct Options {
    /// For the bare repositories and the files on their way.
    pub data: PathBuf,
    /// Without a request for so long a session is paused.
    pub idle: Duration,
    /// A paused session is removed after so long, if its commits are pushed.
    pub retention: Duration,
    pub max_sessions: usize,
    /// How long one call to the backend may take. A pause as a whole may take [`PAUSE`] times that.
    pub patience: Duration,
}

/// Who asks for a session.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    /// Somebody the gateway knows.
    Person(Person),
    /// The holder of a token made for an agent of the session.
    Agent { token_sha256: String },
}

impl Who {
    /// Whether `other` is the same person or the same agent.
    pub fn is(&self, other: &Who) -> bool {
        match (self, other) {
            (Who::Person(a), Who::Person(b)) => a.name == b.name,
            (Who::Agent { token_sha256: a }, Who::Agent { token_sha256: b }) => a == b,
            _ => false,
        }
    }
}
/// Where a request goes, and with what.
#[derive(Clone, Serialize, Deserialize)]
pub struct Route {
    pub upstream: Upstream,
    /// The person's token in the editor; `None` for an agent, who has its own.
    pub token: Option<String>,
}

impl std::fmt::Debug for Route {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Route")
            .field("upstream", &self.upstream)
            .finish_non_exhaustive()
    }
}

/// A token for an agent outside of the sandbox.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAgent {
    pub name: String,
    /// `propose` unless it says `read`.
    #[serde(default)]
    pub read_only: bool,
    /// Seconds from now.
    pub expires_in: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct IssuedAgent {
    pub name: String,
    pub token: String,
}

impl std::fmt::Debug for IssuedAgent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedAgent")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// What the editor says before a commit (`POST /api/checkpoint`).
#[derive(Debug, Default, Deserialize)]
struct Checkpoint {
    contributors: Vec<Contributor>,
    intents: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Contributor {
    name: String,
    kind: ParticipantKind,
}

/// What this process knows about a session beyond the database; see [`Slot::turn`].
#[derive(Debug, Default)]
struct Turn {
    /// The editor answered since this process started, and the session was not paused after that.
    awake: bool,
    active: u64,
    noted: u64,
    kept: Option<Instant>,
}

/// A session in this process.
#[derive(Debug, Default)]
struct Slot {
    /// Everything about a session happens under it, one after the other.
    turn: tokio::sync::Mutex<Turn>,
    /// The session is being removed: whatever works on it stops ([`here`]), so that nobody has to wait for a sandbox
    /// that does not answer.
    gone: tokio::sync::watch::Sender<bool>,
}

/// Does `work` on the session `id`, unless the session is removed meanwhile.
async fn here<T>(slot: &Slot, id: &SessionId, work: impl Future<Output = Result<T>>) -> Result<T> {
    let mut gone = slot.gone.subscribe();
    tokio::select! {
        biased;
        _ = gone.wait_for(|gone| *gone) => Err(ControlError::unknown_session(id.to_string())),
        done = work => done,
    }
}

#[derive(Debug)]
pub struct Control<B> {
    backend: Bounded<B>,
    store: Store,
    git: Git,
    options: Options,
    http: reqwest::Client,
    slots: Mutex<HashMap<SessionId, Arc<Slot>>>,
}

impl<B: SessionBackend> Control<B> {
    /// Takes over what the database has.
    pub async fn new(
        backend: B,
        store: Store,
        git: Git,
        options: Options,
        http: reqwest::Client,
    ) -> Result<Arc<Control<B>>> {
        for dir in ["", "git", "transfer"] {
            secret::private_dir(&options.data.join(dir))?;
        }
        let control = Arc::new(Control {
            backend: Bounded {
                backend,
                patience: options.patience,
            },
            store,
            git,
            options,
            http,
            slots: Mutex::default(),
        });
        for entry in control.store.all()? {
            // This service ended while it made the session; nobody has worked in it.
            if entry.session.state == SessionState::Starting
                && let Err(error) = control.discard(&entry).await
            {
                // The others do not wait for this one; it is tried again at the next start.
                say(&format!("session {}: {}", entry.session.id, error.answer().1));
            }
        }
        Ok(control)
    }

    fn slot(&self, id: &SessionId) -> Arc<Slot> {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(slots.entry(id.clone()).or_default())
    }

    fn mirror(&self, id: &SessionId) -> PathBuf {
        self.options.data.join("git").join(id.as_str())
    }

    fn repository(&self, entry: &Entry) -> Repository {
        let id = &entry.session.id;
        self.git.repository(&self.mirror(id), &entry.session.repo, id)
    }

    /// The session, if `person` takes part in it. To others it does not exist.
    fn joined(&self, id: &SessionId, person: &str) -> Result<Entry> {
        let entry = self.store.get(id)?;
        if self.store.members(id)?.iter().any(|m| m.name == person) {
            Ok(entry)
        } else {
            Err(ControlError::unknown_session(id.to_string()))
        }
    }

    /// As [`Control::joined`], for what only the owner of the session does.
    fn owned(&self, id: &SessionId, person: &str) -> Result<Entry> {
        let entry = self.joined(id, person)?;
        if entry.session.owner.name == person {
            Ok(entry)
        } else {
            Err(ControlError::forbidden(
                "only the owner of the session does this".to_owned(),
            ))
        }
    }

    /// The sessions `person` takes part in, newest first.
    pub fn sessions(&self, person: &str) -> Result<Vec<Session>> {
        let mut out = Vec::new();
        for entry in self.store.all()? {
            if self
                .store
                .members(&entry.session.id)?
                .iter()
                .any(|m| m.name == person)
            {
                out.push(entry.session);
            }
        }
        Ok(out)
    }

    pub fn session(&self, id: &SessionId, person: &str) -> Result<Session> {
        self.joined(id, person).map(|entry| entry.session)
    }

    // ---- making one ------------------------------------------------------------------------------------------------

    /// Makes a session of `person` and returns when its editor answers. What was made of it is gone again on an error.
    pub async fn create(&self, new: NewSession, person: Person) -> Result<Session> {
        if !person.is_valid() {
            return Err(ControlError::bad_request(
                "the person's name or address cannot be used".to_owned(),
            ));
        }
        if !self.git.allows(&new.repo) {
            return Err(ControlError::repo_not_allowed(new.repo));
        }
        if !is_directory(&new.dir) {
            return Err(ControlError::bad_request(format!(
                "`{}` is no directory of a repository",
                new.dir
            )));
        }
        let id = SessionId::parse(&secret::name()?)
            .ok_or_else(|| ControlError::backend("the new name is no name".to_owned()))?;
        let entry = Entry {
            session: Session {
                id: id.clone(),
                repo: new.repo,
                reference: new.reference.filter(|r| !r.is_empty()),
                dir: new.dir,
                owner: person,
                state: SessionState::Starting,
                created: now(),
                last_active: now(),
                pushed: None,
                trouble: None,
            },
            base: None,
            place: None,
            token: secret::token()?,
        };
        let slot = self.slot(&id);
        let mut turn = slot.turn.lock().await;
        self.store.add_within(&entry, self.options.max_sessions)?;
        if let Err(error) = here(&slot, &id, self.make(&entry)).await {
            // The place may be known to the database only.
            let entry = self.store.get(&id)?;
            self.discard(&entry).await?;
            return Err(error);
        }
        turn.awake = true;
        turn.active = now();
        self.store.set_state(&id, SessionState::Running)?;
        self.store.get(&id).map(|entry| entry.session)
    }

    async fn make(&self, entry: &Entry) -> Result<()> {
        let session = &entry.session;
        let id = &session.id;
        let reference = session.reference.as_deref();
        let (repository, base) = self
            .git
            .open(&self.mirror(id), &session.repo, reference, id)
            .await?;
        let place = self.backend.create(id, &session.owner.name).await?;
        self.store.set_place(id, &place, &base)?;
        let bundle = Transfer(self.options.data.join("transfer").join(format!("{id}.in")));
        repository.bundle(&bundle.0).await?;
        self.backend.put(&place, &bundle.0, "in.bundle").await?;
        let branch = id.branch();
        self.git_in(
            &place,
            &["clone", "--quiet", "--branch", &branch, "../in.bundle", "."],
        )
        .await?;
        self.git_in(&place, &["remote", "set-url", "origin", &session.repo])
            .await?;
        self.backend.start(&place, &session.dir, &entry.token).await?;
        self.ready(&place, &entry.token).await.map(drop)
    }

    /// Runs Git in the sandbox, where nothing of the repository's configuration may keep it from working.
    async fn git_in(&self, place: &str, args: &[&str]) -> Result<Said> {
        let mut command = vec![
            "git",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgSign=false",
        ];
        command.extend(args);
        let said = self.backend.run(place, &command).await?;
        if said.code == 0 {
            return Ok(said);
        }
        let name = args
            .iter()
            .find(|a| !a.starts_with('-') && !a.contains('='))
            .copied()
            .unwrap_or("git");
        Err(ControlError::git(
            format!("{name} (in the sandbox)"),
            shortened(&said.stderr, 2000),
        ))
    }

    /// Removes a session with everything of it here, but not its branch at the Git host.
    async fn discard(&self, entry: &Entry) -> Result<()> {
        if let Some(place) = &entry.place {
            self.backend.remove(place).await?;
        }
        let mirror = self.mirror(&entry.session.id);
        match std::fs::remove_dir_all(&mirror) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(ControlError::at(&mirror, e)),
            _ => {}
        }
        self.store.remove(&entry.session.id)
    }

    // ---- the editor ------------------------------------------------------------------------------------------------

    /// Asks an editor with its owner token.
    async fn ask(
        &self,
        upstream: &Upstream,
        method: reqwest::Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<(u16, Vec<u8>)> {
        let mut request = self
            .http
            .request(method, format!("{}{path}", upstream.base))
            .bearer_auth(token)
            .timeout(ANSWER);
        for (name, value) in &upstream.headers {
            request = request.header(name, value);
        }
        if let Some(body) = &body {
            request = request.json(body);
        }
        let mut answer = request.send().await.map_err(|e| ControlError::request(e))?;
        let mut text = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(|e| ControlError::request(e))? {
            if text.len() + chunk.len() > LONGEST_ANSWER {
                return Err(ControlError::editor(format!(
                    "`{path}` answers with more than {LONGEST_ANSWER} bytes"
                )));
            }
            text.extend_from_slice(&chunk);
        }
        Ok((answer.status().as_u16(), text))
    }

    async fn tell<T: DeserializeOwned>(
        &self,
        up: &Upstream,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<T> {
        let (status, text) = self.ask(up, reqwest::Method::POST, path, token, body).await?;
        if status != 200 {
            let said = shortened(&String::from_utf8_lossy(&text), 500);
            return Err(ControlError::editor(format!("`{path}` answers {status}: {said}")));
        }
        serde_json::from_slice(&text).map_err(|e| ControlError::editor(format!("`{path}`: {e}")))
    }

    /// Asks once whether the editor answers to its owner token; the inner error is why it does not.
    async fn answers(&self, place: &str, token: &str) -> Result<std::result::Result<Upstream, String>> {
        let Some(upstream) = self.backend.upstream(place).await? else {
            return Ok(Err("it has no address".to_owned()));
        };
        let asked = self.ask(&upstream, reqwest::Method::GET, "/api/participants", token, None);
        Ok(match asked.await {
            Ok((200, _)) => Ok(upstream),
            Ok((status, _)) => Err(format!("it answers {status}")),
            Err(error) => Err(error.answer().1),
        })
    }

    /// Waits until the editor answers to its owner token.
    async fn ready(&self, place: &str, token: &str) -> Result<Upstream> {
        let end = Instant::now() + READY;
        loop {
            let last = match self.answers(place, token).await? {
                Ok(upstream) => return Ok(upstream),
                Err(why) => why,
            };
            if Instant::now() > end {
                return Err(ControlError::editor(format!(
                    "no answer in {} s: {last}",
                    READY.as_secs()
                )));
            }
            tokio::time::sleep(LOOK).await;
        }
    }

    /// Makes sure that the editor of the session runs. With `doubt` a session that should be awake is looked at too.
    async fn wake(&self, entry: &Entry, turn: &mut Turn, doubt: bool) -> Result<Upstream> {
        let id = &entry.session.id;
        let place = entry
            .place
            .as_deref()
            .ok_or_else(|| ControlError::backend(format!("the session {id} has no place")))?;
        if turn.awake
            && !doubt
            && let Some(upstream) = self.backend.upstream(place).await?
        {
            return Ok(upstream);
        }
        turn.awake = false;
        let lasting = self.options.idle + MARGIN;
        let start = Instant::now();
        self.backend.wake(place, lasting).await?;
        let woken = start.elapsed();
        // In a sandbox that slept the editor goes on. Asking it is quicker than having its processes listed first.
        let upstream = match self.answers(place, &entry.token).await? {
            Ok(upstream) => upstream,
            Err(why) => {
                say(&format!("session {id}: its editor is started again: {why}"));
                self.backend
                    .start(place, &entry.session.dir, &entry.token)
                    .await?;
                self.ready(place, &entry.token).await?
            }
        };
        // The budget of docs/11 and whose part of it this was: the sandbox service's, or the editor's.
        say(&format!(
            "session {id}: awake after {} ms, {} of them its place",
            start.elapsed().as_millis(),
            woken.as_millis()
        ));
        turn.awake = true;
        turn.kept = Some(Instant::now());
        self.store.set_awake(id)?;
        Ok(upstream)
    }

    // ---- requests --------------------------------------------------------------------------------------------------

    /// Where a request of `who` goes; a paused session is resumed for it. The caller sets `doubt` after the editor did
    /// not answer, or not to the token it got here.
    pub async fn route(&self, id: &SessionId, who: &Who, doubt: bool) -> Result<Route> {
        self.may_enter(id, who)?;
        let slot = self.slot(id);
        let work = async {
            let start = Instant::now();
            let mut turn = slot.turn.lock().await;
            let slept = !turn.awake;
            // Read again: the session may be gone since.
            self.may_enter(id, who)?;
            let entry = self.store.get(id)?;
            if entry.session.state == SessionState::Starting {
                return Err(ControlError::unknown_session(id.to_string()));
            }
            let upstream = self.wake(&entry, &mut turn, doubt).await?;
            if let Err(error) = self.settle(&entry, &upstream).await {
                // Whom it is about is out already: no token of theirs is let in or handed out here.
                say(&format!("session {id}: {}", error.answer().1));
            }
            self.touch(&entry, &mut turn).await?;
            let token = match who {
                Who::Agent { .. } => None,
                Who::Person(person) => Some(self.person_token(&entry, &upstream, person, doubt).await?),
            };
            if slept {
                let after = start.elapsed().as_millis();
                say(&format!(
                    "session {id}: the first request goes on after {after} ms"
                ));
            }
            Ok(Route { upstream, token })
        };
        here(&slot, id, work).await
    }

    fn may_enter(&self, id: &SessionId, who: &Who) -> Result<()> {
        match who {
            Who::Person(person) => self.joined(id, &person.name).map(drop),
            Who::Agent { token_sha256 } => {
                let known = self.store.agents(id, now())?;
                let given = Hash::parse(token_sha256);
                if given.is_some() && known.iter().any(|(_, hash)| Hash::parse(hash) == given) {
                    Ok(())
                } else {
                    Err(ControlError::unauthorized())
                }
            }
        }
    }

    /// The token `person` has in the editor. The owner token never answers a request from outside.
    async fn person_token(
        &self,
        entry: &Entry,
        up: &Upstream,
        person: &Person,
        doubt: bool,
    ) -> Result<String> {
        let id = &entry.session.id;
        if let Some(token) = self.store.member_token(id, &person.name)? {
            let good = !doubt || {
                let asked = self
                    .ask(up, reqwest::Method::GET, "/api/files", &token, None)
                    .await;
                asked.is_ok_and(|(status, _)| status != 401)
            };
            if good {
                return Ok(token);
            }
        }
        // The editor may know the name from a token that is lost here.
        self.withdraw(entry, up, &person.name).await?;
        let order = json!({ "name": person.name, "kind": ParticipantKind::Human, "level": "write" });
        let issued: Issued = self
            .tell(up, "/api/participants", &entry.token, Some(order))
            .await?;
        self.store.set_member_token(id, &person.name, &issued.token)?;
        Ok(issued.token)
    }

    /// Somebody works in the session.
    async fn touch(&self, entry: &Entry, turn: &mut Turn) -> Result<()> {
        turn.active = now();
        if turn.active >= turn.noted + NOTED {
            self.store.set_active(&entry.session.id, turn.active)?;
            turn.noted = turn.active;
        }
        let due = turn.kept.is_none_or(|at| at.elapsed() > MARGIN / 3);
        if due && let Some(place) = &entry.place {
            self.backend.keep(place, self.options.idle + MARGIN).await?;
            turn.kept = Some(Instant::now());
        }
        Ok(())
    }

    /// Asked for every open connection again and again: whether `who` may still be in the session; `worked` when
    /// something was sent. Resumes nothing.
    pub async fn look(&self, id: &SessionId, who: &Who, worked: bool) -> Result<()> {
        self.may_enter(id, who)?;
        if !worked {
            return Ok(());
        }
        let slot = self.slot(id);
        let work = async {
            let mut turn = slot.turn.lock().await;
            let entry = self.store.get(id)?;
            if turn.awake {
                self.touch(&entry, &mut turn).await?;
            }
            Ok(())
        };
        here(&slot, id, work).await
    }

    // ---- who is in a session ---------------------------------------------------------------------------------------

    /// Ends every token `name` has in the session, and the connections made with them. This is the one way out, for
    /// agents and for people. First here, which works at once and whatever the sandbox does: nothing with the token gets
    /// through any more. Then in the editor, which closes its connections; if it sleeps, before anybody else gets in.
    async fn revoke(&self, id: &SessionId, name: &str) -> Result<()> {
        self.store.revoke(id, name)?;
        let slot = self.slot(id);
        let work = async {
            let mut turn = slot.turn.lock().await;
            let entry = self.store.get(id)?;
            if turn.awake {
                let upstream = self.wake(&entry, &mut turn, false).await?;
                self.settle(&entry, &upstream).await?;
            }
            Ok(())
        };
        here(&slot, id, work).await
    }

    /// Tells the editor whose rights ended.
    async fn settle(&self, entry: &Entry, up: &Upstream) -> Result<()> {
        for name in self.store.revoked(&entry.session.id)? {
            self.withdraw(entry, up, &name).await?;
            self.store.settled(&entry.session.id, &name)?;
        }
        Ok(())
    }

    /// Takes the token of `name` back in the editor, if it has one there.
    async fn withdraw(&self, entry: &Entry, up: &Upstream, name: &str) -> Result<()> {
        let path = format!("/api/participants/{name}");
        let (status, text) = self
            .ask(up, reqwest::Method::DELETE, &path, &entry.token, None)
            .await?;
        if matches!(status, 200 | 404) {
            return Ok(());
        }
        let said = shortened(&String::from_utf8_lossy(&text), 500);
        Err(ControlError::editor(format!("`{path}` answers {status}: {said}")))
    }

    /// Ends the tokens of a person the gateway does not know any more. As a member they stay, by their name.
    pub async fn leave(&self, id: &SessionId, person: &str) -> Result<()> {
        self.joined(id, person)?;
        self.revoke(id, person).await
    }

    /// Takes a person out of a session of `by`.
    pub async fn remove_member(&self, id: &SessionId, by: &str, name: &str) -> Result<()> {
        let entry = self.owned(id, by)?;
        if entry.session.owner.name == name {
            return Err(ControlError::bad_request(
                "the owner stays; remove the session".to_owned(),
            ));
        }
        if !self.store.remove_member(id, name)? {
            return Err(ControlError::bad_request(format!(
                "`{name}` is not in the session"
            )));
        }
        self.revoke(id, name).await
    }

    /// Ends the token of an agent of a session of `by`.
    pub async fn remove_agent(&self, id: &SessionId, by: &str, name: &str) -> Result<()> {
        self.owned(id, by)?;
        if !self.store.has_agent(id, name)? {
            return Err(ControlError::bad_request(format!(
                "there is no agent `{name}` in the session"
            )));
        }
        self.revoke(id, name).await
    }

    /// Lets `person` into a session of `by`.
    pub fn invite(&self, id: &SessionId, by: &str, person: &Person) -> Result<()> {
        self.owned(id, by)?;
        if !person.is_valid() {
            return Err(ControlError::bad_request(
                "the person's name or address cannot be used".to_owned(),
            ));
        }
        if self.store.has_agent(id, &person.name)? {
            return Err(ControlError::bad_request(format!(
                "`{}` is an agent of the session",
                person.name
            )));
        }
        self.store.add_member(id, person)
    }

    /// Makes a token for an agent that reaches the session through the gateway.
    pub async fn add_agent(&self, id: &SessionId, by: &str, new: &NewAgent) -> Result<IssuedAgent> {
        self.owned(id, by)?;
        if !is_participant(&new.name) {
            return Err(ControlError::bad_request(format!(
                "`{}` is no name for an agent",
                new.name
            )));
        }
        if !(1..=LONGEST_AGENT).contains(&new.expires_in) {
            return Err(ControlError::bad_request(format!(
                "`expires_in` is from 1 to {LONGEST_AGENT} seconds"
            )));
        }
        // The editor would replace the person's token by the agent's.
        if self.store.members(id)?.iter().any(|m| m.name == new.name) {
            return Err(ControlError::bad_request(format!(
                "`{}` is a person of the session",
                new.name
            )));
        }
        let slot = self.slot(id);
        let work = async {
            let mut turn = slot.turn.lock().await;
            if self
                .store
                .agents(id, now())?
                .iter()
                .any(|(name, _)| *name == new.name)
            {
                return Err(ControlError::bad_request(format!(
                    "there is an agent `{}` already; end it first",
                    new.name
                )));
            }
            let entry = self.store.get(id)?;
            let upstream = self.wake(&entry, &mut turn, false).await?;
            self.settle(&entry, &upstream).await?;
            self.touch(&entry, &mut turn).await?;
            let order = json!({
                "name": new.name,
                "kind": ParticipantKind::Agent,
                "level": if new.read_only { "read" } else { "propose" },
                "expires_in": new.expires_in,
            });
            // Of an earlier agent of the name whose rights ended.
            self.withdraw(&entry, &upstream, &new.name).await?;
            let issued: Issued = self
                .tell(&upstream, "/api/participants", &entry.token, Some(order))
                .await?;
            let expires = now().saturating_add(new.expires_in);
            let hash = Hash::of(&issued.token).to_string();
            if let Err(error) = self.store.add_agent(id, &new.name, &hash, expires) {
                self.withdraw(&entry, &upstream, &new.name).await?;
                return Err(error);
            }
            Ok(IssuedAgent {
                name: new.name.clone(),
                token: issued.token,
            })
        };
        here(&slot, id, work).await
    }

    // ---- the end of the work ---------------------------------------------------------------------------------------

    /// Commits, pushes and pauses a session of `by`.
    pub async fn pause(&self, id: &SessionId, by: &str) -> Result<Session> {
        self.joined(id, by)?;
        let slot = self.slot(id);
        let work = async {
            let mut turn = slot.turn.lock().await;
            self.rest(id, &mut turn).await?;
            self.store.get(id).map(|entry| entry.session)
        };
        here(&slot, id, work).await
    }

    /// What does not get committed or pushed is noted as the session's trouble and stays in its place, which sleeps in
    /// any case: a session that never pauses because of a merge conflict would only cost.
    async fn rest(&self, id: &SessionId, turn: &mut Turn) -> Result<()> {
        let entry = self.store.get(id)?;
        let Some(place) = entry
            .place
            .as_deref()
            .filter(|_| entry.session.state == SessionState::Running)
        else {
            return Ok(());
        };
        let kept = async {
            let upstream = self.wake(&entry, turn, false).await?;
            // The push may take long, and the sandbox must not end meanwhile.
            self.backend.keep(place, MARGIN).await?;
            self.commit(&entry, place, &upstream).await
        };
        let patience = self.options.patience * PAUSE;
        let kept = tokio::time::timeout(patience, kept).await.unwrap_or_else(|_| {
            Err(ControlError::limit(format!(
                "the commit took longer than {} s",
                patience.as_secs()
            )))
        });
        let trouble = kept.err().map(|e| e.answer().1);
        self.store.set_trouble(id, trouble.as_deref())?;
        turn.awake = false;
        turn.kept = None;
        self.backend.sleep(place).await?;
        self.store.set_state(id, SessionState::Paused)
    }

    /// Commits what the session has to its branch and pushes it.
    async fn commit(&self, entry: &Entry, place: &str, upstream: &Upstream) -> Result<()> {
        let session = &entry.session;
        let id = &session.id;
        let checkpoint: Checkpoint = self.tell(upstream, "/api/checkpoint", &entry.token, None).await?;
        let on = self
            .git_in(place, &["symbolic-ref", "--short", "HEAD"])
            .await?
            .stdout;
        let branch = id.branch();
        if on.trim() != branch {
            let on = shortened(on.trim(), 200);
            return Err(ControlError::git_refused(format!(
                "the working tree is on `{on}` and not on `{branch}`"
            )));
        }
        self.git_in(place, &["add", "--all"]).await?;
        if !self
            .git_in(place, &["status", "--porcelain"])
            .await?
            .stdout
            .trim()
            .is_empty()
        {
            let message = self.message(session, &checkpoint)?;
            let (name, email) = (
                format!("user.name={}", session.owner.full_name),
                format!("user.email={}", session.owner.email),
            );
            let commit = [
                "-c",
                &name,
                "-c",
                &email,
                "commit",
                "--quiet",
                "--no-verify",
                "-m",
                &message,
            ];
            self.git_in(place, &commit).await?;
        }
        let repository = self.repository(entry);
        let known = repository.head().await?;
        let there = self.git_in(place, &["rev-parse", "HEAD"]).await?.stdout;
        let head = if there.trim() == known {
            known
        } else {
            let range = format!("{known}..{branch}");
            self.git_in(place, &["bundle", "create", "--quiet", "../out.bundle", &range])
                .await?;
            let bundle = Transfer(self.options.data.join("transfer").join(format!("{id}.out")));
            self.backend
                .get(place, "out.bundle", &bundle.0, LARGEST_BUNDLE)
                .await?;
            repository.take(&bundle.0).await?
        };
        // Compared with what was pushed and not with what is new: the last push may have failed.
        let base = entry.base.as_deref().unwrap_or_default();
        if head != session.pushed.as_deref().unwrap_or(base) {
            repository.push().await?;
            self.store.set_pushed(id, &head)?;
        }
        Ok(())
    }

    /// The commit message. The names and intents come out of the sandbox: each intent stays one line that starts with a
    /// dash, so that none of them passes for a trailer.
    fn message(&self, session: &Session, checkpoint: &Checkpoint) -> Result<String> {
        let mut message = format!(
            "Edit {} in ZapDesigner",
            if session.dir.is_empty() {
                "the project"
            } else {
                &session.dir
            }
        );
        let intents = checkpoint
            .intents
            .iter()
            .map(|i| shortened(i, 200))
            .filter(|i| !i.is_empty());
        let intents: Vec<String> = intents.take(20).map(|i| format!("- {i}")).collect();
        if !intents.is_empty() {
            message.push_str(&format!("\n\n{}", intents.join("\n")));
        }
        let members = self.store.members(&session.id)?;
        let authors = checkpoint
            .contributors
            .iter()
            .filter(|c| c.name != session.owner.name && is_participant(&c.name));
        let authors: Vec<String> = authors
            .take(20)
            .filter_map(|c| match c.kind {
                ParticipantKind::Human => {
                    let member = members.iter().find(|m| m.name == c.name)?;
                    Some(format!("Co-authored-by: {}", member.signature()))
                }
                // An address nobody can have: hosts link a commit to the account of an address.
                ParticipantKind::Agent => Some(format!("Co-authored-by: {0} <{0}@agent.invalid>", c.name)),
                _ => None,
            })
            .collect();
        if !authors.is_empty() {
            message.push_str(&format!("\n\n{}", authors.join("\n")));
        }
        Ok(message)
    }

    /// Commits, pushes and removes a session of `by`. When its commits do not get to the Git host it stays, unless
    /// `force`, which does not wait for anything that is going on in the session either.
    pub async fn remove(&self, id: &SessionId, by: &str, force: bool) -> Result<()> {
        let entry = self.owned(id, by)?;
        let slot = self.slot(id);
        if !force {
            let work = async {
                let mut turn = slot.turn.lock().await;
                self.rest(id, &mut turn).await
            };
            here(&slot, id, work).await?;
            if let Some(trouble) = self.store.get(id)?.session.trouble {
                return Err(ControlError::git_refused(format!(
                    "it would lose work: {trouble}"
                )));
            }
        }
        slot.gone.send_replace(true);
        let removed = async {
            // Before the lock: this ends what may hold it.
            if let Some(place) = &entry.place {
                self.backend.remove(place).await?;
            }
            let _turn = slot.turn.lock().await;
            match self.store.get(id) {
                Ok(entry) => self.discard(&entry).await,
                // It was still being made, and that has cleaned up after itself.
                Err(_) => Ok(()),
            }
        };
        let removed = removed.await;
        if removed.is_ok() {
            self.forget(id);
        } else {
            slot.gone.send_replace(false);
        }
        removed
    }

    fn forget(&self, id: &SessionId) {
        self.slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
    }

    /// Pauses what nobody uses and removes what nobody came back to, again and again.
    pub async fn tend(self: Arc<Self>) {
        let step = (self.options.idle / 4).clamp(Duration::from_secs(1), Duration::from_secs(30));
        loop {
            tokio::time::sleep(step).await;
            match self.store.all() {
                Ok(entries) => {
                    // Nobody waits for the others. A session has one of these at a time: the next one finds the lock taken.
                    for entry in entries {
                        let control = Arc::clone(&self);
                        tokio::spawn(async move {
                            if let Err(error) = control.look_after(&entry).await {
                                say(&format!("session {}: {}", entry.session.id, error.answer().1));
                            }
                        });
                    }
                }
                Err(error) => say(&error.answer().1),
            }
        }
    }

    async fn look_after(&self, entry: &Entry) -> Result<()> {
        let session = &entry.session;
        let slot = self.slot(&session.id);
        // Whoever has the lock is working on the session: it is not idle.
        let Ok(mut turn) = slot.turn.try_lock() else {
            return Ok(());
        };
        let unused = Duration::from_secs(now().saturating_sub(turn.active.max(session.last_active)));
        match session.state {
            SessionState::Running if unused > self.options.idle => {
                here(&slot, &session.id, self.rest(&session.id, &mut turn)).await
            }
            // One with trouble has work that is nowhere else.
            SessionState::Paused if unused > self.options.retention && session.trouble.is_none() => {
                self.discard(entry).await?;
                self.forget(&session.id);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Before this process ends. The sessions stay as they are in the database; the next request starts them again.
    pub async fn close(&self) {
        self.backend.close().await;
    }
}

/// Runs `work` to its end, also when the caller goes away: a session must not stay half made or half paused because a
/// browser closed its connection.
pub async fn finish<T: Send + 'static>(work: impl Future<Output = Result<T>> + Send + 'static) -> Result<T> {
    match tokio::spawn(work).await {
        Ok(result) => result,
        Err(e) => Err(ControlError::backend(format!("the work ended early: {e}"))),
    }
}

#[derive(Deserialize)]
struct Issued {
    token: String,
}

/// A file that is only on its way.
struct Transfer(PathBuf);

impl Drop for Transfer {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Whether `dir` names a directory inside a repository, or its root.
fn is_directory(dir: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._- +".contains(c);
    let inside = |c| matches!(c, std::path::Component::Normal(name) if name != ".git" && name != ".zap");
    dir.len() <= 200
        && dir.chars().all(plain)
        && !dir.starts_with('-')
        && Path::new(dir).components().all(inside)
}

/// Text from a sandbox for one line of a message.
fn shortened(text: &str, most: usize) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(most)
        .collect();
    line.trim().to_owned()
}

/// A line for the log of the service.
pub(crate) fn say(line: &str) {
    use std::io::Write as _;
    let _ = writeln!(std::io::stderr(), "zap-control: {line}");
}

#[cfg(test)]
mod tests;
