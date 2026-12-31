//! Geometry above the design model: sketches and their solver, polygons, the board's layers and stackup,
//! footprints, imported CAD models, the finished board with its copper zones, and the shapes of schematic symbols. Everything is
//! integer geometry (`zap_base::num::Nm`) and pure; nothing here draws, routes or places.

pub mod board;
pub mod cad;
pub mod drawing;
pub mod footprint;
pub mod layers;
pub mod mech;
pub mod poly;
pub mod schematic;
pub mod sketch;
pub mod solve;
pub mod stack;
pub mod value;
