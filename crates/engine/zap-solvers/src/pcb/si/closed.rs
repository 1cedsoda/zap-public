//! The closed forms. Lengths are ratios or share one unit (nanometres); every function gives the impedance in
//! ohm and the effective permittivity of a mode. References and errors are in [`super::model`].

pub(super) mod coplanar;
pub(super) mod microstrip;
pub(super) mod stripline;
