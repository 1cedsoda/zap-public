//! The port to where sessions run. The rest of this crate knows a session's place by the name the backend gave it.

use std::future::Future;
use std::path::Path;
use std::time::Duration;

use crate::error::{ControlError, Result};
use crate::session::{SessionId, Upstream};

pub mod e2b;
pub mod local;

/// What a command in the place of a session said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// The most a command in a sandbox may say, standard output and error together.
pub const LONGEST_SAID: usize = 4 << 20;

/// A backend none of whose calls takes longer than `patience`. What it talks to may be a hostile sandbox, and whoever
/// waits holds the lock of the session.
#[derive(Debug)]
pub struct Bounded<B> {
    pub backend: B,
    pub patience: Duration,
}

impl<B: SessionBackend> Bounded<B> {
    async fn within<T>(&self, what: &str, call: impl Future<Output = Result<T>> + Send) -> Result<T> {
        let late =
            |_| ControlError::limit(format!("`{what}` took longer than {} s", self.patience.as_secs()));
        tokio::time::timeout(self.patience, call).await.map_err(late)?
    }

    pub async fn create(&self, id: &SessionId, whose: &str) -> Result<String> {
        self.within("create", self.backend.create(id, whose)).await
    }
    pub async fn wake(&self, place: &str, lasting: Duration) -> Result<()> {
        self.within("wake", self.backend.wake(place, lasting)).await
    }
    pub async fn start(&self, place: &str, dir: &str, token: &str) -> Result<()> {
        self.within("start", self.backend.start(place, dir, token)).await
    }
    pub async fn upstream(&self, place: &str) -> Result<Option<Upstream>> {
        self.within("upstream", self.backend.upstream(place)).await
    }
    pub async fn run(&self, place: &str, command: &[&str]) -> Result<Said> {
        self.within("run", self.backend.run(place, command)).await
    }
    pub async fn put(&self, place: &str, from: &Path, name: &str) -> Result<()> {
        self.within("put", self.backend.put(place, from, name)).await
    }
    pub async fn get(&self, place: &str, name: &str, to: &Path, limit: u64) -> Result<()> {
        self.within("get", self.backend.get(place, name, to, limit)).await
    }
    pub async fn keep(&self, place: &str, lasting: Duration) -> Result<()> {
        self.within("keep", self.backend.keep(place, lasting)).await
    }
    pub async fn sleep(&self, place: &str) -> Result<()> {
        self.within("sleep", self.backend.sleep(place)).await
    }
    pub async fn remove(&self, place: &str) -> Result<()> {
        self.within("remove", self.backend.remove(place)).await
    }
    pub async fn close(&self) {
        self.backend.close().await;
    }
}
/// Runs the editor servers. Every place has a directory `repo`, empty at first, in which commands run, and room for
/// files beside it. What comes out of a place is untrusted.
pub trait SessionBackend: Send + Sync + 'static {
    /// Names the backend in the database: places of one mean nothing to another.
    const NAME: &'static str;

    /// Makes an empty place; `whose` is only a label.
    fn create(&self, id: &SessionId, whose: &str) -> impl Future<Output = Result<String>> + Send;

    /// Makes the place answer commands again after [`SessionBackend::sleep`], for at least `lasting`.
    fn wake(&self, place: &str, lasting: Duration) -> impl Future<Output = Result<()>> + Send;

    /// Starts `zap edit --web` on the project in `repo/<dir>` with the owner token `token`, and returns before it
    /// answers. A place whose editor runs already is left as it is.
    fn start(&self, place: &str, dir: &str, token: &str) -> impl Future<Output = Result<()>> + Send;

    /// Where the editor is reached now; `None` while that is not known.
    fn upstream(&self, place: &str) -> impl Future<Output = Result<Option<Upstream>>> + Send;

    /// Runs a program in `repo` and waits for it.
    fn run(&self, place: &str, command: &[&str]) -> impl Future<Output = Result<Said>> + Send;

    /// Copies a file to `name` beside `repo`; commands find it at `../<name>`.
    fn put(&self, place: &str, from: &Path, name: &str) -> impl Future<Output = Result<()>> + Send;

    /// Copies the file `name` beside `repo` to here; one larger than `limit` bytes is refused.
    fn get(&self, place: &str, name: &str, to: &Path, limit: u64) -> impl Future<Output = Result<()>> + Send;

    /// Keeps the place awake for at least `lasting` from now.
    fn keep(&self, place: &str, lasting: Duration) -> impl Future<Output = Result<()>> + Send;

    /// Stops using memory and processors for the place; its files stay.
    fn sleep(&self, place: &str) -> impl Future<Output = Result<()>> + Send;

    /// Removes the place with all that is in it. One that is gone already is fine.
    fn remove(&self, place: &str) -> impl Future<Output = Result<()>> + Send;

    /// Ends what would not outlive this process anyway, before the process does.
    fn close(&self) -> impl Future<Output = ()> + Send {
        async {}
    }
}
