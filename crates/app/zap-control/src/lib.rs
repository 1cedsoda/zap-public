//! Hosted sessions (docs 19, "Hosted editing in sandboxes"): one editor server (`zap edit --web`) per session, in a
//! sandbox or as a child process, and one gateway in front of all of them. The threat model is `docs/hosting-security.md`.
//!
//! - [`control`] owns the sessions: it starts, pauses, resumes and removes them through the port
//!   [`backend::SessionBackend`] and moves their commits between the sandbox and the Git host. The Git credential and
//!   the owner tokens of the editors are here and go nowhere else.
//! - [`api`] serves that to the gateway, on loopback and with a token.
//! - [`gateway`] is what browsers and agents reach: it knows the people, finds the session of a request and passes the
//!   request on. It trusts nothing a session answers.

#[cfg(unix)]
pub mod api;
#[cfg(unix)]
pub mod backend;
#[cfg(unix)]
pub mod cli;
#[cfg(unix)]
pub mod control;
#[cfg(unix)]
pub mod error;
#[cfg(unix)]
pub mod gateway;
#[cfg(unix)]
pub mod git;
#[cfg(unix)]
mod process;
#[cfg(unix)]
pub mod secret;
#[cfg(unix)]
pub mod session;
#[cfg(unix)]
pub mod store;
