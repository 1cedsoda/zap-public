//! Passes a request on to the editor of a session, and what the editor answers back.
//!
//! Both sides are strangers. What a client sends decides neither who it is nor which sandbox it reaches: those headers
//! are ours. What a sandbox answers sets no cookie and no rule for the browser beyond its own page.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use futures_util::StreamExt as _;
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

use super::Gateway;
use crate::control::{Route, Who, say};
use crate::error::{ControlError, Result};
use crate::session::SessionId;

/// Headers for one connection only (RFC 9110, 7.6.1).
const HOP: [&str; 9] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

fn goes_in(name: &str) -> bool {
    let ours = [
        "host",
        // The length of a body is that of the one we send.
        "content-length",
        "cookie",
        "authorization",
        "forwarded",
        "x-access-token",
        "x-api-key",
        "x-real-ip",
    ];
    !HOP.contains(&name)
        && !ours.contains(&name)
        && !name.starts_with("e2b-")
        && !name.starts_with("x-forwarded-")
}

fn goes_out(name: &str) -> bool {
    let not_theirs = [
        "set-cookie",
        "clear-site-data",
        "service-worker-allowed",
        "strict-transport-security",
        "alt-svc",
        "refresh",
    ];
    !HOP.contains(&name) && !not_theirs.contains(&name) && !name.starts_with("access-control-")
}

/// Whether the client wants a WebSocket.
fn upgrades(headers: &HeaderMap) -> bool {
    let websocket = |v: &HeaderValue| v.as_bytes().eq_ignore_ascii_case(b"websocket");
    headers.get(header::UPGRADE).is_some_and(websocket)
}

pub async fn forward(
    gateway: &Arc<Gateway>,
    id: &SessionId,
    who: Who,
    target: &str,
    mut request: Request,
) -> Result<Response> {
    let plain = matches!(*request.method(), Method::GET | Method::HEAD);
    if plain && has_body(request.headers()) {
        // It means nothing, and the two ends of a connection could disagree on where it ends.
        return Err(ControlError::bad_request(
            "a GET or HEAD request has no body".to_owned(),
        ));
    }
    let route = gateway.control.route(id, &who, false).await?;
    let upgrade = upgrades(request.headers());
    let headers = request.headers().clone();
    let method = request.method().clone();
    if !plain {
        // Its body can be sent only once.
        let body = reqwest::Body::wrap_stream(request.into_body().into_data_stream());
        let sent = send(gateway, &route, &who, method, target, &headers, false)
            .body(body)
            .send()
            .await;
        return match sent {
            Ok(answer) => Ok(response(answer, Visit::new(gateway, id, who, headers))),
            Err(error) => {
                // So that the next request finds the editor running again.
                gateway.control.route(id, &who, true).await?;
                Err(ControlError::request(error))
            }
        };
    }
    // Before anything waits: a body cannot be shared between threads, and this request has none.
    let client = hyper::upgrade::on(&mut request);
    drop(request);
    let ask = |route: &Route| send(gateway, route, &who, method.clone(), target, &headers, upgrade).send();
    let mut answer = ask(&route).await;
    // The proxy of the sandboxes answers 502 and 504 for an editor that is not there. With 401 the editor does not know
    // the person's token: its list of participants is a file in the sandbox.
    let odd = match &answer {
        Ok(a) => matches!(a.status().as_u16(), 401 | 502 | 504),
        Err(_) => true,
    };
    if odd {
        let route = gateway.control.route(id, &who, true).await?;
        answer = ask(&route).await;
    }
    let answer = answer.map_err(|e| ControlError::request(e))?;
    let visit = Visit::new(gateway, id, who, headers);
    if !upgrade || answer.status() != StatusCode::SWITCHING_PROTOCOLS {
        return Ok(response(answer, visit));
    }
    let mut accepted = Response::new(Body::empty());
    *accepted.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    copy(answer.headers(), accepted.headers_mut(), goes_out);
    accepted
        .headers_mut()
        .insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    accepted
        .headers_mut()
        .insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    let id = id.clone();
    tokio::spawn(async move {
        let (client, editor) = match (client.await, answer.upgrade().await) {
            (Ok(client), Ok(editor)) => (TokioIo::new(client), editor),
            _ => return say(&format!("session {id}: a WebSocket ended before it began")),
        };
        pipe(&visit, client, editor).await;
    });
    Ok(accepted)
}

fn send(
    gateway: &Gateway,
    route: &Route,
    who: &Who,
    method: Method,
    target: &str,
    given: &HeaderMap,
    upgrade: bool,
) -> reqwest::RequestBuilder {
    let mut headers = HeaderMap::new();
    copy(given, &mut headers, goes_in);
    if upgrade {
        headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
        headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        // The page an editor sees is another one than the browser's; the gateway compared them already.
        headers.remove(header::ORIGIN);
    }
    let mut request = gateway
        .http
        .request(method, format!("{}{target}", route.upstream.base))
        .headers(headers);
    for (name, value) in &route.upstream.headers {
        request = request.header(name, value);
    }
    match (&route.token, who) {
        (Some(token), _) => request.bearer_auth(token),
        // An agent's own, which `zap-control` has just recognized.
        (None, Who::Agent { .. }) => match given.get(header::AUTHORIZATION) {
            Some(value) => request.header(header::AUTHORIZATION, value),
            None => request,
        },
        (None, Who::Person(_)) => request,
    }
}

/// Copies the headers `may` lets through. Those the `Connection` header names are for one connection as well.
fn copy(from: &HeaderMap, to: &mut HeaderMap, may: fn(&str) -> bool) {
    let named: Vec<String> = from
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|v| v.trim().to_ascii_lowercase())
        .collect();
    for (name, value) in from {
        if may(name.as_str()) && !named.iter().any(|n| n == name.as_str()) {
            to.append(name.clone(), value.clone());
        }
    }
}

fn has_body(headers: &HeaderMap) -> bool {
    let length = headers.get(header::CONTENT_LENGTH);
    headers.contains_key(header::TRANSFER_ENCODING) || length.is_some_and(|l| l.as_bytes() != b"0")
}

/// Somebody in a session, for as long as a connection is open: who was let in when it began is asked for again and
/// again.
struct Visit {
    gateway: Arc<Gateway>,
    id: SessionId,
    who: Who,
    /// Of the request that began it: the same token or cookie must still mean the same person.
    headers: HeaderMap,
    /// Something was sent since the last look.
    worked: AtomicBool,
}

impl Visit {
    fn new(gateway: &Arc<Gateway>, id: &SessionId, who: Who, headers: HeaderMap) -> Visit {
        Visit {
            gateway: Arc::clone(gateway),
            id: id.clone(),
            who,
            headers,
            worked: AtomicBool::new(false),
        }
    }

    /// Returns once the visitor may not be here any more.
    async fn over(&self) {
        let Visit { gateway, id, who, .. } = self;
        loop {
            tokio::time::sleep(gateway.look).await;
            let same = gateway.who(id, &self.headers).is_ok_and(|now| now.is(who));
            if !same {
                if let Who::Person(person) = who
                    && !gateway.knows(&person.name)
                    && let Err(error) = gateway.control.leave(id, &person.name).await
                {
                    say(&format!("session {id}: {}", error.answer().1));
                }
                return;
            }
            match gateway
                .control
                .look(id, who, self.worked.swap(false, Ordering::Relaxed))
                .await
            {
                Err(error) if matches!(error.status(), 401 | 403 | 404) => return,
                // `zap-control` restarts, or the sandbox does not answer: no reason to throw anybody out.
                Err(error) => say(&format!("session {id}: {}", error.answer().1)),
                Ok(()) => {}
            }
        }
    }
}

fn response(answer: reqwest::Response, visit: Visit) -> Response {
    let status = answer.status();
    let mut headers = HeaderMap::new();
    copy(answer.headers(), &mut headers, goes_out);
    let fixed = [
        // A page of another session on the same site cannot even load it as an image or a script.
        (
            HeaderName::from_static("cross-origin-resource-policy"),
            "same-origin",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
    ];
    for (name, value) in fixed {
        headers.insert(name, HeaderValue::from_static(value));
    }
    // Some answers do not end (the events of MCP).
    let body = answer
        .bytes_stream()
        .take_until(Box::pin(async move { visit.over().await }));
    let mut response = Response::new(Body::from_stream(body));
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    response
}

/// Passes bytes both ways until one side ends or the visit is over.
async fn pipe<C, E>(visit: &Visit, client: C, editor: E)
where
    C: AsyncRead + AsyncWrite,
    E: AsyncRead + AsyncWrite,
{
    let (mut from_client, mut to_client) = tokio::io::split(client);
    let (mut from_editor, mut to_editor) = tokio::io::split(editor);
    let up = async {
        let mut buffer = vec![0u8; 16 << 10];
        loop {
            let n = match from_client.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let Some(bytes) = buffer.get(..n) else { break };
            if !is_pong(bytes) {
                visit.worked.store(true, Ordering::Relaxed);
            }
            if to_editor.write_all(bytes).await.is_err() {
                break;
            }
        }
        let _ = to_editor.shutdown().await;
    };
    let down = async {
        let _ = tokio::io::copy(&mut from_editor, &mut to_client).await;
        let _ = to_client.shutdown().await;
    };
    tokio::select! {
        () = up => {}
        () = down => {}
        () = visit.over() => {}
    }
}

/// Whether the bytes are one answer to a ping, which browsers send by themselves: a forgotten tab is no work.
fn is_pong(bytes: &[u8]) -> bool {
    match bytes {
        [0x8a, length, ..] => bytes.len() == 6 + usize::from(length & 0x7f),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_does_not_choose_the_sandbox_or_its_name() {
        let mut given = HeaderMap::new();
        for name in [
            "e2b-sandbox-id",
            "e2b-traffic-access-token",
            "cookie",
            "authorization",
            "x-forwarded-host",
            "connection",
            "x-secret-hop",
            "content-type",
        ] {
            given.insert(name, HeaderValue::from_static("x-secret-hop"));
        }
        let mut sent = HeaderMap::new();
        copy(&given, &mut sent, goes_in);
        assert_eq!(
            sent.keys().map(HeaderName::as_str).collect::<Vec<_>>(),
            ["content-type"]
        );
    }

    #[test]
    fn a_sandbox_sets_no_cookies() {
        for name in [
            "set-cookie",
            "access-control-allow-origin",
            "service-worker-allowed",
            "clear-site-data",
        ] {
            assert!(!goes_out(name), "{name}");
        }
        assert!(goes_out("content-security-policy"));
    }

    #[test]
    fn a_pong_is_no_work() {
        assert!(is_pong(&[0x8a, 0x80, 1, 2, 3, 4]));
        assert!(!is_pong(&[0x81, 0x81, 1, 2, 3, 4, 5]));
        assert!(!is_pong(&[0x8a, 0x80, 1, 2, 3, 4, 0x81]));
    }
}
