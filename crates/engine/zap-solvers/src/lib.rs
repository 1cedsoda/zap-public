//! What searches for a solution the design leaves open: placement and routing of the board ([`board`], on
//! the grid router [`route`]), the arrangement of schematic sheets ([`schematic`]), and parts from families
//! and distributor offers ([`parts`], [`supply`]), and the numbers of the parts ([`designators`]), what a build costs ([`quote`]), and the port to libraries of parts ([`library`]). Also the stackup model and the signal
//! integrity engine of the board ([`pcb`]) and the simulation port ([`sim`]), whose engine runs in an
//! application. Pure and deterministic, results are plain data.

pub mod board;
pub mod designators;
pub mod library;
pub mod parts;
pub mod pcb;
pub mod quote;
pub mod route;
pub mod schematic;
pub mod sim;
pub mod solver;
pub mod supply;
