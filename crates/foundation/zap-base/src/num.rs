//! Numbers for ZapDesigner: exact decimals for source literals, exact rationals with an outward-rounded
//! interval as fallback for quantities ([`Bound`], [`Limits`]), integer geometry, short decimal forms for
//! display, a stable hash, and platform-identical elementary functions.
//!
//! This crate is the only place that defines rounding rules for stored values; elementary functions go
//! through [`math`] (libm) so results are identical on every platform.

mod big;
mod bound;
mod decimal;
mod geom;
pub mod hash;
mod interval;
mod limits;
mod linear;
pub mod math;
mod rational;
pub mod round;
mod sci;
#[cfg(test)]
mod testing;

pub use bound::Bound;
pub use decimal::{Decimal, DecimalError};
pub use geom::{Angle, Nm, Point2, Vec2};
pub use interval::Interval;
pub use limits::Limits;
pub use linear::{LinearError, LinearErrorKind, LinearSystem};
pub use rational::Rational;
pub use sci::Sci;
