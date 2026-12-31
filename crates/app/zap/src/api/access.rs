//! Who may reach the editor server (`zap edit --listen ADDR [--token T] [--allow-host H]`).
//!
//! Three checks guard every route (WebSocket, HTTP API, MCP, web client):
//! - *Host.* A web page can make a browser talk to `127.0.0.1` under a name it controls (DNS rebinding),
//!   so without a token only loopback names (`localhost`, `127.0.0.1`, `::1`) and the configured hosts
//!   are accepted in the `Host` header. With a token and no configured hosts any host is accepted: such a
//!   page cannot know the token.
//! - *Origin.* Any page may open a WebSocket to any address, and cookies ignore ports, so a request a
//!   browser marks with an `Origin` must come from a page of this server ([`Access::origin_allowed`]).
//!   Only a request that itself carries the token is exempt: no browser adds that on its own.
//! - *Token.* Every request carries a token as `Authorization: Bearer <token>` or, where a client cannot set
//!   headers, as the query parameter `token`; otherwise 401. It is the server's own (the owner token) or one made for
//!   a participant (`zap agent start`, [`crate::api::participants`]). With the web client (`zap edit --web`) the
//!   cookie of a logged-in browser counts as well ([`crate::api::login`]).
//!
//! What comes out is a [`Credential`], which goes with the request to its route. What its holder may do is not decided
//! here but in the session core ([`zap_session::rights`], with the threat model).

use axum::extract::{Request, State};
use std::sync::Arc;

use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::api::login::LINK_PARAM;
use crate::api::web::Web;
use crate::server::HostHandle;
use zap_session::rights::{Authority, TokenHash};

#[cfg(test)]
mod tests;

/// The loopback names accepted without configuration.
pub const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "::1"];

/// The query parameter that carries the token where no header can.
pub const TOKEN_PARAM: &str = "token";

/// The access rules of one server.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Access {
    /// Host names (`example.com`) or authorities (`example.com:7461`) accepted besides [`LOOPBACK`].
    pub allowed_hosts: Vec<String>,
    /// The owner token. `None`: whoever reaches the server is its owner, for sessions inside one program (tests).
    /// What `zap` and the desktop serve always has one.
    pub token: Option<String>,
}

impl std::fmt::Debug for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Access")
            .field("allowed_hosts", &self.allowed_hosts)
            .field("token", &self.token.as_ref().map(|_| "<set>"))
            .finish()
    }
}

impl Access {
    /// Loopback only, no token.
    pub fn local() -> Access {
        Access::default()
    }
    /// Whether every host is accepted (a token and no host list).
    pub fn any_host(&self) -> bool {
        self.token.is_some() && self.allowed_hosts.is_empty()
    }

    /// The hosts the MCP transport validates (`StreamableHttpServerConfig::allowed_hosts`); empty means any.
    pub fn mcp_hosts(&self) -> Vec<String> {
        if self.any_host() {
            Vec::new()
        } else {
            LOOPBACK
                .iter()
                .map(|h| (*h).to_owned())
                .chain(self.allowed_hosts.iter().cloned())
                .collect()
        }
    }

    /// Whether a request with this `Host` header value may pass. A request without one passes: HTTP/1.1
    /// clients always send it, and in-process callers (tests, `tower::ServiceExt::oneshot`) have no host.
    pub fn host_allowed(&self, host: Option<&str>) -> bool {
        let Some(host) = host else {
            return true;
        };
        if self.any_host() {
            return true;
        }
        let (name, port) = split_authority(host);
        LOOPBACK.iter().any(|l| *l == name)
            || self.allowed_hosts.iter().any(|allowed| {
                let (a_name, a_port) = split_authority(allowed);
                a_name == name && a_port.is_none_or(|p| Some(p) == port)
            })
    }

    /// Whether a request for `host` may come from the page its `Origin` header names: the same scheme, name and
    /// port the browser used. Behind a proxy that is `Host` if the proxy keeps it (Tailscale Serve, Caddy), else
    /// `X-Forwarded-Host`; both are trusted here because a page cannot set them on a request to another origin.
    /// Requests without the header are not a browser's cross-origin ones.
    pub fn origin_allowed(&self, headers: &HeaderMap, host: Option<&str>) -> bool {
        let Some(origin) = headers.get(header::ORIGIN) else {
            return true;
        };
        let Some((scheme, authority)) = origin.to_str().ok().and_then(|o| o.split_once("://")) else {
            return false;
        };
        let default = match scheme {
            "http" if !forwarded_https(headers) => 80,
            "https" => 443,
            _ => return false,
        };
        let place = |authority: &str| {
            let (name, port) = split_authority(authority);
            (name, port.unwrap_or(default))
        };
        [host, forwarded(headers, "x-forwarded-host")]
            .into_iter()
            .flatten()
            .any(|own| place(own) == place(authority))
    }

    /// Whether one of the tokens `given` is the owner token.
    fn is_owner(&self, given: &[TokenHash]) -> bool {
        self.token
            .as_deref()
            .map(TokenHash::of)
            .is_some_and(|owner| given.iter().any(|hash| owner.matches(hash)))
    }
}

/// The value of `name` in a query string, as it stands there (tokens need no decoding).
pub(super) fn param<'a>(query: Option<&'a str>, name: &str) -> Option<&'a str> {
    query?
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

/// What the first proxy wrote into a forwarding header.
fn forwarded<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let value = headers.get(name)?.to_str().ok()?;
    value.split(',').next().map(str::trim)
}

/// Whether the browser's side of the connection is HTTPS, ended by a proxy in front of this server.
pub(super) fn forwarded_https(headers: &HeaderMap) -> bool {
    forwarded(headers, "x-forwarded-proto").is_some_and(|proto| proto.eq_ignore_ascii_case("https"))
}

/// `host[:port]` and `[v6]:port` split into the lowercase name without brackets and the port.
pub(super) fn split_authority(text: &str) -> (String, Option<u16>) {
    let text = text.trim();
    let (name, port) = if let Some(rest) = text.strip_prefix('[') {
        match rest.split_once(']') {
            Some((name, after)) => (name, after.strip_prefix(':').and_then(|p| p.parse().ok())),
            None => (rest, None),
        }
    } else if text.matches(':').count() == 1 {
        let (name, port) = text.split_once(':').unwrap_or((text, ""));
        (name, port.parse().ok())
    } else {
        (text, None)
    };
    (name.to_ascii_lowercase(), port)
}

/// The tokens a request carries. Only their hashes are compared, in constant time.
fn given(headers: &HeaderMap, query: Option<&str>) -> Vec<TokenHash> {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim);
    [bearer, param(query, TOKEN_PARAM)]
        .into_iter()
        .flatten()
        .map(TokenHash::of)
        .collect()
}

/// How a request was let in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Credential {
    /// With the owner token.
    Owner,
    /// With the cookie of a browser that opened a login link: the owner at the screen, who may do everything in the
    /// session, but not make tokens and links.
    Browser,
    /// With a token made for a participant.
    Token(TokenHash),
}

impl Credential {
    /// What the session core gets to know.
    pub fn authority(self) -> Authority {
        match self {
            Credential::Owner | Credential::Browser => Authority::Owner,
            Credential::Token(hash) => Authority::Token(hash),
        }
    }
}
/// What [`guard`] applies.
#[derive(Clone, Debug)]
pub struct Guard {
    pub access: Access,
    /// Knows the tokens of participants.
    pub handle: HostHandle,
    /// The web client, whose logged-in browsers pass by cookie.
    pub web: Option<Arc<Web>>,
}

/// The middleware that applies the three checks to every route (`axum::middleware::from_fn_with_state`)
/// and answers login links.
pub async fn guard(State(guard): State<Guard>, mut request: Request, next: Next) -> Response {
    let Guard { access, handle, web } = &guard;
    let headers = request.headers();
    let query = request.uri().query();
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| request.uri().authority().map(|a| a.as_str()));
    if !access.host_allowed(host) {
        return (
            StatusCode::FORBIDDEN,
            "api.host: this host name is not allowed (zap edit --allow-host)\n",
        )
            .into_response();
    }
    let given = given(headers, query);
    let mut credential = access.is_owner(&given).then_some(Credential::Owner);
    if credential.is_none() {
        for hash in &given {
            if handle.holder(*hash).await.is_some() {
                credential = Some(Credential::Token(*hash));
            }
        }
    }
    if credential.is_none() && !access.origin_allowed(headers, host) {
        return (
            StatusCode::FORBIDDEN,
            "api.origin: requests from pages of another origin are refused\n",
        )
            .into_response();
    }
    if let Some(web) = web
        && request.method() == Method::GET
        && request.uri().path() == "/"
        && let Some(link) = param(query, LINK_PARAM)
    {
        return web.logins.open(link, headers, query);
    }
    if credential.is_none()
        && let Some(web) = web
        && web.logins.logged_in(headers)
    {
        credential = Some(Credential::Browser);
    }
    // A token that is no good any more must not become the owner on a server without one.
    if credential.is_none() && access.token.is_none() && given.is_empty() {
        credential = Some(Credential::Owner);
    }
    let Some(credential) = credential else {
        let hint = if web.is_some() {
            "api.unauthorized: open the link `zap edit --web` printed, or run it again in the project for a new one (programs: Authorization: Bearer)\n"
        } else {
            "api.unauthorized: this server needs its token (Authorization: Bearer, or ?token=)\n"
        };
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            hint,
        )
            .into_response();
    };
    request.extensions_mut().insert(credential);
    next.run(request).await
}
