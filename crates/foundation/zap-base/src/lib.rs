//! The foundation every other crate builds on: plain values and ports, no design knowledge.
//!
//! - [`abi`]: the values and their encoding at the boundary to a WebAssembly module.
//! - [`num`]: exact and interval numbers, integer geometry, platform-identical math, stable hashes.
//! - [`units`]: dimensions, units and quantity display.
//! - [`color`]: the color type scenes, drawings and 3D exports share.
//! - [`diag`]: diagnostics as data, their rendering, and text edits with their algebra.
//! - [`engine`]: the name of an out-of-process engine in results and cache keys.
//! - [`files`]: what a file of a project is and which renderers show it.
//! - [`grid`]: the grid and snap settings of the 2D views, and lengths as people write them.
//! - [`world`]: the [`world::World`] port through which files and packages come in.

pub mod abi;
pub mod color;
pub mod diag;
pub mod engine;
pub mod files;
pub mod grid;
pub mod num;
pub mod units;
pub mod world;
