//! Generate, do not draw (`docs/parts/00-vision.typ`). A package outline ([`zs_identity::Outline`]) drives a
//! call of `std::package` ([`call`]), which draws the land pattern ([`footprint`]), and a degraded body ([`body`]); a pin
//! table drives a symbol ([`symbol`]). Nothing here reads a package name.
//! `zs-check` compares the land patterns with those of KiCad and LibrePCB.

pub mod body;
pub mod call;
mod dims;
pub mod footprint;
pub mod symbol;

pub use dims::package;

/// 4: SOT-223-3 numbers its tab 2 (the pin it is tied to), not 4.
/// 5: TO-252 and TO-263 (DPAK, D2PAK; tab is pin 2); MSOP with exposed pad gets it.
/// 6: SOT-89-5 (five pads, pin 2 across); SSOP is MO-150 unless the lead span says 4.4 mm or 150 mil.
/// 7: generated from an outline: SOIC from 18 leads on is the wide body, rectangular QFN and DFN have their
/// sides the right way round, exposed pads have the usual size of their body.
/// 8: std draws the land patterns.
pub const GENERATOR_VERSION: u32 = 8;
