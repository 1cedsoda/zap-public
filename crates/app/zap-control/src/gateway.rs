//! What browsers and agents reach. It knows the people ([`people`]), asks `zap-control` where a session is
//! ([`client`]) and passes requests on ([`proxy`]).
//!
//! *Pages of sessions are not trusted.* A page under a session's address comes out of its sandbox. Two ways to address a
//! session:
//! - *A host of its own* (`<session>.<domain>`, `--session-domain`): the browser keeps sessions apart from each other
//!   and from this gateway's own pages. Needed with `--auth token`. Whoever is logged in at the main host gets a cookie
//!   for the session's host through a ticket that works once.
//! - *A path* (`/s/<session>/`): needs no names, but all sessions share one origin with the gateway, so the page of one
//!   can use the others. For one person on their own machine (`--auth none`).
//!
//! *Every request of a browser is checked for the page it comes from* ([`from_own_page`]): cookies alone would let a page
//! of one session, which is the same site, use another.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};

use crate::api::bearer;
use crate::control::Who;
use crate::error::{ControlError, Result};
use crate::secret::Hash;
use crate::session::{Person, SessionId};

pub mod client;
pub mod pages;
pub mod people;
pub mod proxy;

use client::Client;
use people::{Holder, Logins, User, Users};

#[derive(Clone, Debug)]
pub enum Auth {
    /// Whoever reaches the gateway is this person. It listens on loopback only.
    None(Person),
    /// People log in with a token of the file.
    Token(Users),
}

/// The addresses the gateway is reached at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// `http` or `https`: the browser's side, also behind a proxy that ends TLS.
    pub scheme: String,
    /// `zap.example`, `127.0.0.1:8080`.
    pub host: String,
    /// Sessions are at `<session>.<domain>` instead of `/s/<session>/`; with the port if it is not the usual one.
    pub sessions: Option<String>,
    /// Loopback names lead here as well.
    pub loopback: bool,
}

/// What the `Host` of a request names.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    Main,
    Session(SessionId),
}

impl Address {
    /// `url` is what people type: `https://zap.example`.
    pub fn parse(url: &str, sessions: Option<&str>, loopback: bool) -> Result<Address> {
        let bad = |what: &str| ControlError::config(format!("`{what}` is not like `https://zap.example`"));
        let (scheme, host) = url
            .trim_end_matches('/')
            .split_once("://")
            .ok_or_else(|| bad(url))?;
        let plain = |h: &str| {
            !h.is_empty()
                && h.chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c))
        };
        if !matches!(scheme, "http" | "https") || !plain(host) || !sessions.is_none_or(plain) {
            return Err(bad(url));
        }
        Ok(Address {
            scheme: scheme.to_owned(),
            host: host.to_ascii_lowercase(),
            sessions: sessions.map(str::to_ascii_lowercase),
            loopback,
        })
    }

    fn place(&self, host: &str) -> Option<Place> {
        let host = host.to_ascii_lowercase();
        if let Some(domain) = &self.sessions
            && let Some(name) = host
                .strip_suffix(domain.as_str())
                .and_then(|h| h.strip_suffix('.'))
        {
            return SessionId::parse(name).map(Place::Session);
        }
        let name = if host.starts_with('[') {
            host.split_inclusive(']').next()
        } else {
            host.split(':').next()
        };
        // Only names: a page can lead a name of its own to 127.0.0.1 (DNS rebinding).
        let local = self.loopback && matches!(name, Some("localhost" | "127.0.0.1" | "[::1]"));
        (host == self.host || local).then_some(Place::Main)
    }

    /// Where a browser opens the session.
    pub fn session(&self, id: &SessionId) -> String {
        match &self.sessions {
            Some(domain) => format!("{}://{id}.{domain}/", self.scheme),
            None => format!("/s/{id}/"),
        }
    }

    pub fn https(&self) -> bool {
        self.scheme == "https"
    }
}

#[derive(Debug)]
pub struct Gateway {
    pub auth: Auth,
    pub address: Address,
    pub control: Client,
    /// To the editors.
    pub http: reqwest::Client,
    /// How often an open connection is looked at: whether something was sent, and whether its person or agent may still
    /// be here.
    pub look: Duration,
    pub logins: Logins,
}

type Shared = State<Arc<Gateway>>;

/// Everything the gateway serves.
pub fn router(gateway: Arc<Gateway>) -> Router {
    pages::routes()
        .with_state(Arc::clone(&gateway))
        .layer(axum::middleware::from_fn_with_state(gateway, front))
}

/// The host and the page a request comes from are checked here, before anything looks at who sent it.
async fn front(State(gateway): Shared, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let Some(place) = gateway.address.place(&host) else {
        let known = format!(
            "this server is `{}` and not `{}`",
            gateway.address.host,
            host.escape_default()
        );
        return ControlError::forbidden(known).into_response();
    };
    let own = format!("{}://{}", gateway.address.scheme, host.to_ascii_lowercase());
    if !from_own_page(request.method(), headers, &own) {
        return ControlError::forbidden("requests from pages of another origin are refused".to_owned())
            .into_response();
    }
    match place {
        Place::Session(id) => match request.uri().path() {
            people::ENTER => enter(&gateway, &id, request.uri(), request.headers()),
            people::START => start(&gateway, &id, request.headers()),
            _ => {
                let target = target(request.uri().path(), request.uri().query());
                session(gateway, id, target, request).await
            }
        },
        Place::Main => match at_path(request.uri().path()) {
            Some((id, rest)) => {
                if gateway.address.sessions.is_some() {
                    return lead(&gateway, &id, request.uri(), request.headers());
                }
                let Some(rest) = rest else {
                    return Redirect::to(&format!("/s/{id}/")).into_response();
                };
                let target = target(&rest, request.uri().query());
                session(gateway, id, target, request).await
            }
            None => next.run(request).await,
        },
    }
}

/// The session and the path in it of `/s/<session>/<path>`; no path without the slash after the session, which relative
/// addresses in its page need.
fn at_path(path: &str) -> Option<(SessionId, Option<String>)> {
    let rest = path.strip_prefix("/s/")?;
    match rest.split_once('/') {
        Some((id, rest)) => Some((SessionId::parse(id)?, Some(format!("/{rest}")))),
        None => Some((SessionId::parse(rest)?, None)),
    }
}

/// Path and query for the editor, without the parameters it takes for tokens: who asks is decided here.
fn target(path: &str, query: Option<&str>) -> String {
    let query = query.unwrap_or_default().split('&');
    let kept: Vec<&str> = query
        .filter(|pair| !pair.is_empty() && !matches!(pair.split('=').next(), Some("token" | "t")))
        .collect();
    if kept.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{}", kept.join("&"))
    }
}

/// Whether a request comes from a page of the origin `own`, or from no page: a program, or a person who follows a link.
fn from_own_page(method: &Method, headers: &HeaderMap, own: &str) -> bool {
    let text = |name: &str| headers.get(name).map(|v| v.to_str().unwrap_or("?"));
    if text("origin").is_some_and(|origin| !origin.eq_ignore_ascii_case(own)) {
        return false;
    }
    // A worker of a session's page would stay in the browser and answer for the gateway.
    if text("service-worker").is_some() {
        return false;
    }
    let follows = *method == Method::GET
        && text("sec-fetch-mode") == Some("navigate")
        && text("sec-fetch-dest").is_none_or(|d| d == "document");
    matches!(text("sec-fetch-site"), None | Some("same-origin" | "none")) || follows
}

/// Whether a person waits for a page, and not a program for data.
fn is_navigation(method: &Method, headers: &HeaderMap) -> bool {
    let accept = headers.get(header::ACCEPT).and_then(|a| a.to_str().ok());
    *method == Method::GET && accept.is_some_and(|a| a.contains("text/html"))
}

impl Gateway {
    /// The person of a login, unless they are gone or have another token now.
    fn holding(users: &Users, login: Option<Holder>) -> Result<Option<User>> {
        let Some(login) = login else { return Ok(None) };
        let user = users.named(&login.name)?;
        Ok(user.filter(|user| user.hash() == Some(login.token)))
    }

    /// Who is logged in at the main host, or shows a token there.
    fn user(&self, users: &Users, headers: &HeaderMap) -> Result<Option<User>> {
        match bearer(headers) {
            Some(token) => users.with_token(token),
            None => Self::holding(users, self.logins.of(headers, None, self.address.https())),
        }
    }

    /// Who sends a request to the main host.
    pub(crate) fn person(&self, headers: &HeaderMap) -> Result<Person> {
        let found = match &self.auth {
            // Who shows a token wants to be somebody else than the person of this machine: an agent, who has nothing to
            // do here.
            Auth::None(person) => bearer(headers).is_none().then(|| person.clone()),
            Auth::Token(users) => self.user(users, headers)?.map(|user| user.person),
        };
        found.ok_or_else(|| ControlError::unauthorized())
    }

    /// Whether there still is a person of the name.
    pub(crate) fn knows(&self, name: &str) -> bool {
        match &self.auth {
            Auth::None(_) => true,
            // A file that cannot be read says nothing about anybody.
            Auth::Token(users) => users.named(name).map_or(true, |user| user.is_some()),
        }
    }

    /// Who sends a request to a session. A token that is no person's may be an agent's, which `zap-control` knows; it
    /// never falls back to the person.
    pub(crate) fn who(&self, id: &SessionId, headers: &HeaderMap) -> Result<Who> {
        let person = match (&self.auth, bearer(headers)) {
            (Auth::Token(users), Some(token)) => users.with_token(token)?.map(|user| user.person),
            (Auth::None(_), Some(_)) => None,
            (Auth::None(person), None) => Some(person.clone()),
            (Auth::Token(users), None) => {
                let login = self.logins.of(headers, Some(id), self.address.https());
                Self::holding(users, login)?.map(|user| user.person)
            }
        };
        match (person, bearer(headers)) {
            (Some(person), _) => Ok(Who::Person(person)),
            (None, Some(token)) => Ok(Who::Agent {
                token_sha256: Hash::of(token).to_string(),
            }),
            (None, None) => Err(ControlError::unauthorized()),
        }
    }
}

/// Leads a logged-in browser from the main host to the session's own, with a ticket for its cookie there. The browser
/// comes from [`start`]; if not, it is sent there first.
fn lead(gateway: &Gateway, id: &SessionId, uri: &Uri, headers: &HeaderMap) -> Response {
    let to = gateway.address.session(id);
    let Auth::Token(users) = &gateway.auth else {
        return Redirect::to(&to).into_response();
    };
    let to = to.trim_end_matches('/');
    let browser = uri
        .query()
        .and_then(|q| q.strip_prefix("for="))
        .and_then(Hash::parse);
    let Some(browser) = browser else {
        return no_store(Redirect::to(&format!("{to}{}", people::START)));
    };
    let holder = match gateway.user(users, headers) {
        Ok(user) => user.and_then(|user| {
            Some(Holder {
                token: user.hash()?,
                name: user.person.name,
            })
        }),
        Err(error) => return error.into_response(),
    };
    let Some(holder) = holder else {
        return no_store(Redirect::to(&format!("/login?session={id}")));
    };
    match gateway.logins.ticket(&holder, browser, id) {
        Ok(ticket) => no_store(Redirect::to(&format!("{to}{}?ticket={ticket}", people::ENTER))),
        Err(error) => error.into_response(),
    }
}

/// Sends a browser from a session's host to the main one for a ticket.
fn start(gateway: &Gateway, id: &SessionId, headers: &HeaderMap) -> Response {
    match people::asking_cookie(headers, gateway.address.https()) {
        Ok((cookie, browser)) => {
            let main = format!(
                "{}://{}/s/{id}/?for={browser}",
                gateway.address.scheme, gateway.address.host
            );
            with_cookie(no_store(Redirect::to(&main)), &cookie)
        }
        Err(error) => error.into_response(),
    }
}

fn with_cookie(mut response: Response, cookie: &str) -> Response {
    if let Ok(value) = HeaderValue::from_str(cookie) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}

fn enter(gateway: &Gateway, id: &SessionId, uri: &Uri, headers: &HeaderMap) -> Response {
    let ticket = uri
        .query()
        .and_then(|q| q.strip_prefix("ticket="))
        .unwrap_or_default();
    match gateway
        .logins
        .redeem(ticket, headers, id, gateway.address.https())
    {
        Ok(Some(cookie)) => with_cookie(no_store(Redirect::to("/")), &cookie),
        // Used already, by a reload or the back button.
        Ok(None) if gateway.who(id, headers).is_ok() => no_store(Redirect::to("/")),
        // Not a redirect: a browser without cookies would go round in circles.
        Ok(None) => {
            let what = "This link was used already or is for another browser. Open the session from the list; the browser \
                        must take cookies.";
            pages::problem(gateway, StatusCode::BAD_REQUEST, what)
        }
        Err(error) => error.into_response(),
    }
}

fn no_store(response: impl IntoResponse) -> Response {
    let mut response = response.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    response
}

async fn session(gateway: Arc<Gateway>, id: SessionId, target: String, request: Request) -> Response {
    let waits = is_navigation(request.method(), request.headers());
    let result = match gateway.who(&id, request.headers()) {
        Ok(who) => proxy::forward(&gateway, &id, who, &target, request).await,
        Err(error) => Err(error),
    };
    match result {
        Ok(response) => response,
        Err(error) if waits && error.status() == 401 && gateway.address.sessions.is_some() => {
            no_store(Redirect::to(people::START))
        }
        Err(error) if waits => {
            let status = StatusCode::from_u16(error.status()).unwrap_or(StatusCode::BAD_GATEWAY);
            pages::problem(&gateway, status, &error.answer().1)
        }
        Err(error) => error.into_response(),
    }
}

#[cfg(test)]
mod tests;
