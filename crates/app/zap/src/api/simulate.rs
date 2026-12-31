//! `POST /api/simulate`: the simulation engine for clients that cannot run one, above all the browser. Body
//! and answer are the port's contract ([`Request`], [`zap_solvers::sim::Response`]); the work is done here,
//! beside the session, so a long run blocks no agent.

use std::sync::Arc;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Json, Router};
use tokio::sync::Semaphore;
use zap_protocol::Level;
use zap_solvers::sim::Request;

use crate::api::access::Credential;
use crate::api::agent::Failure;
use crate::api::http::failed;
use crate::server::HostHandle;
use crate::sim::Simulation;

/// Engines running at once; further requests wait.
const MAX_RUNNING: usize = 4;

#[derive(Clone)]
struct Engine {
    simulation: Simulation,
    running: Arc<Semaphore>,
    /// Knows the rights of tokens.
    handle: HostHandle,
}

pub fn routes(simulation: Simulation, handle: HostHandle) -> Router {
    Router::new()
        .route("/api/simulate", post(simulate))
        .with_state(Engine {
            simulation,
            running: Arc::new(Semaphore::new(MAX_RUNNING)),
            handle,
        })
}

/// `Json` insists on its content type, which keeps web pages of other origins from posting here.
async fn simulate(
    State(engine): State<Engine>,
    Extension(credential): Extension<Credential>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    // Running engines is work on the design; who only reads does not make this machine do it.
    if let Credential::Token(hash) = credential
        && !(engine.handle.holder(hash).await).is_some_and(|grant| grant.rights.level > Level::Read)
    {
        return failed(Failure::new(
            "api.read_only",
            "a token that only reads runs no simulation",
        ));
    }
    let Ok(permit) = engine.running.acquire_owned().await else {
        return failed(Failure::new("api.closed", "the server is shutting down"));
    };
    let task = tokio::task::spawn_blocking(move || {
        // Held by the run, not the connection: a client that leaves does not free its engine early.
        let _permit = permit;
        engine.simulation.run(&Request::from_json(body)?)
    });
    match task.await {
        Ok(Ok(response)) => Json(response).into_response(),
        Ok(Err(e)) => failed(Failure::new(e.code(), format!("{e} {}", e.detail()))),
        Err(e) => failed(Failure::new("api.internal", e.to_string())),
    }
}
