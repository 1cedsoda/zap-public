//! Agents in the editor session (docs 12, "Agents in the session", "HTTP API", "MCP"): an HTTP JSON API
//! under `/api` ([`http`]) and an MCP server at `/mcp` and on stdio ([`mcp`]), both thin layers over
//! [`calls`], which acts through an [`Agent`]: a participant of the session like a person's editor, shown
//! to everyone as an agent with its selection and every change it makes. Nothing here computes design
//! data: files and findings come from the agent's replica, design queries and scenes from the editor
//! core (`zap_session::editor`), images from the scene (`zap-scene` SVG, rasterized by resvg).
//!
//! [`router`] is the whole editor server: the WebSocket of `zap::server` plus these routes; `zap edit`
//! serves it. `zap mcp` serves [`mcp::serve_stdio`] against a running server ([`Session::Remote`]) or
//! one of its own ([`Session::Local`]).

pub mod access;
pub mod agent;
pub mod calls;
mod datasheet;
pub mod http;
pub mod login;
pub mod mcp;
pub mod ops;
pub mod participants;
pub mod registry;
pub mod render;
pub mod simulate;
pub mod web;

pub use access::Access;
pub use agent::{Agent, Agents, Failure, Outcome, Session};

use axum::Router;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use crate::server::{Host, HostHandle};
use zap_session::editor::ProjectFiles;

/// Why an agent front end could not run.
#[inception::error]
pub enum ApiError {
    #[code("api.connect")]
    #[description("The editor server could not be reached over WebSocket.")]
    Connect {
        url: String,
        #[caused_by]
        source: tungstenite::Error,
    },
    #[code("api.server")]
    #[description("The editor server could not start.")]
    Server {
        #[caused_by(inception)]
        source: crate::server::ServerError,
    },
    #[code("api.editor")]
    #[description("The project could not be opened.")]
    Editor {
        #[caused_by(inception)]
        source: zap_session::editor::EditorError,
    },
    #[code("api.runtime")]
    #[description("The async runtime or the listening socket could not be set up.")]
    Runtime {
        #[caused_by]
        source: std::io::Error,
    },
    #[code("api.mcp")]
    #[description("The MCP connection failed.")]
    Mcp { reason: String },
}

/// The editor server's routes: `/session` (WebSocket), `/api/...` (HTTP API) and `/mcp` (MCP over
/// Streamable HTTP), all on the session of `handle`, for loopback clients ([`Access::local`]), which nobody asks for a
/// token: for sessions inside one program.
pub fn router(handle: HostHandle) -> Router {
    router_with(handle, &Config::default())
}

/// How the editor server is exposed: who may reach it and what a connection may cost.
#[derive(Clone, Debug, Default)]
pub struct Config {
    pub access: Access,
    pub limits: crate::server::Limits,
    /// Serves the web client as well (`zap edit --web`); its server needs a token in `access`.
    pub web: Option<Arc<web::Web>>,
    /// The engine behind `POST /api/simulate`.
    pub simulation: crate::sim::Settings,
    /// Who has a token of their own and the working trees of agents; without it nobody can be given one over HTTP.
    pub trees: Option<Arc<crate::server::trees::Trees>>,
}

/// [`router`] with `config`.
pub fn router_with(handle: HostHandle, config: &Config) -> Router {
    let session_and_page = match &config.web {
        Some(web) => {
            crate::server::ws::routes(handle.clone(), config.limits).merge(web::routes(Arc::clone(web)))
        }
        None => crate::server::ws::routes(handle.clone(), config.limits).route(
            "/",
            axum::routing::get(|| async { "zap editor server; the editor protocol is at /session\n" }),
        ),
    };
    let admin = config.trees.clone().map(participants::routes).unwrap_or_default();
    session_and_page
        .merge(http::routes(Agents::new(handle.clone())))
        .merge(admin)
        .merge(simulate::routes(
            crate::sim::Simulation::new(&config.simulation),
            handle.clone(),
        ))
        .merge(mcp::routes(handle.clone(), &config.access))
        .layer(axum::middleware::from_fn_with_state(
            access::Guard {
                access: config.access.clone(),
                handle,
                web: config.web.clone(),
            },
            access::guard,
        ))
}

/// Which session `zap mcp` serves.
#[derive(Debug)]
pub enum McpTarget {
    /// A running editor server at this address, with its token (`zap edit --token`).
    Attach {
        address: SocketAddr,
        token: Option<String>,
    },
    /// Opens the project in an editor server of its own, saving into and (with `watch`) watching `dir`;
    /// with `listen`, also serves [`router`] there so people can watch.
    Open {
        dir: PathBuf,
        project: Box<ProjectFiles>,
        watch: bool,
        listen: Option<SocketAddr>,
        /// The owner token of what is served at `listen`.
        token: String,
    },
}

/// Serves MCP on stdin and stdout against `target` until the client closes them; calls `ready` with
/// the address of the session's WebSocket once it serves.
pub fn run_mcp_stdio(target: McpTarget, ready: impl FnOnce(&str)) -> Result<(), ApiError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| ApiError::runtime(e))?;
    match target {
        McpTarget::Attach { address, token } => {
            let url = format!("ws://{address}{}", crate::server::ws::SESSION_PATH);
            ready(&url);
            let url = match token {
                Some(token) => format!("{url}?{}={token}", access::TOKEN_PARAM),
                None => url,
            };
            runtime.block_on(mcp::serve_stdio(Session::Remote(url)))
        }
        McpTarget::Open {
            dir,
            project,
            watch,
            listen,
            token,
        } => {
            let editor = crate::server::editor(*project, &dir).map_err(|e| ApiError::editor(e))?;
            let host = Host::start(editor, Some(dir.clone()));
            let _watcher = if watch {
                Some(crate::server::watch::watch(&dir, host.handle()).map_err(|e| ApiError::server(e))?)
            } else {
                None
            };
            runtime.block_on(async {
                // Kept while it serves: `zap agent` and other agents find the server through it.
                let mut _published = None;
                if let Some(listen) = listen {
                    let listener = tokio::net::TcpListener::bind(listen)
                        .await
                        .map_err(|e| ApiError::runtime(e))?;
                    let address = listener.local_addr().map_err(|e| ApiError::runtime(e))?;
                    ready(&format!("ws://{address}{}", crate::server::ws::SESSION_PATH));
                    let config = Config {
                        access: Access {
                            allowed_hosts: vec![address.to_string()],
                            token: Some(token.clone()),
                        },
                        simulation: crate::sim::Settings::from_process().in_project(&dir),
                        trees: Some(Arc::new(crate::server::trees::Trees::open(
                            &dir,
                            host.handle(),
                            address,
                        ))),
                        ..Config::default()
                    };
                    _published = crate::server::publish(&dir, address, Some(token)).ok();
                    let app = router_with(host.handle(), &config);
                    tokio::spawn(async move {
                        let _ = axum::serve(crate::server::ws::no_delay(listener), app).await;
                    });
                } else {
                    ready("in process");
                }
                mcp::serve_stdio(Session::Local(host.handle())).await
            })
        }
    }
}
