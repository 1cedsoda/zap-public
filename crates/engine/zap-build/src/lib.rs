//! The project a path belongs to and the projects around it ([`project`]), and what is built from it
//! elaborated: the one compilation every front end asks ([`Build`]), the fab target and the checks of a design
//! ([`target`]), its designators ([`designate`]), its lock ([`supply`]) and its KiCad forms ([`kicad`]).

mod build;
pub mod change;
pub mod compare;
pub mod currents;
pub mod datasheet;
pub mod date;
pub mod designate;
pub mod device;
pub mod exchange;
pub mod fixture;
pub mod kicad;
pub mod labels;
pub mod library;
pub mod lifecycle;
pub mod limits;
pub mod manufacture;
mod models;
pub mod modules;
pub mod packages;
pub mod panel;
pub mod pins;
pub mod project;
pub mod quote;
pub mod ready;
pub mod release;
pub mod routed;
pub mod schematic;
pub mod selection;
pub mod series;
pub mod stages;
pub mod supply;
pub mod target;
pub mod testing;
mod waived;
pub mod where_used;

pub use build::{Build, BuildOptions, Checks, Files, INTERNAL, Layout, Outcomes, RuleFindings};
pub use designate::{Numbering, Role};
pub use models::{Dressed, ImportedModel, ModelSource};
