//! Fields: the value sets a field may take, the *must* layer that narrows by intersection, the *prefer*
//! layer as a score over the hard set, and the *origin* of every bound (`docs/04-fields.typ`, "Requirements
//! carry intent"; `docs/02-core.typ`, "Fields form one lattice").
//!
//! A contradiction is data ([`Conflict`]), never an error: [`FieldError`] is reserved for misuse such as
//! intersecting a voltage with a current, which the type checker rules out before a design gets here.
//!
//! The *prefer* layer ([`Prefer`], [`Score`], [`Field::effective_prefer`]) is the input of part selection,
//! which has no caller yet; the clipped-preference lint ([`EffectivePrefer::clipped`]) is not emitted yet.

mod cell;
mod error;
mod origin;
mod prefer;
mod set;

pub use cell::{
    Bound, Conflict, EffectivePrefer, FIELD_CONFLICT, FIELD_REPLACED_TWICE, Field, Narrowing,
    PreferStatement, ReplaceKind, Replacement, ReplacementConflict, set_value,
};
pub use error::FieldError;
pub use origin::{Origin, OriginKind};
pub use prefer::{Prefer, Score, Shape};
pub use set::{Atom, AtomSet, BoolSet, QuantitySet, SetKind, ValueSet, fmt_dim};
