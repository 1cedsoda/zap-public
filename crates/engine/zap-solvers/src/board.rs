//! Placing and routing a board: from an elaborated design to a finished
//! [`zap_geom::board::Board`].
//!
//! Parts are placed by constraint ([`solve_layout`], `docs/07-layout.typ`): `near(c1, u1.vdd)`, rows, `dist(..)` and
//! `align_x/y`, solved by [`zap_geom::solve`] with least change; the outline follows a `board_outline`
//! ([`outline_polygon`]). Parts without a placement go on a grid beside the
//! others ([`auto_place`]).
//!
//! [`layout_design`] does all of it, routes the tracks ([`tracks`]) and pours the zones ([`zap_geom::board::pour`]): the one
//! pipeline of every board, with pins and without.

pub mod affinity;
mod bend;
mod copies;
mod generated;

mod layout;
pub mod panel;
pub mod pinned;
pub mod place;
mod setup;
pub mod spacing;
pub mod swap;
pub mod tracks;
pub mod tune;
pub mod vias;
mod view;
pub mod wires;

pub use layout::{
    CORNER_SEGMENTS, LayoutSolution, PlaceOptions, SoftTerm, outline_polygon, part_boxes, rounded_rect,
    solve_layout, stated_outline,
};
pub use pinned::layout_design;
pub use setup::{BoardSetup, LayoutCache};
pub use tracks::RouteRules;
pub use vias::ViaProcess;
pub use view::{AUTO_GAP, OUTLINE_MARGIN, auto_place, first_board, fit_outline, preview_board};
