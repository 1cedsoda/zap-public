//! Geometry solver: constraint systems over sketches, least change, diagnosis.
//!
//! [`solve`] turns a [`Sketch`] and its constraints into a numeric system: the unknowns are the parameters
//! of every entity that is not `fixed`, each constraint contributes residuals (equations, and inequalities
//! `g <= 0` handled as `max(0, g)`), with exact derivatives by forward-mode differentiation. The system is
//! split into independent connected subsystems, and each is solved by Levenberg-Marquardt with a weak pull
//! toward the start values, starting from the previous solution (the lock file), so geometry that nothing
//! forces to move stays where it is, to the nanometer.
//!
//! Stored geometry is whole nanometers and microdegrees. A row counts as met at the start values when it
//! is met within what that rounding can move it, so solving a stored solution again moves nothing, and
//! fixed geometry copied from a solution does not conflict; geometry that does move is driven to a
//! tolerance well below the rounding.
//!
//! Determinism: unknowns, rows and subsystems are ordered by sketch order and constraint order, the linear
//! algebra is our own (no SIMD dispatch, no fused multiply-add), and elementary functions go through
//! `zap_base::num::math`; results are rounded back to integer nanometers and microdegrees with `zap_base::num::round`.
//!
//! Diagnosis, as `solve.*` diagnostics: contradictory constraints (a conflicting subset shrunk by a
//! deletion filter, minimal unless the filter's budget [`SolveOptions::max_conflict_tests`] ran out, which
//! the diagnostic then says), redundant equations (rank deficiency), the degrees of freedom
//! left per entity, non-convergence within the budget, and constraints the solver cannot express.

mod ad;
mod engine;
mod linalg;
mod model;
mod rows;
mod sym;

use std::collections::BTreeMap;

use crate::sketch::{Entity, Sketch};
use zap_base::diag::Diagnostics;
use zap_base::num::{Angle, Decimal, Nm};

pub use engine::solve;

/// The diagnostic codes of this crate. Renaming one is a breaking change.
pub mod codes {
    use zap_base::diag::Code;

    /// Constraints that cannot all hold; the diagnostic names a minimal set of them.
    pub const CONFLICT: Code = Code("solve.conflict");
    /// The iteration budget ran out before the constraints were met.
    pub const NO_CONVERGENCE: Code = Code("solve.no_convergence");
    /// An entity keeps degrees of freedom (information).
    pub const UNDER_CONSTRAINED: Code = Code("solve.under_constrained");
    /// An equation that the others already imply.
    pub const REDUNDANT: Code = Code("solve.redundant");
    /// A subsystem too large for the redundancy analysis, which was skipped (information).
    pub const REDUNDANCY_SKIPPED: Code = Code("solve.redundancy_skipped");
    /// A constraint the solver cannot express for these operands; it is left out.
    pub const UNSUPPORTED: Code = Code("solve.unsupported");
    /// A `param` target without a value of the right kind in [`SolveOptions::params`](crate::solve::SolveOptions).
    pub const UNKNOWN_PARAM: Code = Code("solve.unknown_param");
    /// A solved entity is malformed (negative radius, zero size) or does not fit 64-bit coordinates.
    pub const INVALID_RESULT: Code = Code("solve.invalid_result");
}

/// Solved entity values by name; what the lock file stores and the next solve starts from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Solution {
    /// By the entity's name in the sketch.
    pub entities: BTreeMap<String, Entity>,
}

impl Solution {
    pub fn new() -> Solution {
        Solution::default()
    }

    /// The sketch's own values, as a starting point when there is no previous solution.
    pub fn from_sketch(sketch: &Sketch) -> Solution {
        Solution {
            entities: sketch
                .entities()
                .iter()
                .map(|e| (e.name.clone(), e.entity.clone()))
                .collect(),
        }
    }

    pub fn get(&self, name: &str) -> Option<&Entity> {
        self.entities.get(name)
    }
}

/// The value of a dimension: what a [`Target::Param`](crate::sketch::Target) refers to, and what a driven
/// dimension measures, so a measured value can be fed back as a parameter as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DimValue {
    Length(Nm),
    Angle(Angle),
    /// A measured ratio is rounded to nine decimal places.
    Ratio(Decimal),
}

/// A parameter value; the same type as a measured one.
pub type ParamValue = DimValue;
/// A measured value; the same type as a parameter.
pub type Measured = DimValue;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SolveOptions {
    /// Levenberg-Marquardt iterations per subsystem.
    pub max_iterations: u32,
    /// Re-solves spent on shrinking a conflicting set to a minimal one, per conflict.
    pub max_conflict_tests: u32,
    /// Parameter values by the name a `Target::Param` uses (the parameter's own name, not a path).
    pub params: BTreeMap<String, ParamValue>,
    /// Report entities that keep degrees of freedom as `solve.under_constrained` information.
    pub report_dof: bool,
    /// Soft objectives, ranked below every constraint; see [`Soft`].
    pub soft: Vec<Soft>,
}

impl Default for SolveOptions {
    fn default() -> SolveOptions {
        SolveOptions {
            max_iterations: 100,
            max_conflict_tests: 24,
            params: BTreeMap::new(),
            report_dof: true,
            soft: Vec::new(),
        }
    }
}

/// A soft objective: a constraint over the sketch that is wanted, not required. Its rows enter the solve
/// with `weight` as extra least-squares residuals only after a subsystem meets all of its constraints;
/// the result is kept only if the constraints still hold, so a soft objective never causes a conflict or
/// moves geometry against a constraint. Driving `Dist { value: AtMost(0) }` pulls two points together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Soft {
    pub kind: crate::sketch::ConstraintKind,
    /// Relative weight among the soft objectives.
    pub weight: u32,
}

/// How a subsystem ended. Only `Solved` subsystems move; the others keep their start values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Status {
    Solved,
    Conflict,
    NoConvergence,
}

/// One independent part of the system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subsystem {
    /// Entities with unknowns in this subsystem, in sketch order.
    pub entities: Vec<String>,
    /// Indices into `Sketch::constraints()`, in order.
    pub constraints: Vec<usize>,
    pub status: Status,
    pub iterations: u32,
    /// Degrees of freedom left after solving (`0` unless solved).
    pub dof: u32,
}

/// Degrees of freedom of one entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityDof {
    pub name: String,
    /// The entity's own freedoms (`Entity::dof`).
    pub total: u32,
    /// Freedoms the constraints leave; `None` where a subsystem failed and nothing is known.
    pub remaining: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrivenValue {
    /// Index into `Sketch::constraints()`.
    pub constraint: usize,
    pub value: Measured,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SolveResult {
    /// Every entity of the sketch, solved where its subsystem converged, at its start value otherwise.
    pub solution: Solution,
    pub subsystems: Vec<Subsystem>,
    /// Every entity, in sketch order.
    pub dof: Vec<EntityDof>,
    pub driven: Vec<DrivenValue>,
    pub diagnostics: Diagnostics,
}

impl SolveResult {
    /// Whether every subsystem converged.
    pub fn is_solved(&self) -> bool {
        self.subsystems.iter().all(|s| s.status == Status::Solved)
    }

    pub fn entity(&self, name: &str) -> Option<&Entity> {
        self.solution.get(name)
    }
}
