//! The query core (spec sections 7 to 9): what a checked program means.
//!
//! A module with its arguments elaborates to a [`Fragment`](fragment::Fragment), which names nothing outside itself:
//! objects are numbered locally, places are relative to their top-level statement, and what the caller passes in by
//! reference is a numbered stub. So equal calls share one fragment, and an edit rebuilds only the fragments whose
//! source or arguments it touches.

pub mod codes;
pub mod conductor;
pub mod context;
mod cycle;
pub mod design;
pub mod eval;
pub mod external;
pub mod facts;
pub mod fragment;
pub mod geometry;
pub mod joint;
mod library;
mod matching;
mod open;
pub mod origin;
pub mod outside;
pub mod patch;
pub mod path;
pub mod quantity;
pub mod scale;
pub mod select;
pub mod settle;
pub mod substitute;
pub mod sym;
pub mod testing;
pub mod title;
pub(super) mod union;
pub mod value;
pub(super) mod walk;
pub mod world;
