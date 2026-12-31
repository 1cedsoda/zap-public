//! Signal integrity of printed lines: impedance, effective permittivity and delay of a trace or an
//! edge-coupled pair, the inverse (width or gap for a target impedance), and a two-dimensional field solver.
//!
//! A [`Line`] is the cross-section as plain numbers; [`line_on`] derives it from a list of layers. [`impedance`]
//! evaluates it with a closed-form [`Model`] or with the solver in [`field`], [`solve`] inverts it. Each model
//! states its references, its range and its error against the field solver as data ([`Model::info`]); a line
//! outside the range is still evaluated, and the result names every [`Excursion`].
//!
//! Everything is quasi-static and lossless: conductors are perfect with rectangular cross-sections (no etch
//! taper, no roughness), and the dispersion of the microstrip mode is not modelled. The permittivity of a
//! material at a frequency is the caller's (`er` is a number here). The stated error is that of the method
//! alone; tolerances of the fab come on top.

mod closed;
mod error;
pub mod field;
mod impedance;
mod layers;
mod line;
mod math;
mod model;
mod solve;

pub use error::{SiError, SiErrorKind};
pub use impedance::{Band, Impedance, Method, Mode, Modes, Source, impedance};
pub use layers::{Layer, Trace, line_on};
pub use line::{Above, Cover, Dielectric, Line};
pub use model::{Excursion, Model, ModelInfo, Parameter, Range};
pub use solve::{Quantity, Solution, Target, Unknown, solve};

/// Speed of light in vacuum, m/s (exact).
pub const SPEED_OF_LIGHT: f64 = 299_792_458.0;
/// Wave impedance of vacuum, Ω (CODATA 2018).
pub const VACUUM_IMPEDANCE: f64 = 376.730_313_668;

#[cfg(test)]
mod tests;
