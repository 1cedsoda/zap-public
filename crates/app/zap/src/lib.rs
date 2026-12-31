//! The `zap` application: the command line ([`cli`]), the language server ([`lsp`]), the editor server
//! ([`server`]) with its HTTP and MCP interfaces for agents ([`api`]), the simulation engine ([`sim`]), STEP import ([`cad`]), the data of documents ([`doc`]) and WebAssembly
//! modules ([`code`]).
//! Native only: on WebAssembly the crate is empty, so the `golden` test can link the pure crates there.
#![cfg(not(target_family = "wasm"))]

pub mod api;
pub mod cad;
pub mod cli;
pub mod code;
pub mod datasheet;
pub mod date;
pub mod deps;
pub mod doc;
mod engine;
pub mod fab;
pub mod libraries;
pub mod lsp;
pub mod releases;
pub mod server;
pub mod sim;
