//! The desktop shell's non-visual parts: finding the project of a path, the recent projects, and the
//! in-process editor server with its local endpoint (`main.rs` is the window).

mod host;
mod project;

#[cfg(test)]
mod tests;

pub use host::{Desktop, Endpoint};
pub use project::{
    DesktopError, Recent, files, load_language, open, store_language, workbench_file, write_workbench,
};
