//! Layer roles, stackups and the binding of roles to physical layers (`docs/07-layout.typ`, "Layers
//! are bound, not global").
//!
//! A component's geometry names [`Role`]s, never physical layers. A [`Stackup`] says which physical layers
//! a board has; a [`Binding`] maps roles to them for parts on one [`Side`], with `Near`/`Far` swapped and
//! geometry mirrored on the bottom. Layer parameters with requirements ([`LayerParam`]) resolve to concrete
//! layers through [`resolve_params`]. Everything a design gets wrong is a `layers.*` diagnostic, never an
//! error value.

mod binding;
pub mod fab;
mod foreign;
mod param;
mod role;
mod stackup;

pub use binding::{Binding, Bound, RoleRequest, Target};
pub use fab::FabProfile;
pub use foreign::{ForeignName, TABLE, TableRole, TableRow, foreign_name, table_row};
pub use param::{LayerParam, ParamResolution, Requirement, resolve_params};
pub use role::{BoardRole, Rel, Role, Side, SideKind};
pub use stackup::{CopperUse, CopperWeight, LayerKind, PhysicalLayer, Stackup};

/// The diagnostic codes of this crate. Renaming one is a breaking change.
pub mod codes {
    use zap_base::diag::Code;

    /// A required role that the stackup cannot supply.
    pub const MISSING_ROLE: Code = Code("layers.missing_role");
    /// An optional role or layer parameter that could not be bound; its geometry is dropped.
    pub const OPTIONAL_DROPPED: Code = Code("layers.optional_dropped");
    /// Layer parameters whose requirements no layers of the stackup satisfy.
    pub const UNSATISFIABLE: Code = Code("layers.unsatisfiable");
    /// An explicit binding to a layer name the stackup does not have.
    pub const UNKNOWN_LAYER: Code = Code("layers.unknown_layer");
    /// A copper role bound to a layer that is not copper.
    pub const WRONG_KIND: Code = Code("layers.wrong_kind");
    /// A requirement that refers to a layer parameter that does not exist.
    pub const UNKNOWN_PARAM: Code = Code("layers.unknown_param");
    pub const DUPLICATE_LAYER: Code = Code("layers.duplicate_layer");
    pub const INVALID_THICKNESS: Code = Code("layers.invalid_thickness");
}
