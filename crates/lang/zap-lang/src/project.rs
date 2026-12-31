//! A Zap project as every front end sees it: the manifest (`zap.toml`), the standard library mounted into
//! the world and one analysis with the findings of the program, the lints and the levels of the manifest, all as plain
//! data. Pure: files come through the [`zap_base::world::World`] port; the command line, the language server and MCP
//! are adapters over this crate.
//!
//! - [`Manifest`]: `zap.toml` read with a real TOML parser; its problems are diagnostics.
//! - [`stdlib`]: the standard library compiled in; [`ProjectWorld`] mounts it (or any std files) over a
//!   world at the directory the checker reads std from.
//! - [`discover`]: where a project and its root file are, and which directories hold no sources.
//! - [`links`]: the folders that are projects of their own, and the projects `[dependencies]` names.
//! - [`analyze_with`]: the one pipeline; [`Analysis`] holds the elaborated design, the diagnostics in path order and
//!   their [`zap_base::diag::Report`]s.

mod analysis;
pub mod discover;
pub mod links;
mod manifest;
pub mod stdlib;
mod world;

pub use analysis::{
    Analysis, AnalyzeOptions, DesignRules, LintScope, Sources, analyze_with, apply_levels, judged_levels,
    once, waive,
};
pub use links::{LinkProblem, ProjectLinks};
pub use manifest::{
    CodeLevel, DEFAULT_MAIN, Dependency, DependencySource, MANIFEST_PROBLEM, MANIFEST_SYNTAX, Manifest,
    PackageKind, same_entry,
};
pub use world::{ProjectWorld, STD_DIR, is_std};
