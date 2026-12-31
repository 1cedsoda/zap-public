//! The elaborated design model: definitions, instances, ports, nets, interfaces, collections and
//! fields as plain data with a builder API ([`Design`]), and the derivation of nets from connections
//! ([`Design::netlist`]) with the naming rule of spec section 7.3 ([`net_name`]), the one
//! implementation of that rule.
//!
//! Identity is the [`Path`]; every map is ordered by path and connections are stored as sets, so no result
//! depends on the order in which the elaborator made its calls.

pub mod codes;
mod def;
mod design;
mod dimension;
mod document;
mod error;
pub mod fast;
pub mod field;
mod generated;
mod layout;
mod moved;
mod netlist;
mod panel;
mod path;
mod placed;
mod purpose;
pub mod refdes;
mod relation;
pub mod resolve;
pub mod schematic;
mod swap;
mod track;
mod value;
mod via;

pub use def::{ComponentDef, FieldDecl, InterfaceDef, PortType};
pub use design::{Collection, Design, Instance, Link, LinkSet, Node, NodeKind, Object, PathMap};
pub use dimension::{DimensionKind, DimensionSpec, Round, RoundMeasure};
pub use document::{DocDrawing, DocSection, Documents, Translated};
pub use error::{ModelError, ModelErrorKind};
pub use generated::{FenceSpec, Generated, GeneratedSpec, GeneratedVia, StitchingSpec, TeardropSpec};
pub use layout::{
    ApartSpec, Arrangement, ArtworkKind, ArtworkLayer, ArtworkSpec, BoardLayout, BodyGapSpec, BreakLineSpec,
    BreakUse, KeepinSpec, KeepoutSpec, LayoutConstraint, LayoutRule, LengthBound, OutlineSpec, PlaceAnchor,
    PlaceAxis, Pose, RoomSpec, RuleEnd, ZONE_CLEARANCE, ZONE_THERMAL, ZoneConnect, ZoneLayer, ZoneShape,
    ZoneSpec,
};
pub use moved::{Move, Moves};
pub use netlist::{Net, Netlist, net_name, scope_level};
pub use panel::{PanelBoard, PanelLimits, PanelPlan, PanelRules, PanelTab};
pub use path::{Key, Path, Segment, Sym};
pub use placed::{
    LabelStyle, Placed, SchLabel, SchLayout, SchNear, SchRule, SchSymbolStyle, SchWire, grid_cell,
};
pub use purpose::{Affinity, AffinityEnd, AffinityKind, Purpose, purpose_label, quality};
pub use refdes::Designators;
pub use relation::{Directed, Stretch, TrackRelation, TrackRule};
pub use swap::{SwapGroup, SwapMember};
pub use track::{
    AutoRouteSpec, BundleSpec, ImpedanceSpec, NodePos, SpanMode, TrackLayer, TrackNode, TrackSpanSpec,
    TrackSpec, TuneShape, TuneSide, TuneSpec,
};
pub use value::{Range, Value, ValueKind};
pub use via::{BackdrillSpec, Fill, Tent, ViaKind, ViaSpec};
