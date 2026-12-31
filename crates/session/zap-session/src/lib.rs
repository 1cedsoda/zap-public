//! The editing session: operations as minimal text edits with undo ([`ops`]), the editor server's core
//! ([`editor`]), the three-way merge on syntax trees ([`merge`]), and a schematic sheet from design to scene ([`schematic`]).

pub mod editor;
pub mod merge;
pub mod ops;
pub mod rights;
pub mod schematic;
