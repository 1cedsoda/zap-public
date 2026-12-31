//! STEP export of the populated board (`docs/08-bodies.typ` stage 2's export, `docs/13-interop.typ`): the
//! board slab and the part bodies as exact B-rep solids in an ISO 10303-21 file (AP214 or AP242), one product per
//! distinct part body placed by reference designator, coloured per material, in millimeters. Imported models are
//! written as the planar faces of their tessellation. Pure: the caller writes the returned text.
//!
//! ```text
//! export(&StepInput { name, design, board, footprints, designators, fold }, &Options::default()) -> Step
//!   Step.text          the .step file
//!   Step.diagnostics   step.hole_skipped, step.solid_skipped, step.model_skipped, step.no_slab, step.not_folded
//! ```
//!
//! The pieces are public for other writers and tests: [`brep::extrude`] builds an exact solid from an
//! integer profile, [`Assembly`] is the product structure and [`write`] its text.

pub mod board;
pub mod brep;
mod mesh;
mod slab;
mod write;

#[cfg(test)]
mod tests;

pub use board::{StepInput, assembly};
pub use write::{Assembly, Body, Color, Occurrence, Options, Pose, Product, Schema, write};

use zap_base::diag::Diagnostic;

/// The diagnostic codes of this crate. Renaming one is a breaking change.
pub mod codes {
    use zap_base::diag::Code;

    /// A drill closer to the polygon of another one than its chords are to its circle: the slab is written without it.
    pub const HOLE_SKIPPED: Code = Code("step.hole_skipped");
    /// A body solid without volume (a flat box, a degenerate profile); it is left out.
    pub const SOLID_SKIPPED: Code = Code("step.solid_skipped");
    /// An imported model has no face with an area; it is left out.
    pub const MODEL_SKIPPED: Code = Code("step.model_skipped");
    /// The board has no outline with an area or no thickness, so the file has no board slab.
    pub const NO_SLAB: Code = Code("step.no_slab");
    /// The geometry of the bends has no folded board; it is written flat.
    pub const NOT_FOLDED: Code = Code("step.not_folded");
}

/// A written STEP file and what the export left out.
#[derive(Clone, Debug)]
pub struct Step {
    pub text: String,
    pub diagnostics: Vec<Diagnostic>,
}

/// The STEP file of the populated board in `input`.
pub fn export(input: &StepInput<'_>, options: &Options) -> Step {
    let (assembly, diagnostics) = assembly(input);
    Step {
        text: write(&assembly, options),
        diagnostics,
    }
}
