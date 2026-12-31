//! The board as drawings: [`build_scene`] turns a design and a [`zap_geom::board::Board`] into one
//! [`crate::Scene`] for 2D and 3D: a layer per stackup, drawing and board layer, the outline, the parts'
//! footprints, the ratsnest, the board slab, the copper and the generated part bodies, with picking ids that
//! map back to instance, pad and net ([`Pick`]). [`affinity`] and [`mark`] add affinity lines and rule
//! findings to a scene; [`assembly_drawing`] and [`drill_drawing`] are the sheets a fab gets.

pub mod affinity;
mod assembly;
mod device;
pub mod dimension;
mod drill_map;
mod hand_sheet;
mod mark;
mod mesh;
mod piece;
pub mod regions;
pub mod room;
mod scene;
pub mod solids;

pub use assembly::assembly_drawing;
pub use device::{Stand, build_device_scene};
pub use drill_map::{Tool, drill_drawing, drill_plan, drill_symbol};
pub use hand_sheet::{HandRow, hand_sheet};
pub use mark::{DRC_LAYER, ERROR_COLOR, MARKER_WIDTH, WARNING_COLOR, mark, mark_bodies, mark_things};
pub use scene::{
    BACKGROUND, BoardView, COURTYARD_WIDTH, EXACT_TREE_LIMIT, Moved, OUTLINE_WIDTH, Pick, RATSNEST,
    RATSNEST_WIDTH, ZONE_ALPHA, build_folded_scene, build_moved, build_scene, build_scene_cached,
    build_scene_with, fab_layer, layer_id, model_scene, spanning_tree,
};
pub use solids::SceneCache;
