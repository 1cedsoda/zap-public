//! Language server for Zap. Native only.
//!
//! The binary `zap-lsp` speaks LSP over standard input and output ([`lsp_server`]). Everything it does is
//! here as a library: a [`Workspace`] holds the project in memory (open buffers over the disk text, the
//! standard library mounted as `zap` mounts it), and the [`handlers`] map `zap_lang::project`'s analysis (parse,
//! check, elaborate, lint, as `zap check` runs it) and its plain-data queries to LSP types, so they are
//! tested without a client. [`server::Server`] maps protocol messages to them.
//!
//! Offered: full text sync; diagnostics on every change with codes, related locations and quick fixes from
//! the diagnostics' fixes; formatting in the project's spelling; hover with type and phase; go to
//! definition; references; document symbols; completion of names in scope and unit suffixes; semantic tokens
//! of files. It builds the context the running editor of the project shows, or the one the client's
//! settings name ([`shown`]).

mod error;
pub mod handlers;
pub mod position;
pub mod project;
pub mod server;
pub mod shown;
mod stdio;
mod workspace;

pub use error::ServerError;
pub use stdio::serve;
pub use workspace::{Analysis, Workspace};
