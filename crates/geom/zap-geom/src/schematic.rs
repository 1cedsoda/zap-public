//! Schematic sheets as integer geometry: the grid and its sizes ([`Metrics`]), the shapes of symbols with
//! their pins ([`symbol`]), the room labels take, and a sheet laid out as plain data ([`Laid`]).

mod cut;
pub mod drawing;
mod grid;
mod label;
mod laid;
mod metrics;
pub mod symbol;

pub use cut::Cut;
pub use grid::{
    AxisRun, Xf, Xy, add, chord, cos_pi, length, mirror_x, normalized, point, polylines_cross, round_down,
    round_up, rounded_outline, scale, sorted_arms, trimmed, turn, turn_points, unit,
};
pub use label::{half_cell, label_extent, label_reach, upright_name_box};
pub use laid::{
    Arranged, Cable, DesignNets, Evidence, Flag, Laid, Layout, NetInfo, PinPlan, Raw, Recipe, Sheet, Tap,
    Term, Wired, label_for, rail_label,
};
pub use metrics::{Metrics, text_width};
