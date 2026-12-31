//! A finished board as data: what placing and routing produce and what every reader (rules, writers,
//! drawings) takes in.
//!
//! [`Placement`]s are plain values per instance path (the front end lowers `place(..)` into them), composed through nested blocks by [`Placements::world`]. A [`Board`] adds the outline, the
//! stackup, the copper and the silkscreen's designators ([`Legend`]). [`resolve`] gives each part its
//! footprint (a placeholder without one).
//!
//! [`zones`] pours the copper zones around pads, tracks and vias ([`pour`]) and says
//! which pads copper joins ([`joins::copper_joins`]).
//!
//! [`affinity`] measures the design's affinities (where purpose-marked parts belong) on the placed
//! footprints: scores, and plain anchor terms with a soft cost for a placement
//! solver.

pub mod affinity;
pub mod apart;
mod artwork;
mod colors;
pub mod content;
pub mod copper;
pub mod current;
mod data;
pub mod dimension;
pub mod distances;
pub mod fingerprint;
pub mod footprint;
pub mod joins;
mod legend;
pub mod measure;
pub mod memo;
pub mod near;
mod placement;
mod printed;
mod regions;
pub mod relation;
pub mod room;
pub use regions::BoardLayers;
pub mod signal;
pub mod zones;

pub use artwork::{Artwork, Marking, artwork};
pub use colors::{
    BOARD_COLOR, CERAMIC_COLOR, COVERLAY_COLOR, GOLD_COLOR, METAL_COLOR, MODEL_COLOR, PART_COLOR,
    PLASTIC_COLOR, STIFFENER_COLOR, material_color, slab_color, stiffener_color,
};
pub use data::Board;
pub use footprint::{
    DENSITY_PARAM, Footprint, Footprints, PACKAGE_PARAM, PADS_PARAM, Pad, PartFootprint, findings,
    names_part, pins_of, resolve, undecided,
};
pub use joins::JoinCache;
pub use legend::{Legend, LegendStyle, place_legends, text_size, text_strokes};
pub use placement::{Placement, Placements, WorldPlacement};
pub use printed::{SilkCache, trim_silk};
pub use zones::{PadCopper, Pour, PourCache, PourWork, pad_copper, pour, pour_cached};

/// The diagnostic codes of a board, from placing it to drawing it. Renaming one is a breaking change.
pub mod codes {
    use zap_base::diag::Code;

    /// A part without a placement; it is not shown.
    pub const UNPLACED: Code = Code("board.unplaced");
    /// A reference designator that found no room on the silkscreen ([`crate::board::place_legends`]).
    pub const LEGEND_OMITTED: Code = Code("board.legend_omitted");
    /// A part whose mark at pin 1 is not printed for the pads of its neighbors ([`crate::board::trim_silk`]).
    pub const PIN_MARK_CUT: Code = Code("board.pin_mark_cut");
    /// A part without a placement that automatic placement put on a grid next to the placed parts.
    pub const AUTO_PLACED: Code = Code("board.auto_placed");
    /// A placement for a path that is not an instance of the design.
    pub const UNKNOWN_INSTANCE: Code = Code("board.unknown_instance");
    /// Placed geometry outside the `i64` nanometer range.
    pub const OVERFLOW: Code = Code("board.overflow");
    /// An outline that is not a simple polygon with an area.
    pub const INVALID_OUTLINE: Code = Code("board.invalid_outline");
    /// A stated shape (`marking`, `copper`) that has no area, or whose layer the stackup lacks.
    pub const ARTWORK_INVALID: Code = Code("board.artwork_invalid");
    /// Two different objects got the same 64-bit picking id; the first keeps it.
    pub const PICK_COLLISION: Code = Code("board.pick_collision");
    /// A pin of a part that its footprint has no pad for; it is not drawn and has no ratsnest line.
    pub const PIN_WITHOUT_PAD: Code = Code("board.pin_without_pad");
    /// The hard part of a relation that the placed parts violate.
    pub const RELATION: Code = Code("layout.relation");
    /// A part outside its room, or in that of another module.
    pub const ROOM: Code = Code("layout.room");
    /// A placement constraint names a block; only parts move by constraint, the block stays.
    pub const CONSTRAINT_TARGET: Code = Code("board.constraint_target");
    /// A placement constraint's anchor is not on the board (its part has no placement, or no such pad).
    pub const UNRESOLVED_ANCHOR: Code = Code("board.unresolved_anchor");
    /// A track statement the board cannot lay: a node without a position, a free node between manual
    /// spans, a layer the stackup lacks, a junction to nothing.
    pub const ROUTE_INVALID: Code = Code("route.invalid");
    /// An `auto` span the router found no way for; it stays in the ratsnest.
    pub const ROUTE_UNROUTED: Code = Code("route.unrouted");
    /// A track meets a pad on a layer the pad has no copper on.
    pub const ROUTE_LAYER: Code = Code("route.layer");
    /// The two members of a bundle (a differential pair) differ in length: `info` with the lengths and
    /// the skew when within the router's tolerance, a warning when matching could not
    /// bring it there.
    pub const ROUTE_PAIR_SKEW: Code = Code("route.pair_skew");
    /// A `tune` the board has no room for, or whose copper is too long already; or one that cannot be laid.
    pub const ROUTE_TUNE: Code = Code("route.tune");
    /// A fence or a stitching without a single via.
    pub const ROUTE_GENERATED: Code = Code("route.generated");
}
