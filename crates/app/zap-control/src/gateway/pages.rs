//! The gateway's own pages: logging in, and the list of the sessions with what can be done to them. Programs use the
//! same addresses with `Authorization: Bearer` and JSON:
//!
//! | Method and path | Body | Answer |
//! | --- | --- | --- |
//! | `GET /sessions` | | `[Session]` |
//! | `POST /sessions` | `NewSession`: `{"repo", "ref", "dir"}` | `{"session", "url"}` |
//! | `GET /sessions/{id}` | | `Session` |
//! | `DELETE /sessions/{id}?force=<bool>` | | `null` |
//! | `POST /sessions/{id}/pause` | | `Session` |
//! | `POST /sessions/{id}/members` | `{"name", "full_name", "email"}`, or `{"name"}` with `--auth token` | `null` |
//! | `DELETE /sessions/{id}/members/{name}` | | `null`; their connections end |
//! | `DELETE /sessions/{id}/agents/{name}` | | `null`; its token and its connections end |
//! | `POST /sessions/{id}/agents` | `{"name", "read_only", "expires_in"}` | `{"name", "token", "url"}` |

use std::sync::Arc;

use axum::extract::{Form, FromRequest as _, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use super::people::Holder;
use super::{Auth, Gateway, is_navigation, no_store};
use crate::control::NewAgent;
use crate::error::{ControlError, Result};
use crate::session::{NewSession, Person, Session, SessionId, SessionState};

type Shared = State<Arc<Gateway>>;

pub fn routes() -> Router<Arc<Gateway>> {
    Router::new()
        .route("/", get(index))
        .route("/health", get(|| async { "ok\n" }))
        .route("/login", get(login_page).post(login))
        .route("/logout", post(logout))
        .route("/sessions", get(list).post(create))
        .route("/sessions/{id}", get(one).delete(remove))
        .route("/sessions/{id}/remove", post(remove_form))
        .route("/sessions/{id}/pause", post(pause))
        .route("/sessions/{id}/members", post(invite))
        .route("/sessions/{id}/agents", post(agent))
        .route("/sessions/{id}/members/{name}", delete(remove_member))
        .route("/sessions/{id}/agents/{name}", delete(remove_agent))
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

const STYLE: &str = "body{font:14px/1.5 system-ui,sans-serif;max-width:60rem;margin:3rem auto;padding:0 1rem;\
background:#101217;color:#d7dae0}a{color:#7fb3ff}h1{font-size:1.3rem}h2{font-size:1rem;margin-top:2rem}\
table{width:100%;border-collapse:collapse}td,th{text-align:left;padding:.5rem .75rem .5rem 0;border-bottom:1px solid \
#2a2e37;vertical-align:top}form{display:inline}label{display:block;margin:.75rem 0 .25rem}input{width:100%;\
box-sizing:border-box;padding:.45rem;background:#181b22;color:inherit;border:1px solid #3a3f4b;border-radius:4px}\
button{padding:.35rem .8rem;margin-top:.25rem;background:#252a34;color:inherit;border:1px solid #3a3f4b;\
border-radius:4px;cursor:pointer}.trouble{color:#ffb86b}.muted{color:#8b919d}";

fn page(gateway: &Gateway, status: StatusCode, title: &str, body: &str) -> Response {
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" \
         content=\"width=device-width, initial-scale=1\"><title>{0} - ZapDesigner</title><style>{STYLE}</style></head>\
         <body><h1>{0}</h1>{body}</body></html>\n",
        escaped(title)
    );
    let mut response = no_store((status, Html(html)));
    // A form that makes a session leads on to the session's host, which the browser checks as well.
    let sessions = gateway.address.sessions.as_ref();
    let sessions = sessions
        .map(|d| format!(" {}://*.{d}", gateway.address.scheme))
        .unwrap_or_default();
    let policy = format!(
        "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'{sessions}; frame-ancestors 'none'; \
         base-uri 'none'"
    );
    if let Ok(policy) = HeaderValue::from_str(&policy) {
        response
            .headers_mut()
            .insert(header::CONTENT_SECURITY_POLICY, policy);
    }
    response
}

/// A page that says what went wrong.
pub(super) fn problem(gateway: &Gateway, status: StatusCode, what: &str) -> Response {
    let body = format!("<p>{}</p><p><a href=\"/\">Sessions</a></p>", escaped(what));
    page(gateway, status, "This did not work", &body)
}

/// Answers a program with the error and a person with a page.
fn answer(gateway: &Gateway, form: bool, result: Result<Response>) -> Response {
    match result {
        Ok(response) => no_store(response),
        Err(error) if form && error.status() == 401 => no_store(Redirect::to("/login")),
        Err(error) if form => {
            let status = StatusCode::from_u16(error.status()).unwrap_or(StatusCode::BAD_GATEWAY);
            problem(gateway, status, &error.answer().1)
        }
        Err(error) => error.into_response(),
    }
}

fn is_form(headers: &HeaderMap) -> bool {
    let kind = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
    kind.is_some_and(|k| k.starts_with("application/x-www-form-urlencoded"))
}

// ---- logging in ----------------------------------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
struct Next {
    session: Option<SessionId>,
}

impl Next {
    fn target(&self) -> String {
        self.session
            .as_ref()
            .map_or_else(|| "/".to_owned(), |id| format!("/s/{id}/"))
    }
}

fn login_form(gateway: &Gateway, status: StatusCode, next: &Next, note: &str) -> Response {
    let hidden = next
        .session
        .as_ref()
        .map(|id| format!("<input type=\"hidden\" name=\"session\" value=\"{id}\">"));
    let body = format!(
        "{note}<form method=\"post\" action=\"/login\">{}<label for=\"token\">Your token</label><input id=\"token\" \
         name=\"token\" type=\"password\" autocomplete=\"current-password\" autofocus required><button>Log in</button>\
         </form>",
        hidden.unwrap_or_default()
    );
    page(gateway, status, "Log in", &body)
}

async fn login_page(State(gateway): Shared, Query(next): Query<Next>, headers: HeaderMap) -> Response {
    if gateway.person(&headers).is_ok() {
        return no_store(Redirect::to(&next.target()));
    }
    login_form(&gateway, StatusCode::OK, &next, "")
}

#[derive(Deserialize)]
struct Login {
    token: String,
    session: Option<SessionId>,
}

async fn login(State(gateway): Shared, Form(login): Form<Login>) -> Response {
    let next = Next {
        session: login.session,
    };
    let Auth::Token(users) = &gateway.auth else {
        return no_store(Redirect::to(&next.target()));
    };
    let opened = users.with_token(login.token.trim()).and_then(|user| {
        let holder = user.and_then(|user| {
            Some(Holder {
                token: user.hash()?,
                name: user.person.name,
            })
        });
        holder
            .map(|holder| gateway.logins.open(&holder, gateway.address.https()))
            .transpose()
    });
    match opened {
        Ok(Some(cookie)) => {
            let mut response = no_store(Redirect::to(&next.target()));
            if let Ok(cookie) = HeaderValue::from_str(&cookie) {
                response.headers_mut().append(header::SET_COOKIE, cookie);
            }
            response
        }
        Ok(None) => {
            let note = "<p class=\"trouble\">This token is not known.</p>";
            login_form(&gateway, StatusCode::UNAUTHORIZED, &next, note)
        }
        Err(error) => answer(&gateway, true, Err(error)),
    }
}

async fn logout(State(gateway): Shared, headers: HeaderMap) -> Response {
    let mut response = no_store(Redirect::to("/login"));
    if let Ok(person) = gateway.person(&headers)
        && let Ok(cookie) =
            HeaderValue::from_str(&gateway.logins.close(&person.name, gateway.address.https()))
    {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    response
}

// ---- sessions ------------------------------------------------------------------------------------------------------

fn row(session: &Session, person: &Person) -> String {
    let id = &session.id;
    let state = match session.state {
        SessionState::Starting => "starting",
        SessionState::Running => "running",
        SessionState::Paused => "paused",
    };
    let trouble = session
        .trouble
        .as_ref()
        .map(|t| format!("<div class=\"trouble\">{}</div>", escaped(t)));
    let place = if session.dir.is_empty() {
        String::new()
    } else {
        format!(" / {}", escaped(&session.dir))
    };
    let from = session.reference.as_ref().map(|r| format!(" at {}", escaped(r)));
    let button = |action: &str, text: &str| {
        format!("<form method=\"post\" action=\"/sessions/{id}/{action}\"><button>{text}</button></form> ")
    };
    let mut buttons = String::new();
    if session.state == SessionState::Running {
        buttons.push_str(&button("pause", "Pause"));
    }
    if session.owner.name == person.name {
        buttons.push_str(&button("remove", "Remove"));
    }
    format!(
        "<tr><td><a href=\"/s/{id}/\">{}{place}</a>{}<div class=\"muted\">zap/{id}</div>{}</td><td>{}</td>\
         <td>{state}</td><td>{buttons}</td></tr>",
        escaped(&session.repo),
        from.unwrap_or_default(),
        trouble.unwrap_or_default(),
        escaped(&session.owner.full_name),
    )
}

async fn index(State(gateway): Shared, headers: HeaderMap) -> Response {
    let shown = async {
        let person = gateway.person(&headers)?;
        let sessions = gateway.control.sessions(&person.name).await?;
        let rows: String = sessions.iter().map(|s| row(s, &person)).collect();
        let table = if rows.is_empty() {
            "<p class=\"muted\">No sessions yet.</p>".to_owned()
        } else {
            format!("<table><tr><th>Project</th><th>Owner</th><th>State</th><th></th></tr>{rows}</table>")
        };
        let logout = match gateway.auth {
            Auth::None(_) => "",
            Auth::Token(_) => "<form method=\"post\" action=\"/logout\"><button>Log out</button></form>",
        };
        let body = format!(
            "<p class=\"muted\">{} {logout}</p>{table}<h2>New session</h2><form method=\"post\" action=\"/sessions\">\
             <label for=\"repo\">Repository</label><input id=\"repo\" name=\"repo\" required \
             placeholder=\"https://github.com/ada/board\"><label for=\"ref\">Branch, tag or commit (the default branch \
             if empty)</label><input id=\"ref\" name=\"ref\"><label for=\"dir\">Directory of the project (the root if \
             empty)</label><input id=\"dir\" name=\"dir\"><button>Start</button></form>",
            escaped(&person.signature())
        );
        Ok(page(&gateway, StatusCode::OK, "Sessions", &body))
    };
    answer(&gateway, true, shown.await)
}

async fn list(State(gateway): Shared, headers: HeaderMap) -> Result<Response> {
    let person = gateway.person(&headers)?;
    Ok(no_store(Json(gateway.control.sessions(&person.name).await?)))
}

async fn one(State(gateway): Shared, Path(id): Path<SessionId>, headers: HeaderMap) -> Result<Response> {
    let person = gateway.person(&headers)?;
    Ok(no_store(Json(gateway.control.session(&id, &person.name).await?)))
}

async fn create(State(gateway): Shared, request: Request) -> Response {
    let form = is_form(request.headers());
    let made = async {
        let person = gateway.person(request.headers())?;
        let bad = |e: String| ControlError::bad_request(e);
        let new = if form {
            Form::<NewSession>::from_request(request, &())
                .await
                .map_err(|e| bad(e.body_text()))?
                .0
        } else {
            Json::<NewSession>::from_request(request, &())
                .await
                .map_err(|e| bad(e.body_text()))?
                .0
        };
        let session = gateway.control.create(person, new).await?;
        if form {
            return Ok(Redirect::to(&format!("/s/{}/", session.id)).into_response());
        }
        let url = absolute(&gateway, &session.id);
        Ok(Json(json!({ "session": session, "url": url })).into_response())
    };
    let made = made.await;
    answer(&gateway, form, made)
}

/// The address of a session for somebody outside of a page of the gateway.
fn absolute(gateway: &Gateway, id: &SessionId) -> String {
    let address = &gateway.address;
    match address.sessions {
        Some(_) => address.session(id),
        None => format!("{}://{}{}", address.scheme, address.host, address.session(id)),
    }
}

async fn pause(State(gateway): Shared, Path(id): Path<SessionId>, headers: HeaderMap) -> Response {
    let form = is_form(&headers);
    let paused = async {
        let person = gateway.person(&headers)?;
        let session = gateway.control.pause(&id, &person.name).await?;
        Ok(if form {
            Redirect::to("/").into_response()
        } else {
            Json(session).into_response()
        })
    };
    let paused = paused.await;
    answer(&gateway, form, paused)
}

#[derive(Debug, Default, Deserialize)]
struct Force {
    #[serde(default)]
    force: bool,
}

async fn remove(
    State(gateway): Shared,
    Path(id): Path<SessionId>,
    Query(how): Query<Force>,
    headers: HeaderMap,
) -> Result<Response> {
    let person = gateway.person(&headers)?;
    gateway.control.remove(&id, &person.name, how.force).await?;
    Ok(Json(()).into_response())
}

async fn remove_form(State(gateway): Shared, Path(id): Path<SessionId>, headers: HeaderMap) -> Response {
    let removed = async {
        let person = gateway.person(&headers)?;
        gateway.control.remove(&id, &person.name, false).await?;
        Ok(Redirect::to("/").into_response())
    };
    let removed = removed.await;
    answer(
        &gateway,
        is_navigation(&axum::http::Method::GET, &headers),
        removed,
    )
}

#[derive(Debug, Deserialize)]
struct Invited {
    name: String,
    #[serde(default)]
    full_name: String,
    #[serde(default)]
    email: String,
}

async fn invite(
    State(gateway): Shared,
    Path(id): Path<SessionId>,
    headers: HeaderMap,
    Json(new): Json<Invited>,
) -> Result<Response> {
    let person = gateway.person(&headers)?;
    let new = match &gateway.auth {
        // Who they are is in the file, not in what another person says.
        Auth::Token(users) => users
            .named(&new.name)?
            .map(|user| user.person)
            .ok_or_else(|| ControlError::bad_request(format!("nobody here is called `{}`", new.name)))?,
        Auth::None(_) => Person {
            name: new.name,
            full_name: new.full_name,
            email: new.email,
        },
    };
    gateway.control.invite(&id, &person.name, &new).await?;
    Ok(Json(()).into_response())
}

async fn remove_member(
    State(gateway): Shared,
    Path((id, name)): Path<(SessionId, String)>,
    headers: HeaderMap,
) -> Result<Response> {
    let person = gateway.person(&headers)?;
    gateway
        .control
        .take_out(&id, &person.name, "members", &name)
        .await?;
    Ok(Json(()).into_response())
}

async fn remove_agent(
    State(gateway): Shared,
    Path((id, name)): Path<(SessionId, String)>,
    headers: HeaderMap,
) -> Result<Response> {
    let person = gateway.person(&headers)?;
    gateway
        .control
        .take_out(&id, &person.name, "agents", &name)
        .await?;
    Ok(Json(()).into_response())
}
async fn agent(
    State(gateway): Shared,
    Path(id): Path<SessionId>,
    headers: HeaderMap,
    Json(new): Json<NewAgent>,
) -> Result<Response> {
    let person = gateway.person(&headers)?;
    let issued = gateway.control.add_agent(&id, &person.name, &new).await?;
    let url = absolute(&gateway, &id);
    Ok(no_store(Json(
        json!({ "name": issued.name, "token": issued.token, "url": url }),
    )))
}
