//! Footprints and their bodies as data (`docs/07-layout.typ` "Parametric footprints", `docs/08-bodies.typ` stage 1b):
//! pads with their padstack, courtyard, silkscreen, fab outline and a 3D body. Geometry is integer nanometers in the
//! footprint's own frame and refers to layer roles only (`Near`, `Mask.near`, `AllCopper`, ..), so a footprint works on
//! either side of any stackup.
//!
//! The land patterns are `package` modules written in Zap, which `zap_lang::packages` reads into a [`Footprint`]
//! under the project's [`Options`]; a file of the project (`footprints/<name>.kicad_mod`) gives one by name.
//!
//! ```text
//! placeholder placeholder(pins)                                the stand-in of a part without a land pattern
//! pins        assign(&footprint, &pins) -> Assignment          by pin name or in path order
//! pinout      PinMap::parse("vin=1 gnd=2"), assign_mapped(..)  by the part's own pin-to-pad map
//! shapes      pad_copper(..), polygon(..), solids(..)          from the values of the geometry kernel
//! anchors     footprint.anchor("pad[1]" | "courtyard.ne" | "body.center")
//! ```

mod assign;
pub mod geom;
mod model;
mod options;
mod pinmap;
mod placeholder;
mod shape;

pub use assign::{Assignment, assign, pin_name};
pub use geom::{Bounds, um};
pub use model::{
    Area, Axis, Body3d, BodyPart, Drill, Footprint, Line, Material, Pad, PadKind, PadShape, PinOrder, Solid,
};
pub use options::{Density, Options};
pub use pinmap::{MappedAssignment, PinMap, assign_mapped, relative};
pub use placeholder::placeholder;
pub(crate) use shape::standing;
pub use shape::{PadCopper, pad_copper, polygon, solids};

/// The diagnostic codes of this crate. Renaming one is a breaking change.
pub mod codes {
    use zap_base::diag::Code;

    /// A package that names a footprint the project does not have or that cannot be read.
    pub const UNKNOWN_PACKAGE: Code = Code("footprint.unknown_package");
    /// A part to manufacture that has no package yet.
    pub const UNSPECIFIED: Code = Code("footprint.unspecified");
    /// A pin-to-pad map (`pads` of a part) that is malformed or does not fit the footprint or the pins.
    pub const PIN_MAP: Code = Code("footprint.pin_map");
}
