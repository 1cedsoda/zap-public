//! Who the people are and which browsers they are logged in with.
//!
//! The logins are in memory: after a restart of the gateway everybody logs in again. Of tokens, cookies and tickets
//! only hashes are kept.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use axum::http::{HeaderMap, header};
use serde::{Deserialize, Serialize};

use crate::error::{ControlError, Result};
use crate::secret::{self, Hash};
use crate::session::{Person, SessionId, now};

/// Where a session's host takes a ticket. No path of the editor.
pub const ENTER: &str = "/.zap-gateway/enter";

const COOKIE: &str = "zap-gateway";
const LASTS: u64 = 7 * 24 * 3600;
const TICKET: u64 = 60;
/// Long enough to log in on the way.
const ASKS: u64 = 3600;
/// Logins and tickets of one person at a time; beyond it the oldest of theirs is dropped, never somebody else's.
const MOST: usize = 64;

/// Where a session's host sends a browser that it does not know: it gets a cookie to be recognized by when it comes
/// back with a ticket. Else a link with the ticket of somebody else would log a person in as them.
pub const START: &str = "/.zap-gateway/start";
const ASKING: &str = "zap-gateway-asking";

/// The file of the people: one JSON object per line, which `zap-control user` prints. It is read on every request that
/// needs it, so a person whose line is deleted is out at once.
#[derive(Clone, Debug)]
pub struct Users {
    pub file: PathBuf,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct User {
    #[serde(flatten)]
    pub person: Person,
    pub token_sha256: String,
}

impl User {
    pub fn hash(&self) -> Option<Hash> {
        Hash::parse(&self.token_sha256)
    }
}
impl Users {
    pub fn all(&self) -> Result<Vec<User>> {
        let text = std::fs::read_to_string(&self.file).map_err(|e| ControlError::at(&self.file, e))?;
        let lines = text
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty());
        lines
            .map(|(i, line)| {
                let bad =
                    |why: String| ControlError::config(format!("{}:{}: {why}", self.file.display(), i + 1));
                let user: User = serde_json::from_str(line).map_err(|e| bad(e.to_string()))?;
                if user.person.is_valid() && Hash::parse(&user.token_sha256).is_some() {
                    Ok(user)
                } else {
                    Err(bad("the name, the address or the hash cannot be used".to_owned()))
                }
            })
            .collect()
    }

    pub fn with_token(&self, token: &str) -> Result<Option<User>> {
        let given = Some(Hash::of(token));
        Ok(self.all()?.into_iter().find(|u| u.hash() == given))
    }

    pub fn named(&self, name: &str) -> Result<Option<User>> {
        Ok(self.all()?.into_iter().find(|u| u.person.name == name))
    }
}

/// Whose login something is: a person with the token they logged in with. A new token ends the logins of the old one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    pub name: String,
    pub token: Hash,
}

#[derive(Debug)]
struct Login {
    secret: Hash,
    holder: Holder,
    /// For a ticket: the browser that asked for it, by the hash of its cookie [`asking_cookie`].
    browser: Option<Hash>,
    /// The session whose host it is for; `None` for the main host. One does not work for the other.
    session: Option<SessionId>,
    ends: u64,
}

#[derive(Debug, Default)]
pub struct Logins {
    browsers: Mutex<Vec<Login>>,
    tickets: Mutex<Vec<Login>>,
}

fn lock(logins: &Mutex<Vec<Login>>) -> MutexGuard<'_, Vec<Login>> {
    logins.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps a new secret and returns it.
fn keep(
    logins: &Mutex<Vec<Login>>,
    holder: &Holder,
    browser: Option<Hash>,
    session: Option<SessionId>,
    lasts: u64,
) -> Result<String> {
    let secret = secret::token()?;
    let mut logins = lock(logins);
    logins.retain(|l| l.ends > now());
    let own = |l: &Login| l.holder.name == holder.name;
    if logins.iter().filter(|l| own(l)).count() >= MOST
        && let Some(oldest) = logins.iter().position(own)
    {
        logins.remove(oldest);
    }
    logins.push(Login {
        secret: Hash::of(&secret),
        holder: holder.clone(),
        browser,
        session,
        ends: now() + lasts,
    });
    Ok(secret)
}

/// `__Host-` keeps pages of other hosts of the domain, which sandboxes serve, from setting it. It needs HTTPS.
fn cookie_name(name: &str, https: bool) -> String {
    format!("{}{name}", if https { "__Host-" } else { "" })
}

fn cookie(name: &str, https: bool, value: &str, lasts: u64) -> String {
    let secure = if https { "; Secure" } else { "" };
    // Lax: a link in a mail leads to the session. Requests of other pages are refused by their origin.
    format!(
        "{}={value}; Path=/; Max-Age={lasts}; HttpOnly; SameSite=Lax{secure}",
        cookie_name(name, https)
    )
}

/// The cookie a browser is recognized by when it comes back to a session's host, and the hash it is known by; the one it
/// has already, if any.
pub fn asking_cookie(headers: &HeaderMap, https: bool) -> Result<(String, Hash)> {
    let token = match values(headers, ASKING, https).next() {
        Some(token) if token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()) => token.to_owned(),
        _ => secret::token()?,
    };
    Ok((cookie(ASKING, https, &token, ASKS), Hash::of(&token)))
}

fn values<'a>(headers: &'a HeaderMap, name: &str, https: bool) -> impl Iterator<Item = &'a str> {
    let name = cookie_name(name, https);
    let pairs = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'));
    pairs
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(move |(key, _)| *key == name)
        .map(|(_, value)| value)
}

impl Logins {
    /// Logs a browser in at the main host and returns its cookie.
    pub fn open(&self, holder: &Holder, https: bool) -> Result<String> {
        keep(&self.browsers, holder, None, None, LASTS).map(|secret| cookie(COOKIE, https, &secret, LASTS))
    }

    /// Who is logged in with the browser that sent `headers`, at the main host or at that of `session`.
    pub fn of(&self, headers: &HeaderMap, session: Option<&SessionId>, https: bool) -> Option<Holder> {
        let given: Vec<Hash> = values(headers, COOKIE, https).map(Hash::of).collect();
        let logins = lock(&self.browsers);
        let login = logins.iter().find(|l| given.contains(&l.secret))?;
        (login.ends > now() && login.session.as_ref() == session).then(|| login.holder.clone())
    }

    /// Ends every login of the person, at the sessions' hosts too, and returns the cookie that deletes the browser's.
    pub fn close(&self, name: &str, https: bool) -> String {
        lock(&self.browsers).retain(|l| l.holder.name != name);
        lock(&self.tickets).retain(|l| l.holder.name != name);
        cookie(COOKIE, https, "", 0)
    }

    /// Lets `holder` in at the host of `session`, once and soon, in the browser known by the hash `browser`.
    pub fn ticket(&self, holder: &Holder, browser: Hash, session: &SessionId) -> Result<String> {
        keep(
            &self.tickets,
            holder,
            Some(browser),
            Some(session.clone()),
            TICKET,
        )
    }

    /// The cookie for a ticket; `None` for one that is not good (any more), or not for the browser that sent `headers`.
    pub fn redeem(
        &self,
        ticket: &str,
        headers: &HeaderMap,
        session: &SessionId,
        https: bool,
    ) -> Result<Option<String>> {
        let browsers: Vec<Hash> = values(headers, ASKING, https).map(Hash::of).collect();
        let hash = Hash::of(ticket);
        let found = {
            let mut tickets = lock(&self.tickets);
            let at = tickets.iter().position(|t| {
                t.secret == hash
                    && t.session.as_ref() == Some(session)
                    && t.browser.is_some_and(|b| browsers.contains(&b))
            });
            at.map(|at| tickets.remove(at)).filter(|t| t.ends > now())
        };
        let Some(ticket) = found else {
            return Ok(None);
        };
        keep(&self.browsers, &ticket.holder, None, ticket.session, LASTS)
            .map(|secret| Some(cookie(COOKIE, https, &secret, LASTS)))
    }
}
