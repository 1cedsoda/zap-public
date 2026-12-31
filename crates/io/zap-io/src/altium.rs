//! Altium import (`docs/13-interop.typ`): a project (`.PrjPcb`), its schematics (`.SchDoc`) and its board
//! (`.PcbDoc`) read into plain data, connected as Altium connects them, and lifted into a Zap project by the way KiCad's
//! designs take. Pure: bytes in, files out.
//!
//! ```text
//! ole      Compound::open(bytes).stream(&[..])             the file system in every Altium document
//! record   Record, Reader, Block                           its texts and bytes
//! project  Project::parse(bytes)                           documents, options, variants
//! sch      Sheet::parse(bytes)                             what a sheet draws
//! connect  load(..) -> Design; connect(&Design)            Altium's connectivity -> kicad::Netlist
//! pcb      Board::parse(bytes)                             figures, objects and models of a board
//! lift     lift(&Input) -> kicad::Output                   the files of a Zap project
//! library  read(bytes, folder) -> Vec<Converted>           the symbols and footprints of a library, as KiCad's files
//! ```

pub mod connect;
mod error;
pub mod library;
pub mod lift;
mod ole;
pub mod pcb;
pub mod project;
pub mod record;
pub mod sch;

pub use connect::{Design, connect, load};
pub use error::AltiumError;
pub use lift::{Input, lift};
pub use ole::Compound;
pub use project::Project;
