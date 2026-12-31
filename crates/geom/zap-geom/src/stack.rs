//! The stackup model of a board (`docs/21-pro.typ`, "Stackup variety"; `docs/07-layout.typ`, "Layer
//! names and stackup ownership"). Pure data and checks; nothing here knows the language.
//!
//! - A [`LayerStack`] is a [`crate::layers::Stackup`] plus what drilling and signal integrity need to know:
//!   the kind and [`Material`] of every dielectric sheet, and the [`Lamination`], the order the sheets are
//!   pressed in. [`LayerStack::legal_spans`] derives from it which vias can exist at all.
//! - A [`ViaStyle`] says how one via is made; [`Backdrill`] removes the unused end of its barrel.
//! - A [`StackFab`] holds the limits of one fab's HDI or flex process, each value with its [`Source`] or
//!   marked unverified.
//! - A [`BoardStack`] is a board of regions with their own stackups, joined by layer maps and folded along
//!   [`Bend`]s; [`BoardStack::fold`] gives the frames of its parts in space.
//! - The `check_*` functions return findings (`zap_base::diag::Diagnostic`) with the name of the object as
//!   path and no span; the caller knows the statements.
//!
//! *Positions.* A copper layer is named here by its position among the copper layers from the top, 0-based
//! (`L1` is 0). A [`Span`] is a pair of positions. [`LayerStack::stackup_span`] converts to the layer indices
//! `crate::board` uses.

mod check;
mod fab;
mod fold;
mod lamination;
mod layers;
pub mod library;
mod material;
mod region;
mod via;

pub use check::{PlacedVia, check_coverlay, check_stack, check_via, check_vias};
pub use fab::{
    BackdrillLimits, BendRatios, CoverlayLimits, DrillLimits, EUROCIRCUITS_HDI_POOL, FlexLimits, JLCPCB_FLEX,
    JLCPCB_HDI, Limit, MULTICB_RIGID_FLEX, MicroLimits, OSHPARK_FLEX, PROFILES, StackFab, StiffenerOption,
    Thicknesses, Window, profile,
};
pub use fold::{BendArc, Curl, Facet, FoldState, Folded, Frame, Piece, Point3};
pub use lamination::{Lamination, LegalSpan, MICRO_MAX_DEPTH, MicroChain, Span};
pub use layers::{LayerStack, Sheet, SheetKind, StackBuilder, StackKind};
pub use material::{Material, MaterialPoint, Source};
pub use region::{Bend, BendUse, BoardStack, Named, Region, Stiffener, StiffenerMaterial};
pub use via::{Backdrill, Fill, Tent, ViaKind, ViaStyle};

/// Geometry of regions, bends and openings is flattened and compared within this distance.
pub const TOLERANCE: zap_base::num::Nm = zap_base::num::Nm(1_000);

/// The diagnostic codes of this module. Renaming one is a breaking change.
pub mod codes {
    use zap_base::diag::Code;

    /// Sheets and presses that do not describe a board that can be laminated.
    pub const LAMINATION: Code = Code("stack.lamination");
    /// A region's layer map that names layers that do not exist, twice, or out of order.
    pub const LAYER_MAP: Code = Code("stack.layer_map");
    /// A flex region that continues layers the neighbouring region does not carry on a flexible core.
    pub const FLEX_CORE: Code = Code("stack.flex_core");
    /// A stackup outside what the fab makes.
    pub const FAB_STACKUP: Code = Code("fab.stackup");
    pub const FAB_STIFFENER: Code = Code("fab.stiffener");
    /// Coverlay openings too close to each other or to copper they must not expose.
    pub const FAB_COVERLAY: Code = Code("fab.coverlay");
    /// The stated kind contradicts the span.
    pub const VIA_KIND: Code = Code("via.kind");
    /// No step of the lamination, or no process of the fab, makes this span.
    pub const VIA_SPAN: Code = Code("via.span");
    pub const VIA_DRILL: Code = Code("via.drill");
    pub const VIA_RING: Code = Code("via.ring");
    /// Too deep for its drill.
    pub const VIA_ASPECT: Code = Code("via.aspect");
    /// A via in a pad that is not filled and capped, or that the fab cannot fill.
    pub const VIA_IN_PAD: Code = Code("via.in_pad");
    pub const VIA_BACKDRILL: Code = Code("via.backdrill");
    /// Vias on top of each other where the lower one is open or the fab does not stack.
    pub const VIA_STACKING: Code = Code("via.stacking");
    /// Two holes too close to each other.
    pub const VIA_SPACING: Code = Code("via.spacing");
    /// Copper or a via on a layer its region does not have.
    pub const LAYER_REGION: Code = Code("layer.region");
    pub const REGION_OVERLAP: Code = Code("layout.region_overlap");
    pub const BEND_RADIUS: Code = Code("bend.radius");
    /// A bend that is not across one flex region.
    pub const BEND_REGION: Code = Code("bend.region");
    /// Bends that close a loop, so that no flat board folds that way.
    pub const BEND_CYCLE: Code = Code("bend.cycle");
    /// A via, pad or stiffener in or too close to a bend.
    pub const BEND_KEEPOUT: Code = Code("bend.keepout");
}

#[cfg(test)]
mod tests;
