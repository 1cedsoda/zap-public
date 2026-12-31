//! The editor in the browser: GPUI as WebAssembly, connected over WebSocket to the editor server that
//! serves it (`zap edit --web`; while developing, `trunk watch` in this directory and `zap edit --web --ui
//! dist`). The web build contains no server and connects to no other: an editor server refuses pages of
//! another origin.
//!
//! Query parameters: `project` (the project's name, for servers with several), `user`, `theme` (`light`,
//! `dark`), `lang` (`en`, `zh`), and the workspace's start-up options of `zap_ui::model::script` (`view`, `select`, `open`,
//! `renderer`, `panel`, `palette`).
#![cfg_attr(target_family = "wasm", no_main)]

#[cfg(target_family = "wasm")]
mod downloads;
#[cfg(target_family = "wasm")]
mod drawings;
#[cfg(target_family = "wasm")]
mod web;

/// Natively there is nothing to run: the desktop program is `zap-desktop`.
#[cfg(not(target_family = "wasm"))]
fn main() {}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    web::start();
}
