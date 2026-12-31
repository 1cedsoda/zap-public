//! What compiling a program gives: the elaborated design with everything recorded beside it, and its reference texts.
//! [`crate::facts`] fills it; everything above this crate reads it.

mod notes;
mod text;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::{Diagnostics, Span};
use zap_model::field::ValueSet;
use zap_model::{Design, Path, Placed, SchLayout};

pub use notes::{Note, Todo, Waiver, WaiverLimit, affinity_terms, purposes_text};
pub use text::{layout_text, netlist_text, placements_text};

/// The result of elaborating a module.
#[derive(Clone, Debug, Default)]
pub struct Elaborated {
    /// Whether the program has a module that can be the root and was elaborated; otherwise it was only checked
    /// and `design` and `nets` are empty.
    pub elaborated: bool,
    /// The instance tree with its objects, connections and narrowed fields.
    pub design: Design,
    /// The nets with at least one pin, in path order of their names.
    pub nets: Arc<Vec<DerivedNet>>,
    /// `nets` in the netlist reference format (spec section 16).
    pub netlist_text: Arc<String>,
    /// Placements by instance path.
    pub placements: BTreeMap<Path, Placed>,
    /// Relations between placements, poses without coordinates and the board outline; the board view solves them.
    pub layout: zap_model::BoardLayout,
    /// The stackups of parts of the board and its bends.
    pub regions: zap_geom::stack::BoardStack,
    /// Schematic symbol placements, wires and labels as stated in the schematic files; what they leave
    /// out is arranged and routed automatically.
    pub schematic: SchLayout,
    /// The meanings of every net with pins, by net name, implied ones included, sorted by name.
    pub meanings: Arc<BTreeMap<Path, Vec<String>>>,
    /// What meanings require of their nets (`requires pull_up`), recorded for the electrical rule checks.
    pub obligations: Vec<Obligation>,
    /// The meanings stated on each pin itself (implied ones included), for the pins that have any.
    pub pin_meanings: Arc<BTreeMap<Path, Vec<String>>>,
    /// The entries of every pin spec whose guard holds, evaluated after propagation, in source order per
    /// instance (spec section 9.2). The electrical rule checks compare them.
    pub specs: Vec<PinSpec>,
    /// What instances are for, in elaboration order.
    pub purposes: Vec<zap_model::Purpose>,
    /// The layout affinities, with their ends resolved to pins; `Affinity::purpose` of the ones a purpose implies points
    /// into `purposes`.
    pub affinities: Vec<zap_model::Affinity>,
    /// Which connections of a part can take each other's place, in elaboration order.
    pub swaps: Vec<zap_model::SwapGroup>,
    /// The dimensions of the board's drawings, in elaboration order; nothing is laid out by them.
    pub dimensions: Vec<zap_model::DimensionSpec>,
    /// `drawing` and `section`.
    pub documents: zap_model::Documents,
    /// `note(..)` statements, in elaboration order.
    pub notes: Vec<Note>,
    /// `todo(..)` statements, in elaboration order.
    pub todos: Vec<Todo>,
    /// `waive` statements with what each suppressed.
    pub waivers: Vec<Waiver>,
    /// Stated bodies: of parts, and of what stands beside the board.
    pub mechanics: zap_geom::mech::Mechanics,
    /// The land patterns that the `package` modules make, by part.
    pub parts: Arc<BTreeMap<Path, zap_geom::board::PartFootprint>>,
    /// The project file that declares each component; one of std or another project has none.
    pub declared_in: BTreeMap<String, String>,
    /// How every part with a drawing of its own is drawn.
    pub symbols: Arc<BTreeMap<Path, zap_geom::schematic::drawing::PartSymbol>>,
    /// The type checker's and elaboration's diagnostics, in canonical order.
    pub diagnostics: Diagnostics,
}

impl Elaborated {
    /// The pins that put a voltage on their net (`spec vout { provide voltage: .. }`): a regulator's
    /// output rather than a supply input, for the schematic's pin sides.
    pub fn voltage_providers(&self) -> BTreeSet<Path> {
        self.specs
            .iter()
            .filter(|s| matches!(&s.kind, SpecKind::Provide { field, .. } if field == "voltage"))
            .map(|s| s.point.clone())
            .collect()
    }

    /// The project file that declares the component `def`; `None` for one of std or another project.
    pub fn declaring_file(&self, def: &str) -> Option<String> {
        self.declared_in.get(def).cloned()
    }
}

/// A net that joins at least one pin: its derived name and its pins, both paths from the root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DerivedNet {
    /// The named net point declared in the outermost scope (the lowest level, spec section 7.3); among equals the first
    /// in path order.
    pub name: Path,
    /// In path order.
    pub pins: Vec<Path>,
    /// Every leaf net joined, in path order.
    pub members: Vec<Path>,
}

/// What one entry of a spec states.
#[derive(Clone, Debug, PartialEq)]
pub enum SpecKind {
    /// `require f: v`: what the pin tolerates; for `current`, what it draws. `abs_max` marks an absolute
    /// maximum rating.
    Require {
        field: String,
        set: ValueSet,
        abs_max: bool,
    },
    /// `provide f: v`: what the pin puts on its net; for `current`, what it can deliver.
    Provide { field: String, set: ValueSet },
    /// `unavailable "reason"`: the pin must not be connected.
    Unavailable { reason: String },
}

/// One entry of an active pin spec, evaluated after propagation.
#[derive(Clone, Debug, PartialEq)]
pub struct PinSpec {
    /// The leaf net the spec is stated on: a pin, or a net or port of a block.
    pub point: Path,
    /// The instance whose body states the spec.
    pub scope: Path,
    /// The clause entry, or the `unavailable` statement.
    pub span: Span,
    /// The `when` condition of the spec as written, when it has one (it held).
    pub guard: Option<String>,
    pub kind: SpecKind,
}

impl PinSpec {
    /// Whether it says something about the voltage at the point, be it that nothing may be there.
    pub fn is_about_voltage(&self) -> bool {
        match &self.kind {
            SpecKind::Provide { field, .. } | SpecKind::Require { field, .. } => field == "voltage",
            SpecKind::Unavailable { .. } => true,
        }
    }
}
/// An obligation a meaning puts on a net (`meaning OpenDrain: Digital { requires pull_up }`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Obligation {
    /// The net, by its derived name.
    pub net: Path,
    /// The meaning that requires it (`OpenDrain`).
    pub meaning: String,
    /// The requirement (`pull_up`).
    pub requirement: String,
    /// The statement that gives the net the meaning.
    pub span: Span,
}
