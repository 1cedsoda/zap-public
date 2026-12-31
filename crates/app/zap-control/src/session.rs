//! What a session is, as the services tell each other and their callers.

use serde::{Deserialize, Serialize};

/// Names a session: in its address, its branch `zap/<id>` and its directory.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct SessionId(String);

impl SessionId {
    pub fn parse(text: &str) -> Option<SessionId> {
        let plain = |c: char| c.is_ascii_lowercase() || ('2'..='7').contains(&c);
        (text.len() == 20 && text.chars().all(plain)).then(|| SessionId(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The branch its commits go to, and no other.
    pub fn branch(&self) -> String {
        format!("zap/{}", self.0)
    }
}

impl std::fmt::Display for SessionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for SessionId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<SessionId, D::Error> {
        let text = String::deserialize(d)?;
        SessionId::parse(&text).ok_or_else(|| serde::de::Error::custom("not a session id"))
    }
}

/// A person who uses sessions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    /// The participant's name: 1 to 32 of `a-z`, `0-9`, `-`, `_`.
    pub name: String,
    pub full_name: String,
    pub email: String,
}

impl Person {
    /// Whether the fields fit a participant and the header of a commit.
    pub fn is_valid(&self) -> bool {
        let line =
            |t: &str| !t.trim().is_empty() && !t.contains(|c: char| c.is_control() || "<>".contains(c));
        is_participant(&self.name) && line(&self.full_name) && line(&self.email) && self.email.contains('@')
    }

    /// `Ada Lovelace <ada@example.com>`.
    pub fn signature(&self) -> String {
        format!("{} <{}>", self.full_name, self.email)
    }
}

/// As `zap_session::rights` wants names.
pub fn is_participant(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    name.len() <= 32 && name.starts_with(plain) && name.chars().all(|c| plain(c) || c == '-' || c == '_')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// Its repository is being cloned and its editor started.
    Starting,
    Running,
    Paused,
}

/// A session, without its secrets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: SessionId,
    pub repo: String,
    /// The branch, tag or commit it started from; `None` for the default branch.
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    /// The project's directory in the repository; empty for its root.
    pub dir: String,
    /// Whose it is: the author of its commits.
    pub owner: Person,
    pub state: SessionState,
    /// Seconds since 1970.
    pub created: u64,
    pub last_active: u64,
    /// The last commit that was pushed to its branch.
    pub pushed: Option<String>,
    /// What went wrong last: the session goes on, but somebody should look.
    pub trouble: Option<String>,
}

/// What a session is made from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewSession {
    pub repo: String,
    #[serde(default, rename = "ref")]
    pub reference: Option<String>,
    #[serde(default)]
    pub dir: String,
}

/// Where requests of a session go.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Upstream {
    /// `http://127.0.0.1:3000`, without a slash at the end.
    pub base: String,
    /// Headers that lead a proxy on the way to the sandbox, and let the request in there.
    pub headers: Vec<(String, String)>,
    /// The port the editor listens on, which names its cookie.
    pub port: u16,
}

impl std::fmt::Debug for Upstream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Upstream")
            .field("base", &self.base)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

/// Seconds since 1970.
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
