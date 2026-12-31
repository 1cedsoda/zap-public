//! The editor server inside the desktop program: the core on its thread (`zap::server::Host`), file
//! watching, and the local endpoint (WebSocket, HTTP API, MCP: `zap::api::router_with`, as `zap edit` serves
//! them) on a Tokio runtime of its own, so agents and text editors attach while the window is open.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

use zap::server::{Host, HostHandle};
use zap_client::ConnectionError;
use zap_session::editor::ProjectFiles;
use zap_ui::{Incoming, Link, Outbox};

use crate::project::DesktopError;

/// Where agents attach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub address: SocketAddr,
}

impl Endpoint {
    pub fn session_url(&self) -> String {
        format!("ws://{}{}", self.address, zap::server::ws::SESSION_PATH)
    }
}

/// The endpoint while it is served.
struct Serving {
    endpoint: Endpoint,
    stop: tokio::sync::oneshot::Sender<()>,
    thread: JoinHandle<()>,
    // Kept alive: `zap mcp` finds the server through this file, which dropping it removes.
    _published: Option<zap::server::Published>,
}
/// A running editor server for one project. Dropping it stops the endpoint, the watcher and the core.
pub struct Desktop {
    dir: PathBuf,
    host: Host,
    // Kept alive: dropping it stops watching.
    _watcher: Option<Box<dyn std::any::Any>>,
    endpoint: Option<Serving>,
}

impl std::fmt::Debug for Desktop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Desktop").field("dir", &self.dir).finish()
    }
}

impl Desktop {
    /// Opens `files` (writing into and watching `dir`) and, with `listen`, serves the local endpoint there;
    /// a taken port falls back to any free one.
    pub fn start(
        dir: PathBuf,
        files: ProjectFiles,
        listen: Option<SocketAddr>,
    ) -> Result<Desktop, DesktopError> {
        let editor = zap::server::editor(files, &dir).map_err(|e| DesktopError::server(e.to_string()))?;
        let host = Host::start(editor, Some(dir.clone()));
        let watcher = zap::server::watch::watch(&dir, host.handle())
            .ok()
            .map(|w| Box::new(w) as Box<dyn std::any::Any>);
        let endpoint = match listen {
            Some(address) => Some(serve(&dir, host.handle(), address)?),
            None => None,
        };
        Ok(Desktop {
            dir,
            host,
            _watcher: watcher,
            endpoint,
        })
    }

    pub fn endpoint(&self) -> Option<&Endpoint> {
        self.endpoint.as_ref().map(|s| &s.endpoint)
    }

    /// A connection for the window's session: messages go to the core directly, replies arrive on
    /// `outbox` (from the core's thread).
    pub fn connect(&self, outbox: Outbox) -> Link {
        let handle = self.host.handle();
        let id = handle.connect(
            zap_session::rights::Authority::Owner,
            Box::new(move |message| {
                let _ = outbox.unbounded_send(Incoming::Message(Box::new(message)));
            }),
        );
        Link::new(move |message| {
            if handle.message(id, message) {
                Ok(())
            } else {
                // Untranslated: errors name their cause in English, as those of the server do.
                Err(ConnectionError::closed("the editor server stopped".to_owned()))
            }
        })
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        if let Some(serving) = self.endpoint.take() {
            let _ = serving.stop.send(());
            let _ = serving.thread.join();
        }
    }
}

fn serve(dir: &std::path::Path, handle: HostHandle, address: SocketAddr) -> Result<Serving, DesktopError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| DesktopError::server(e.to_string()))?;
    let listener = runtime
        .block_on(async {
            match tokio::net::TcpListener::bind(address).await {
                Ok(listener) => Ok(listener),
                Err(_) => tokio::net::TcpListener::bind(SocketAddr::new(address.ip(), 0)).await,
            }
        })
        // Untranslated: errors name their cause in English, as those of the server do.
        .map_err(|e| DesktopError::server(format!("listening on {address}: {e}")))?;
    let bound = listener
        .local_addr()
        .map_err(|e| DesktopError::server(e.to_string()))?;

    let token = zap::api::login::secret().map_err(|e| DesktopError::server(e.to_string()))?;
    let config = zap::api::Config {
        access: zap::api::Access {
            allowed_hosts: vec![bound.to_string()],
            token: Some(token.clone()),
        },
        simulation: zap::sim::Settings::from_process().in_project(dir),
        trees: Some(Arc::new(zap::server::trees::Trees::open(
            dir,
            handle.clone(),
            bound,
        ))),
        ..zap::api::Config::default()
    };
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let (started, ready) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("zap-endpoint".to_owned())
        .spawn(move || {
            runtime.block_on(async move {
                let _ = started.send(());
                let shutdown = async {
                    let _ = stopped.await;
                };
                let _ = axum::serve(
                    zap::server::ws::no_delay(listener),
                    zap::api::router_with(handle, &config),
                )
                .with_graceful_shutdown(shutdown)
                .await;
            });
        })
        .map_err(|e| DesktopError::server(e.to_string()))?;
    let _ = ready.recv();
    Ok(Serving {
        endpoint: Endpoint { address: bound },
        stop,
        thread,
        _published: zap::server::publish(dir, bound, Some(token)).ok(),
    })
}
