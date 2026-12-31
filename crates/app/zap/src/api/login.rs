//! How a browser gets into `zap edit --web`: a link with a one-time token (`/?t=...`) is exchanged for a
//! session cookie, which then authorizes the page's own requests ([`crate::api::access::guard`]).
//!
//! - *The answer to a link is a page, not a redirect.* The cookie is `SameSite=Strict`; a redirect that began
//!   on another site (a link in a mail or a chat) would arrive without it. The page replaces itself with the
//!   address without the token, so the token stays in neither the address bar nor the history.
//! - *The cookie has no `Path`.* The browser then takes the directory the link was opened in, which is right
//!   under a gateway's path prefix the server never sees, and keeps two sessions of one gateway apart.
//! - *The cookie is named after the port.* Cookies ignore ports, so two editors on one machine would
//!   otherwise overwrite each other's.

use std::collections::VecDeque;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};

use zap_session::rights::TokenHash;

use crate::api::access::{forwarded_https, split_authority};
use crate::server::{ServerError, state};

#[cfg(test)]
mod tests;

/// The query parameter that carries the one-time token.
pub const LINK_PARAM: &str = "t";

/// The hashes of the logged-in browsers in the project's [`state`].
const FILE: &str = "logins.json";
/// Unused links and logged-in browsers kept at a time; beyond it the oldest is dropped.
const KEEP: usize = 64;

/// 256 random bits as hex: a token or a cookie value.
pub fn secret() -> Result<String, ServerError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| ServerError::random(e))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The unused links and the logged-in browsers of one server.
pub struct Logins {
    cookie: String,
    bases: Vec<String>,
    secrets: Mutex<Secrets>,
    /// In whose state the hashes of the logged-in browsers are kept over a restart.
    project: Option<PathBuf>,
}

#[derive(Default)]
/// Only the hashes: what was handed out is not readable here.
struct Secrets {
    links: VecDeque<TokenHash>,
    sessions: VecDeque<TokenHash>,
}

impl std::fmt::Debug for Logins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Logins")
            .field("cookie", &self.cookie)
            .field("bases", &self.bases)
            .finish_non_exhaustive()
    }
}

impl Logins {
    /// For the server listening at `address`, also reached under the names `hosts` (`--allow-host`).
    pub fn new(address: SocketAddr, hosts: &[String]) -> Logins {
        Logins {
            cookie: format!("zap-{}", address.port()),
            bases: bases(address, hosts),
            secrets: Mutex::default(),
            project: None,
        }
    }

    /// [`Logins::new`] that knows the browsers logged in when the server of the project in `dir` stopped. Their cookie
    /// has the port in its name, so this helps a server that comes back at the same address.
    pub fn kept(address: SocketAddr, hosts: &[String], dir: &Path) -> Logins {
        let known: Vec<String> = state::read(dir, FILE)
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let sessions = known.iter().filter_map(|hash| TokenHash::parse(hash)).collect();
        Logins {
            secrets: Mutex::new(Secrets {
                sessions,
                links: VecDeque::new(),
            }),
            project: Some(dir.to_owned()),
            ..Logins::new(address, hosts)
        }
    }

    /// Keeps the hashes; without the file a restart only asks for a new link.
    fn save(&self, sessions: &VecDeque<TokenHash>) {
        let hashes: Vec<String> = sessions.iter().map(ToString::to_string).collect();
        if let (Some(project), Ok(text)) = (&self.project, serde_json::to_string(&hashes)) {
            let _ = state::write(project, FILE, &text);
        }
    }
    /// New links, one for each address the editor is reached at, this machine's first. Each works once.
    pub fn links(&self) -> Result<Vec<String>, ServerError> {
        self.bases
            .iter()
            .map(|base| {
                let token = secret()?;
                let link = format!("{base}?{LINK_PARAM}={token}");
                keep(&mut self.secrets().links, TokenHash::of(&token));
                Ok(link)
            })
            .collect()
    }

    /// Whether the request carries the cookie of a logged-in browser.
    pub fn logged_in(&self, headers: &HeaderMap) -> bool {
        let secrets = self.secrets();
        headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|pair| pair.trim().split_once('='))
            .filter(|(name, _)| *name == self.cookie)
            .any(|(_, value)| position(&secrets.sessions, value).is_some())
    }

    /// Answers the page request of a link: spends `token` for a cookie, or refuses. A browser that is logged
    /// in already (a reload, the link clicked again) goes on to the editor whatever the token.
    pub fn open(&self, token: &str, headers: &HeaderMap, query: Option<&str>) -> Response {
        if self.logged_in(headers) {
            return entrance(query);
        }
        // Drawn before the link is spent, so a failure leaves the link usable.
        let session = match secret() {
            Ok(session) => session,
            Err(error) => {
                return (StatusCode::INTERNAL_SERVER_ERROR, format!("{error}\n")).into_response();
            }
        };
        {
            let mut secrets = self.secrets();
            let Some(at) = position(&secrets.links, token) else {
                return (
                    StatusCode::UNAUTHORIZED,
                    [(header::CACHE_CONTROL, "no-store")],
                    "api.link: this link was used already or is not from this server; `zap edit --web` in the project prints a new one\n",
                )
                    .into_response();
            };
            secrets.links.remove(at);
            keep(&mut secrets.sessions, TokenHash::of(&session));
            self.save(&secrets.sessions);
        }
        let secure = if forwarded_https(headers) { "; Secure" } else { "" };
        let cookie = format!("{}={session}; HttpOnly; SameSite=Strict{secure}", self.cookie);
        ([(header::SET_COOKIE, cookie)], entrance(query)).into_response()
    }

    fn secrets(&self) -> MutexGuard<'_, Secrets> {
        self.secrets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn keep(secrets: &mut VecDeque<TokenHash>, secret: TokenHash) {
    if secrets.len() >= KEEP {
        secrets.pop_front();
    }
    secrets.push_back(secret);
}

fn position(secrets: &VecDeque<TokenHash>, given: &str) -> Option<usize> {
    let given = TokenHash::of(given);
    secrets.iter().enumerate().fold(
        None,
        |found, (i, known)| if known.matches(&given) { Some(i) } else { found },
    )
}

/// The page that replaces itself with the editor, keeping the query without the token.
fn entrance(query: Option<&str>) -> Response {
    let rest: Vec<&str> = query
        .unwrap_or_default()
        .split('&')
        .filter(|pair| !pair.is_empty() && pair.split('=').next() != Some(LINK_PARAM))
        .collect();
    let mut target = "./".to_owned();
    if !rest.is_empty() {
        target.push('?');
        target.push_str(&rest.join("&"));
    }
    let target = target
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        Html(format!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>ZapDesigner</title>\
             <meta http-equiv=\"refresh\" content=\"0;url={target}\"></head>\
             <body style=\"background:#101217\"></body></html>\n"
        )),
    )
        .into_response()
}

/// The addresses the editor is reached at: the listening one (loopback when it listens everywhere), then
/// each name of `hosts`. A server that listens on loopback only is reached under another name through a
/// proxy on this machine, and the proxies in question (Tailscale Serve, Caddy) speak HTTPS.
fn bases(address: SocketAddr, hosts: &[String]) -> Vec<String> {
    let own = crate::server::reachable(address);
    let mut out = vec![format!("http://{own}/")];
    for host in hosts {
        let (name, port) = split_authority(host);
        if name == "localhost" || name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()) {
            continue;
        }
        let base = match (address.ip().is_loopback(), port) {
            (true, _) => format!("https://{host}/"),
            (false, Some(_)) => format!("http://{host}/"),
            (false, None) => format!("http://{host}:{}/", address.port()),
        };
        if !out.contains(&base) {
            out.push(base);
        }
    }
    out
}
