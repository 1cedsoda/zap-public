//! Tokens of participants and working trees of agents over HTTP, for the owner of the server only (`zap agent`, the
//! gateway of hosted sessions):
//!
//! | Method and path | Body | Answer |
//! | --- | --- | --- |
//! | `GET /api/participants` | | `[Known]` ([`Known`](crate::server::trees::Known)), without the tokens |
//! | `POST /api/participants` | [`Order`] | [`Issued`](crate::server::trees::Issued) with the token |
//! | `DELETE /api/participants/{name}` | | nothing; its connections end |
//! | `POST /api/agents` | [`Order`] | as above, with the directory of its working tree |
//! | `DELETE /api/agents/{name}` | `?force=true` drops what is only in the tree | nothing |
//! | `POST /api/checkpoint` | | [`Checkpoint`]: everything is on disk now |

use std::sync::Arc;

use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use serde::{Deserialize, Serialize};
use zap_protocol::ParticipantKind;

use crate::api::access::Credential;
use crate::api::agent::Failure;
use crate::api::http::failed;
use crate::server::trees::{Order, TreeError, Trees};

/// Where agents with a working tree are started and stopped.
pub const AGENTS_PATH: &str = "/api/agents";

/// Asked before a commit from outside (`zap-control`).
pub const CHECKPOINT_PATH: &str = "/api/checkpoint";

/// What a commit of the files as they are now has to say.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    /// Who changed something since the last commit in Git, in name order.
    pub contributors: Vec<Contributor>,
    /// What they said the changes are for.
    pub intents: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contributor {
    pub name: String,
    pub kind: ParticipantKind,
}

pub fn routes(trees: Arc<Trees>) -> Router {
    Router::new()
        .route("/api/participants", get(list).post(issue))
        .route("/api/participants/{name}", delete(revoke))
        .route(AGENTS_PATH, post(start))
        .route("/api/agents/{name}", delete(stop))
        .route(CHECKPOINT_PATH, post(checkpoint))
        .with_state(trees)
        .layer(axum::middleware::from_fn(owner_only))
}

/// Answers nobody but the holder of the owner token: who can make tokens has every right. A browser that is logged
/// in is not enough, its cookie travels with whatever page of this server runs there.
pub(super) async fn owner_only(
    Extension(credential): Extension<Credential>,
    request: Request,
    next: Next,
) -> Response {
    if credential == Credential::Owner {
        return next.run(request).await;
    }
    failed(Failure::new(
        "api.owner_only",
        "only the owner token of the server may do this",
    ))
}

#[derive(Debug, Default, Deserialize)]
struct Force {
    #[serde(default)]
    force: bool,
}

async fn list(State(trees): State<Arc<Trees>>) -> Response {
    run(move || trees.list()).await
}

async fn checkpoint(State(trees): State<Arc<Trees>>) -> Response {
    run(move || trees.checkpoint()).await
}

async fn issue(State(trees): State<Arc<Trees>>, Json(order): Json<Order>) -> Response {
    run(move || trees.issue(order)).await
}

async fn revoke(State(trees): State<Arc<Trees>>, Path(name): Path<String>) -> Response {
    run(move || {
        if trees.revoke(&name) {
            Ok(())
        } else {
            Err(TreeError::unknown(name))
        }
    })
    .await
}

async fn start(State(trees): State<Arc<Trees>>, Json(order): Json<Order>) -> Response {
    run(move || trees.start(order)).await
}

async fn stop(State(trees): State<Arc<Trees>>, Path(name): Path<String>, Query(q): Query<Force>) -> Response {
    run(move || trees.stop(&name, q.force)).await
}

/// Runs `f`, which waits for the core and for Git, off the async threads.
async fn run<T: serde::Serialize + Send + 'static>(
    f: impl FnOnce() -> Result<T, TreeError> + Send + 'static,
) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    match tokio::task::spawn_blocking(f).await {
        Ok(Ok(value)) => (StatusCode::OK, headers, Json(value)).into_response(),
        Ok(Err(error)) => {
            let (code, message) = error.answer();
            failed(Failure::new(&code, message))
        }
        Err(e) => failed(Failure::new("api.internal", e.to_string())),
    }
}
