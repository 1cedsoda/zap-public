//! The HTTP API (JSON): the registries under `/q` and `/command`, the rest under `/api`. Each request acts as a participant of the session: the one its token was made
//! for, or with the owner token an agent named by the header `x-zap-agent`, else `agent`. What an agent changes is a
//! proposal. A refused request answers 4xx with a [`Failure`] body.
//!
//! | Method and path | Body or query | Answer |
//! | --- | --- | --- |
//! | `GET /api/project` | | [`ProjectInfo`](crate::api::calls::ProjectInfo) |
//! | `GET /api/files` | | `[FileSummary]` |
//! | `GET /api/files/{path}` | | [`FileText`](crate::api::calls::FileText) |
//! | `GET /q` | | the queries of the registry with the schemas of their arguments and results |
//! | `GET /q/{name}` | the arguments as query | [`Answer`](zap_protocol::Answer) |
//! | `GET /command` | | the commands of the registry with the schemas of their arguments |
//! | `POST /command/{id}` | an object of the arguments, or nothing | [`Called`](crate::api::registry::Called) |
//! | `GET /api/render` | [`RenderRequest`](crate::api::calls::RenderRequest) as query | SVG or PNG |
//! | `POST /api/edit` | [`EditRequest`](crate::api::calls::EditRequest) | [`Outcome`](crate::api::Outcome) |
//! | `POST /api/apply` | [`ApplyRequest`](crate::api::calls::ApplyRequest) | [`Outcome`](crate::api::Outcome) |
//! | `GET /api/proposals` | | `[Proposal]` ([`zap_protocol::Proposal`]) |
//! | `POST /api/proposals/{id}/reject` | | [`Outcome`](crate::api::Outcome) (an agent rejects only its own) |
//! | `POST /api/simulate` | [`Request`](zap_solvers::sim::Request) | [`Response`](zap_solvers::sim::Response) ([`crate::api::simulate`]) |

use axum::Json;
use axum::Router;
use axum::extract::{FromRequestParts, Path, Query as UrlQuery, State};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Serialize;
use std::collections::BTreeMap;
use zap_protocol::ProposalId;
use zap_protocol::registry::Args;

use crate::api::access::Credential;
use crate::api::agent::{Agent, Agents, Failure, lock};
use crate::api::calls as api;
use crate::api::calls::{ApplyRequest, EditRequest, RenderRequest};
use crate::api::registry;
use crate::api::render::Format;

/// The header naming the agent a request acts as.
pub const AGENT_HEADER: &str = "x-zap-agent";

/// Who a request acts as: the holder of its token, else the agent its header names.
#[derive(Clone, Debug)]
pub struct Caller {
    pub name: String,
    pub credential: Credential,
}

impl<S: Sync> FromRequestParts<S> for Caller {
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Caller, StatusCode> {
        // Without the guard in front nobody is let in.
        let credential = parts.extensions.get::<Credential>();
        let credential = *credential.ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
        let name = parts
            .headers
            .get(AGENT_HEADER)
            .and_then(|v| v.to_str().ok())
            .filter(|v| !v.trim().is_empty())
            .unwrap_or("agent")
            .to_owned();
        Ok(Caller { name, credential })
    }
}

/// The largest request body (an `apply` with whole files is the largest); larger answers 413.
pub const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

/// How long one request may take, waiting for its agent included; longer answers 504 `api.timeout`. Above
/// the agent's own wait for the editor (two minutes), so that one reports first.
pub const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(150);

/// The routes of the HTTP API.
pub fn routes(agents: Agents) -> Router {
    Router::new()
        .route("/api/project", get(project))
        .route("/api/files", get(files))
        .route("/api/files/{*path}", get(read_file))
        .route("/q", get(async || Json(registry::query_list())))
        .route("/q/{name}", get(query))
        .route("/command", get(async || Json(registry::command_list())))
        .route("/command/{id}", post(command))
        .route("/api/render", get(render))
        .route("/api/edit", post(edit))
        .route("/api/apply", post(apply))
        .route("/api/proposals", get(proposals))
        .route("/api/proposals/{id}/reject", post(reject))
        .with_state(agents)
        .layer(axum::extract::DefaultBodyLimit::max(MAX_BODY_BYTES))
}

async fn project(s: State<Agents>, h: Caller) -> Response {
    run(s, h, |a| Ok(api::project(a))).await
}

async fn files(s: State<Agents>, h: Caller) -> Response {
    run(s, h, |a| Ok(api::files(a))).await
}

async fn proposals(s: State<Agents>, h: Caller) -> Response {
    run(s, h, |a| Ok(api::proposals(a))).await
}

async fn reject(s: State<Agents>, h: Caller, Path(id): Path<u64>) -> Response {
    run(s, h, move |a| api::reject(a, ProposalId(id))).await
}
async fn read_file(s: State<Agents>, h: Caller, Path(path): Path<String>) -> Response {
    run(s, h, move |a| api::read_file(a, &path)).await
}

async fn query(
    s: State<Agents>,
    h: Caller,
    Path(name): Path<String>,
    UrlQuery(args): UrlQuery<BTreeMap<String, String>>,
) -> Response {
    let args: Args = args.into_iter().map(|(name, text)| (name, text.into())).collect();
    run(s, h, move |a| registry::query(a, &name, &args)).await
}

async fn command(s: State<Agents>, h: Caller, Path(id): Path<String>, body: Option<Json<Args>>) -> Response {
    let args = body.map(|Json(args)| args).unwrap_or_default();
    run(s, h, move |a| registry::command(a, &id, &args)).await
}
async fn render(s: State<Agents>, h: Caller, UrlQuery(request): UrlQuery<RenderRequest>) -> Response {
    blocking(s, h, move |a| {
        api::render(a, &request, Format::Svg)
            .map(|image| ([(header::CONTENT_TYPE, image.mime)], image.bytes).into_response())
    })
    .await
}

async fn edit(s: State<Agents>, h: Caller, Json(request): Json<EditRequest>) -> Response {
    run(s, h, move |a| api::edit(a, &request)).await
}

async fn apply(s: State<Agents>, h: Caller, Json(request): Json<ApplyRequest>) -> Response {
    run(s, h, move |a| api::apply(a, &request)).await
}

/// Runs `f` on the request's agent off the async threads and answers its result as JSON.
async fn run<T: Serialize + Send + 'static>(
    s: State<Agents>,
    h: Caller,
    f: impl FnOnce(&mut Agent) -> Result<T, Failure> + Send + 'static,
) -> Response {
    blocking(s, h, move |a| f(a).map(|value| Json(value).into_response())).await
}

async fn blocking(
    State(agents): State<Agents>,
    caller: Caller,
    f: impl FnOnce(&mut Agent) -> Result<Response, Failure> + Send + 'static,
) -> Response {
    let task = tokio::task::spawn_blocking(move || {
        let agent = agents.get(&caller)?;
        let mut agent = lock(&agent);
        f(&mut agent)
    });
    match tokio::time::timeout(REQUEST_TIMEOUT, task).await {
        Ok(Ok(Ok(response))) => response,
        Ok(Ok(Err(failure))) => failed(failure),
        Ok(Err(e)) => failed(Failure::new("api.internal", e.to_string())),
        Err(_) => failed(Failure::new(
            "api.timeout",
            format!("the request took longer than {} s", REQUEST_TIMEOUT.as_secs()),
        )),
    }
}

pub(crate) fn failed(failure: Failure) -> Response {
    let status = match failure.code.as_str() {
        "api.unknown_file"
        | "registry.unknown"
        | "session.unknown_path"
        | "session.nothing_there"
        | "session.unknown_view"
        | "ops.unknown_proposal" => StatusCode::NOT_FOUND,
        "session.read_only"
        | "session.human_only"
        | "session.path_not_allowed"
        | "session.group_not_allowed"
        | "api.owner_only"
        | "api.read_only" => StatusCode::FORBIDDEN,
        "session.no_access" => StatusCode::UNAUTHORIZED,
        "session.bad_grant" => StatusCode::BAD_REQUEST,
        "agent.unknown" => StatusCode::NOT_FOUND,
        "agent.exists" | "agent.unsaved" | "agent.unwritten" => StatusCode::CONFLICT,
        "agent.io" | "agent.server" => StatusCode::INTERNAL_SERVER_ERROR,
        "session.stale" | "session.no_window" | "ops.frozen" => StatusCode::CONFLICT,
        "api.closed" | "api.internal" | "api.protocol" | "api.render" | "sim.bad_output" | "sim.encode" => {
            StatusCode::INTERNAL_SERVER_ERROR
        }
        "session.no_design" | "sim.engine_missing" => StatusCode::SERVICE_UNAVAILABLE,
        "api.timeout" | "sim.timeout" => StatusCode::GATEWAY_TIMEOUT,
        "api.too_many_agents" | "ops.too_many_proposals" => StatusCode::TOO_MANY_REQUESTS,
        "api.bad_request" | "registry.argument" | "session.bad_query" | "session.bad_command" => {
            StatusCode::BAD_REQUEST
        }
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    };
    (status, Json(failure)).into_response()
}
