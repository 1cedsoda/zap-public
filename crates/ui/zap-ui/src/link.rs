//! The connection of a [`crate::Session`] to an editor server, as the shells build it: a function that
//! sends a message, and a channel the messages from the server arrive on.

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use zap_client::{Connection, ConnectionError};
use zap_protocol::{ClientMessage, ServerMessage};

/// Sends one message to the editor server.
pub type SendFn = Box<dyn FnMut(ClientMessage) -> Result<(), ConnectionError>>;

/// The sending half: a [`zap_client::Connection`] over a closure (an in-process host's handle, a
/// WebSocket).
pub struct Link {
    send: SendFn,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Link")
    }
}

impl Link {
    pub fn new(send: impl FnMut(ClientMessage) -> Result<(), ConnectionError> + 'static) -> Link {
        Link { send: Box::new(send) }
    }
}

impl Connection for Link {
    fn send(&mut self, message: ClientMessage) -> Result<(), ConnectionError> {
        (self.send)(message)
    }
}

/// What arrives from the server: a message, or the end of the connection with a reason.
#[derive(Clone, Debug)]
pub enum Incoming {
    Message(Box<ServerMessage>),
    Closed(String),
}

/// The receiving half; the sender is `Send` and may be fed from any thread.
pub type Inbox = UnboundedReceiver<Incoming>;
pub type Outbox = UnboundedSender<Incoming>;

/// A new channel for the messages from the server.
pub fn inbox() -> (Outbox, Inbox) {
    unbounded()
}
