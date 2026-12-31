//! The editor views of ZapDesigner on GPUI (docs/11-architecture.typ, "Editor client and editor
//! server"): the same code on web and desktop, on top of `zap-client`, built only from `zap_ui::kit`
//! components and `zap_ui::theme` tokens.
//!
//! - [`Session`]: the client core (`zap_client::Client`) as a GPUI entity, fed by the messages of an
//!   editor server ([`Link`] sends, a channel receives; the shells connect them to an in-process host or
//!   a WebSocket).
//! - [`Workspace`]: the window's content: the panels of the left dock (project, outline, search,
//!   library) and the right dock (inspector, findings, layers, session), one of each on screen, around tabbed
//!   canvases (schematic, board in 2D or 3D) and code views in panes that split; a toolbar, the command
//!   palette and a status bar with the docks' icon strips.
//! - [`model`]: what the views show, as plain data with unit tests.
//!
//! Views hold GPUI entities, subscriptions and tasks, which have no useful `Debug`; the workspace lint is
//! relaxed for this crate as for `zap_ui::kit`.

#![allow(missing_debug_implementations)]

#[macro_use]
pub mod i18n;
pub mod canvas;
pub mod code;
pub mod editing;
pub mod files;
mod fitting;
pub mod importing;
pub mod kit;
mod link;
pub mod model;
#[cfg(not(target_family = "wasm"))]
pub mod native;
mod ordering;
pub mod panels;
mod session;
mod similar;
pub mod theme;
pub mod workspace;

pub use link::{Inbox, Incoming, Link, Outbox, inbox};
pub use session::{Connection, Endpoint, Level, LogLine, Session, SessionEvent, views};
pub use workspace::{Workspace, WorkspaceEvent};

/// Registers the kit (theme, fonts, keys) and the workspace's key bindings. Call once before the first
/// window.
pub fn init(cx: &mut gpui::App, theme: crate::theme::Theme) {
    crate::kit::init(cx, theme);
    workspace::bind_keys(cx);
    canvas::bind_keys(cx);
    panels::bind_keys(cx);
    editing::bind_keys(cx);
}
