//! Propagation: fields related by a closed set of relations ([`Relation`]) are narrowed in both directions
//! until nothing changes ([`Network::propagate`]). Narrowing only shrinks sets, so it ends; a step budget
//! turns a slow loop into a "could not decide" finding instead of a hang. Every narrowing is recorded with
//! its causes, so an empty field comes with the chain of statements that led to it.

mod error;
mod network;
mod relation;

pub use error::ResolveError;
pub use network::{
    CONTRADICTION, Cause, DEFAULT_BUDGET, Event, EventId, INCOMPATIBLE_FIELDS, Network, Outcome, Resolution,
    UNDECIDED,
};
pub use relation::{FieldId, Relation, RelationId};
