//! KiCad import (`docs/13-interop.typ`): KiCad 6 to 9 files (`.kicad_sch` with hierarchical sheets,
//! `.kicad_pcb`, `.kicad_sym`, `.kicad_mod`, `.net`) read into plain data and lifted into a Zap project.
//! Pure: text in, files out; reading and writing them is the caller's business.
//!
//! ```text
//! sexpr     parse(text) -> Sexpr, Sexpr::write                     the lossless tree of every KiCad file
//! sch       Schematic::parse(&tree)                                symbols, wires, labels, sheets
//! connect   load(root, text, read) -> Loaded; connect(&Loaded)     KiCad's connectivity -> Netlist
//! pcb       Board::parse(&tree)                                    footprints, pads, tracks, vias, zones, edges
//! footprint library_form(&placed) -> .kicad_mod tree; convert(..) -> zap_geom::footprint::Footprint
//! lift      lift(&Input) -> Output { files, losses, footprints }   the Zap project
//! netlist   parse(.net), compare(a, b)                             connectivity by partition
//! export    export::board(&Board) -> .kicad_pcb text               a Zap board back to KiCad
//! ```
//!
//! The generated project registers its footprints as fixed footprints: `footprints/<name>.kicad_mod`
//! next to `zap.toml`, named by `Package::Fixed("<name>")` on the instance; a tool that builds boards
//! reads them with [`read_footprint`] into `zap_geom::board::Footprints::named`.

mod connect;
mod error;
pub mod export;
pub mod footprint;
pub mod geom;
pub mod library;
pub mod lift;
pub mod names;
pub mod netlist;
pub mod pcb;
pub mod sch;
pub mod sexpr;
pub mod symbol;
pub mod units;

pub use connect::{Bundle, Called, Loaded, Net, Netlist, Part, SheetInst, connect, load};
pub use error::KicadError;
pub use lift::{Input, Output, Stats, lift};
pub use pcb::Board;
pub use sch::Schematic;
pub use sexpr::Sexpr;

/// Something of the KiCad design the import could not carry over, or carried over approximately.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Loss {
    /// A stable kind (`footprint.pad_shape`, `board.inner_layer`).
    pub kind: &'static str,
    pub message: String,
}

impl Loss {
    pub fn new(kind: &'static str, message: String) -> Loss {
        Loss { kind, message }
    }
}

/// A footprint data file (`.kicad_mod`, library form) as a Zap footprint, with the default mask and
/// paste margins of KiCad's board setup (both zero).
pub fn read_footprint(text: &str) -> Result<(zap_geom::footprint::Footprint, Vec<Loss>), KicadError> {
    let tree = sexpr::parse(text)?;
    if !matches!(tree.head(), Some("footprint" | "module")) {
        return Err(KicadError::format(
            "footprint".to_owned(),
            tree.head().unwrap_or("").to_owned(),
        ));
    }
    Ok(footprint::convert(&tree, footprint::Defaults::default()))
}

/// A board file read.
pub fn read_board(text: &str) -> Result<Board, KicadError> {
    Board::parse(&sexpr::parse(text)?)
}

/// A symbol library (`.kicad_sym`) as Zap components, one per symbol that is not a power symbol.
pub fn symbol_library(text: &str) -> Result<String, KicadError> {
    let tree = sexpr::parse(text)?;
    if tree.head() != Some("kicad_symbol_lib") {
        return Err(KicadError::format(
            "kicad_symbol_lib".to_owned(),
            tree.head().unwrap_or("").to_owned(),
        ));
    }
    Ok(lift::components_source(&symbol::library(&tree)))
}

#[cfg(test)]
mod tests;
