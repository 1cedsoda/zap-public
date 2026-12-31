//! What the gateway asks this service: HTTP on loopback, every request with the token the two share. The gateway says who
//! the person is and is believed; what that person may do is decided in [`crate::control`].
//!
//! | Method and path | Body | Answer |
//! | --- | --- | --- |
//! | `GET /sessions?person=<name>` | | `[Session]` |
//! | `POST /sessions` | [`Create`] | `Session`, once its editor answers |
//! | `GET /sessions/{id}?person=<name>` | | `Session` |
//! | `DELETE /sessions/{id}?person=<name>&force=<bool>` | | `null` |
//! | `POST /sessions/{id}/route` | [`Enter`] | `Route`; resumes the session |
//! | `POST /sessions/{id}/look` | [`Look`] | `null`, or why that person or agent is out |
//! | `POST /sessions/{id}/pause?person=<name>` | | `Session` |
//! | `POST /sessions/{id}/members?person=<name>` | `Person` | `null` |
//! | `DELETE /sessions/{id}/members/{name}?person=<name>` | | `null` |
//! | `POST /sessions/{id}/leave?person=<name>` | | `null`; ends that person's tokens in the session |
//! | `POST /sessions/{id}/agents?person=<name>` | `NewAgent` | `IssuedAgent` with the token |
//! | `DELETE /sessions/{id}/agents/{name}?person=<name>` | | `null` |

use std::sync::Arc;

use axum::extract::{Path, Query, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::backend::SessionBackend;
use crate::control::{Control, NewAgent, Who, finish};
use crate::error::{ControlError, Result};
use crate::secret::Hash;
use crate::session::{NewSession, Person, SessionId};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Create {
    pub person: Person,
    pub session: NewSession,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Enter {
    pub who: Who,
    /// The editor did not answer as it should.
    #[serde(default)]
    pub doubt: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Look {
    pub who: Who,
    /// Something was sent since the last look.
    pub worked: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct By {
    pub person: String,
    #[serde(default)]
    pub force: bool,
}

/// How an error goes over HTTP.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Problem {
    pub code: String,
    pub message: String,
}

impl IntoResponse for ControlError {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let (code, message) = self.answer();
        (
            status,
            [(header::CACHE_CONTROL, "no-store")],
            Json(Problem { code, message }),
        )
            .into_response()
    }
}

/// The bearer token of a request.
pub(crate) fn bearer(headers: &axum::http::HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| token.trim())
}

type Shared<B> = State<Arc<Control<B>>>;

pub fn router<B: SessionBackend>(control: Arc<Control<B>>, token: &str) -> Router {
    let expected = Hash::of(token);
    Router::new()
        .route("/sessions", get(list::<B>).post(create::<B>))
        .route("/sessions/{id}", get(one::<B>).delete(remove::<B>))
        .route("/sessions/{id}/route", post(route::<B>))
        .route("/sessions/{id}/look", post(look::<B>))
        .route("/sessions/{id}/leave", post(leave::<B>))
        .route("/sessions/{id}/members/{name}", delete(remove_member::<B>))
        .route("/sessions/{id}/agents/{name}", delete(remove_agent::<B>))
        .route("/sessions/{id}/pause", post(pause::<B>))
        .route("/sessions/{id}/members", post(invite::<B>))
        .route("/sessions/{id}/agents", post(agent::<B>))
        .with_state(control)
        .layer(axum::middleware::from_fn(
            move |request: Request, next: Next| async move {
                if bearer(request.headers()).is_some_and(|given| Hash::of(given) == expected) {
                    next.run(request).await
                } else {
                    ControlError::unauthorized().into_response()
                }
            },
        ))
}

async fn list<B: SessionBackend>(State(control): Shared<B>, Query(by): Query<By>) -> Result<Response> {
    Ok(Json(control.sessions(&by.person)?).into_response())
}

async fn create<B: SessionBackend>(State(control): Shared<B>, Json(new): Json<Create>) -> Result<Response> {
    let session = finish(async move { control.create(new.session, new.person).await }).await?;
    Ok(Json(session).into_response())
}

async fn one<B: SessionBackend>(
    State(control): Shared<B>,
    Path(id): Path<SessionId>,
    Query(by): Query<By>,
) -> Result<Response> {
    Ok(Json(control.session(&id, &by.person)?).into_response())
}

async fn remove<B: SessionBackend>(
    State(control): Shared<B>,
    Path(id): Path<SessionId>,
    Query(by): Query<By>,
) -> Result<Json<()>> {
    finish(async move { control.remove(&id, &by.person, by.force).await })
        .await
        .map(Json)
}

async fn route<B: SessionBackend>(
    State(control): Shared<B>,
    Path(id): Path<SessionId>,
    Json(enter): Json<Enter>,
) -> Result<Response> {
    let route = finish(async move { control.route(&id, &enter.who, enter.doubt).await }).await?;
    Ok(Json(route).into_response())
}

async fn look<B: SessionBackend>(
    State(control): Shared<B>,
    Path(id): Path<SessionId>,
    Json(look): Json<Look>,
) -> Result<Json<()>> {
    control.look(&id, &look.who, look.worked).await.map(Json)
}

async fn leave<B: SessionBackend>(
    State(control): Shared<B>,
    Path(id): Path<SessionId>,
    Query(by): Query<By>,
) -> Result<Json<()>> {
    finish(async move { control.leave(&id, &by.person).await })
        .await
        .map(Json)
}

async fn remove_member<B: SessionBackend>(
    State(control): Shared<B>,
    Path((id, name)): Path<(SessionId, String)>,
    Query(by): Query<By>,
) -> Result<Json<()>> {
    finish(async move { control.remove_member(&id, &by.person, &name).await })
        .await
        .map(Json)
}

async fn remove_agent<B: SessionBackend>(
    State(control): Shared<B>,
    Path((id, name)): Path<(SessionId, String)>,
    Query(by): Query<By>,
) -> Result<Json<()>> {
    finish(async move { control.remove_agent(&id, &by.person, &name).await })
        .await
        .map(Json)
}

async fn pause<B: SessionBackend>(
    State(control): Shared<B>,
    Path(id): Path<SessionId>,
    Query(by): Query<By>,
) -> Result<Response> {
    let session = finish(async move { control.pause(&id, &by.person).await }).await?;
    Ok(Json(session).into_response())
}

async fn invite<B: SessionBackend>(
    State(control): Shared<B>,
    Path(id): Path<SessionId>,
    Query(by): Query<By>,
    Json(person): Json<Person>,
) -> Result<Json<()>> {
    control.invite(&id, &by.person, &person).map(Json)
}

async fn agent<B: SessionBackend>(
    State(control): Shared<B>,
    Path(id): Path<SessionId>,
    Query(by): Query<By>,
    Json(new): Json<NewAgent>,
) -> Result<Response> {
    let issued = finish(async move { control.add_agent(&id, &by.person, &new).await }).await?;
    Ok(Json(issued).into_response())
}
