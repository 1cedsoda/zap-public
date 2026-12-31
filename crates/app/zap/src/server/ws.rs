//! The WebSocket endpoint: `GET /session` upgrades to a WebSocket that carries the editor protocol, one
//! JSON message per text frame ([`zap_protocol::encode`]), snapshots packed in binary frames for who asked for it
//! ([`zap_protocol::packed`]). Closing the socket leaves the session.
//!
//! What a connection may cost the server is bounded ([`Limits`]): a larger frame or message ends the
//! connection, more clients than allowed are refused with 503, and a client that reads slower than the
//! server writes is disconnected once its queue is full (close code 1008, reason `server.slow_client`)
//! instead of the server buffering for it without end.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use zap_protocol::{Request, ServerMessage};

use crate::api::access::Credential;
use crate::server::HostHandle;
use crate::server::packed::Frames;
use crate::server::queued::Queued;

/// The path clients connect to.
pub const SESSION_PATH: &str = "/session";

/// The close reason sent to a client whose outgoing queue overflowed.
pub const SLOW_CLIENT: &str = "server.slow_client";

/// What one WebSocket endpoint accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The largest message (and frame) a client may send, in bytes. A whole-file edit is the largest
    /// message the protocol has; project files are capped at 8 MiB when loaded.
    pub max_message_bytes: usize,
    /// Connections at the same time; more are answered 503.
    pub max_clients: usize,
    /// Messages waiting to be written to one client; a client that falls this far behind is disconnected.
    pub outgoing_queue: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_message_bytes: 16 * 1024 * 1024,
            max_clients: 64,
            outgoing_queue: 4096,
        }
    }
}

#[derive(Clone, Debug)]
struct Endpoint {
    handle: HostHandle,
    limits: Limits,
    clients: Arc<AtomicUsize>,
}

/// The routes of the editor server: `/session` (WebSocket) and `/` (a line naming the server).
pub fn router(handle: HostHandle) -> Router {
    router_with(handle, Limits::default())
}

/// [`router`] with these limits. Nobody is asked for a token: every client has the rights of the owner.
pub fn router_with(handle: HostHandle, limits: Limits) -> Router {
    routes(handle, limits)
        .route(
            "/",
            get(|| async { "zap editor server; the editor protocol is at /session\n" }),
        )
        .layer(axum::Extension(Credential::Owner))
}

/// `/session` alone, behind a guard that adds the [`Credential`] ([`crate::api::access::guard`]).
pub fn routes(handle: HostHandle, limits: Limits) -> Router {
    Router::new()
        .route(SESSION_PATH, get(upgrade))
        .with_state(Endpoint {
            handle,
            limits,
            clients: Arc::new(AtomicUsize::new(0)),
        })
}
/// `listener` with Nagle's algorithm off on every connection: a reply is one small WebSocket frame after the
/// deltas, and with Nagle and the peer's delayed acknowledgement it waits about 40 ms to be sent
/// (edit to screen). Large messages leave through [`Queued`].
pub fn no_delay(
    listener: tokio::net::TcpListener,
) -> impl axum::serve::Listener<Io = Queued<tokio::net::TcpStream>, Addr = std::net::SocketAddr> {
    NoDelay(listener)
}

struct NoDelay(tokio::net::TcpListener);

impl axum::serve::Listener for NoDelay {
    type Io = Queued<tokio::net::TcpStream>;
    type Addr = std::net::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let (tcp, address) = axum::serve::Listener::accept(&mut self.0).await;
        let _ = tcp.set_nodelay(true);
        (Queued::new(tcp), address)
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.0.local_addr()
    }
}
/// Serves [`router`] on `listener` until `shutdown` completes.
pub async fn serve(
    listener: tokio::net::TcpListener,
    handle: HostHandle,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    axum::serve(no_delay(listener), router(handle))
        .with_graceful_shutdown(shutdown)
        .await
}

/// Counts a connection while it lives.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(clients: &Arc<AtomicUsize>, max: usize) -> Option<Slot> {
        let taken = clients
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < max).then_some(n + 1)
            })
            .is_ok();
        taken.then(|| Slot(Arc::clone(clients)))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

async fn upgrade(
    ws: WebSocketUpgrade,
    axum::Extension(credential): axum::Extension<Credential>,
    State(endpoint): State<Endpoint>,
) -> Response {
    let Some(slot) = Slot::take(&endpoint.clients, endpoint.limits.max_clients) else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "server.too_many_clients: the editor server has as many clients as it accepts\n",
        )
            .into_response();
    };
    let limits = endpoint.limits;
    ws.max_message_size(limits.max_message_bytes)
        .max_frame_size(limits.max_message_bytes)
        .on_upgrade(move |socket| session(socket, endpoint.handle, credential, limits, slot))
}

async fn session(socket: WebSocket, handle: HostHandle, credential: Credential, limits: Limits, _slot: Slot) {
    let (mut outgoing, mut incoming) = socket.split();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<ServerMessage>(limits.outgoing_queue.max(1));
    let overflowed = Arc::new(AtomicBool::new(false));
    let mut sender = Some(tx);
    let flag = Arc::clone(&overflowed);
    let sink = Box::new(move |message| {
        if let Some(tx) = &sender
            && let Err(error) = tx.try_send(message)
        {
            if matches!(error, tokio::sync::mpsc::error::TrySendError::Full(_)) {
                flag.store(true, Ordering::Release);
            }
            // Dropping the sender lets the writer drain what is queued and close the connection.
            sender = None;
        }
    });
    let id = handle.connect(credential.authority(), sink);
    let packs = Arc::new(AtomicBool::new(false));
    let (packed, wanted) = (handle.packed.clone(), Arc::clone(&packs));
    let mut writer = tokio::spawn(async move {
        while let Some(message) = rx.recv().await {
            let frames = match wanted.load(Ordering::Acquire) {
                true => packed.frames(message),
                false => zap_protocol::encode(&message).map(Frames::Text),
            };
            let frames = match frames {
                Ok(Frames::Text(text)) => vec![Message::Text(text.into())],
                Ok(Frames::Binary(pieces)) => pieces.into_iter().map(Message::Binary).collect(),
                Err(_) => Vec::new(),
            };
            for frame in frames {
                if outgoing.send(frame).await.is_err() {
                    return;
                }
            }
        }
        if overflowed.load(Ordering::Acquire) {
            let _ = outgoing
                .send(Message::Close(Some(CloseFrame {
                    code: axum::extract::ws::close_code::POLICY,
                    reason: SLOW_CLIENT.into(),
                })))
                .await;
        }
    });
    loop {
        let frame = tokio::select! {
            frame = incoming.next() => frame,
            _ = &mut writer => break,
        };
        let Some(Ok(frame)) = frame else {
            break;
        };
        match frame {
            Message::Text(text) => match zap_protocol::decode_client(text.as_str()) {
                Ok(message) => {
                    // Before the editor hears of it, so before there is a snapshot to send.
                    if let Request::Hello(hello) = &message.request {
                        packs.store(hello.packed, Ordering::Release);
                    }
                    if !handle.message(id, message) {
                        break;
                    }
                }
                Err(error) => handle.fault(id, error.code(), error.to_string()),
            },
            Message::Binary(_) => handle.fault(
                id,
                "protocol.binary",
                "the editor protocol is JSON in text frames".to_owned(),
            ),
            Message::Close(_) => break,
            Message::Ping(_) | Message::Pong(_) => {}
        }
    }
    handle.disconnect(id);
    writer.abort();
}
