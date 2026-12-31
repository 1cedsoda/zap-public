//! Design rule check (`docs/09-verification.typ`, "Design rules"): the finished board — placed pads,
//! routed tracks, poured zones and vias — against what the fab target can make (`zap_geom::layers::fab`).
//!
//! The rules are written in Zap (`std::layout::drc` and beside it) and ask for measures ([`measure`]): those take the
//! board apart ([`elements`]: copper with net and layers, holes, solder mask openings, silkscreen, courtyards) and
//! answer with exact integer geometry (`zap_geom::poly`): pairs are found through a grid over the bounding boxes, so a
//! large board compares only neighbours. Each finding is a [`Violation`] with the rule's code, a box in board
//! coordinates, the layer, the parts and the nets involved; [`Drc::diagnostics`] turns them into `drc.*` diagnostics
//! (by instance path, so `waive` and `[lints]` apply as to any finding), [`Drc::marks`] says where to draw them.
//!
//! The measures are pure and deterministic: the same board gives the same places in the same order.

mod apart;
mod assembly;
pub use assembly::part_boxes;
pub mod bodies;
mod current;
mod edge;
pub mod elements;
mod facing;
mod index;
pub mod measure;
pub mod moving;
mod signal;
mod slits;
mod stack;
pub mod work;

use std::collections::BTreeSet;

use zap_base::diag::{Arg, Code, Diagnostic, Fix, Severity, Span, Value};
use zap_base::num::Nm;
use zap_geom::board::{Board, Footprints};
use zap_geom::poly::Rect;
use zap_geom::stack::FoldState;
use zap_model::{BoardLayout, Design, Path};

#[cfg(test)]
mod tests;

/// The diagnostic codes of this crate. Renaming one is a breaking change.
pub mod codes {
    use zap_base::diag::Code;

    /// Copper of different nets closer than the target's clearance.
    pub const CLEARANCE: Code = Code("drc.clearance");
    /// Copper of different nets that overlaps.
    pub const SHORT: Code = Code("drc.short");
    /// A track, or a strip of an area, narrower than the target's minimum width.
    pub const TRACK_WIDTH: Code = Code("drc.track_width");
    /// A hole smaller than the target drills.
    pub const DRILL: Code = Code("drc.drill");
    /// A plated pad or via whose copper ring around the hole is too thin.
    pub const ANNULAR_RING: Code = Code("drc.annular_ring");
    /// A via that is no via: its drill not smaller than its pad, or fewer than two copper layers.
    pub const VIA: Code = Code("drc.via");
    /// Two holes closer than the target drills them.
    pub const HOLE_TO_HOLE: Code = Code("drc.hole_to_hole");
    /// Copper of a zone closer to the holes without copper of a part than the zone states (warning).
    pub const HOLE_CLEARANCE: Code = Code("drc.hole_clearance");
    /// Copper closer to the board outline than the target allows.
    pub const EDGE_CLEARANCE: Code = Code("drc.edge_clearance");
    /// A part, or copper of a statement, that lies outside the board outline or reaches over it.
    pub const OUTSIDE: Code = Code("drc.outside");
    /// A strip of solder mask between two openings, or within one, narrower than the target keeps (warning).
    pub const MASK_SLIVER: Code = Code("drc.mask_sliver");
    /// A gap within copper of one net that the target does not etch (warning).
    pub const COPPER_GAP: Code = Code("drc.copper_gap");
    /// A gap in silkscreen that the ink closes (warning).
    pub const SILK_GAP: Code = Code("drc.silk_gap");
    /// Silkscreen narrower than the target prints (warning).
    pub const SILK_WIDTH: Code = Code("drc.silk_width");
    /// Silkscreen on or too near a solder mask opening; the fab clips it (warning).
    pub const SILK_OVER_PAD: Code = Code("drc.silk_over_pad");
    /// Courtyards of two parts on the same side overlap.
    pub const COURTYARD_OVERLAP: Code = Code("drc.courtyard_overlap");
    /// A net whose pins the copper does not join (warning: the ratsnest still shows it).
    pub const UNROUTED: Code = Code("drc.unrouted");
    /// A track end or a via that connects to nothing of its net (warning).
    pub const DANGLING: Code = Code("drc.dangling");
    /// A width, clearance or spacing a layout statement states below the target's minimum.
    pub const BELOW_TARGET: Code = Code("drc.below_target");

    /// Leads or balls closer together than the assembler places them.
    pub const ASSEMBLY_PITCH: Code = Code("assembly.pitch");
    /// A part smaller than the assembler's machines take.
    pub const ASSEMBLY_CHIP: Code = Code("assembly.chip");
    /// Parts on more sides than the service assembles, or on another one than its stage says.
    pub const ASSEMBLY_SIDES: Code = Code("assembly.sides");
    /// A board that the service does not take: its size, thickness, layers or number.
    pub const ASSEMBLY_BOARD: Code = Code("assembly.board");
    /// Fewer fiducials on a side than the service asks for.
    pub const ASSEMBLY_FIDUCIALS: Code = Code("assembly.fiducials");
    /// Two parts closer than the assembler recommends (warning).
    pub const ASSEMBLY_SPACING: Code = Code("assembly.spacing");
    /// A part close to the edge of the board (warning).
    pub const ASSEMBLY_EDGE: Code = Code("assembly.edge");
    /// A part or copper close to where the board is broken out of its panel (warning).
    pub const ASSEMBLY_BREAK_LINE: Code = Code("assembly.break_line");
    /// Lands so small that paste stays in the stencil (warning).
    pub const ASSEMBLY_STENCIL: Code = Code("assembly.stencil");
    /// Unlike copper at the two lands of a small part (warning).
    pub const ASSEMBLY_TOMBSTONE: Code = Code("assembly.tombstone");
    /// A plated hole for a lead in the middle of a plane, without a thermal relief (warning).
    pub const ASSEMBLY_THERMAL: Code = Code("assembly.thermal");
    /// An open via that takes solder from a land (warning).
    pub const ASSEMBLY_VIA_IN_PAD: Code = Code("assembly.via_in_pad");

    /// Nets whose voltage nobody states, where nothing on the board can hurt somebody.
    pub const SPACING_UNJUDGED: Code = Code("spacing.unjudged");
    /// The tables the distances between voltages were taken from.
    pub const SPACING_SOURCE: Code = Code("spacing.source");

    /// What only whoever orders the board has to know: they are [`super::Drc::notes`] and no violations.
    pub const NOTES: [Code; 2] = [SPACING_UNJUDGED, SPACING_SOURCE];

    /// Every code, for `[lints]` and the documentation.
    pub const ALL: [Code; 31] = [
        CLEARANCE,
        SHORT,
        TRACK_WIDTH,
        DRILL,
        ANNULAR_RING,
        VIA,
        HOLE_TO_HOLE,
        HOLE_CLEARANCE,
        EDGE_CLEARANCE,
        OUTSIDE,
        MASK_SLIVER,
        COPPER_GAP,
        SILK_GAP,
        SILK_WIDTH,
        SILK_OVER_PAD,
        COURTYARD_OVERLAP,
        UNROUTED,
        DANGLING,
        BELOW_TARGET,
        ASSEMBLY_PITCH,
        ASSEMBLY_CHIP,
        ASSEMBLY_SIDES,
        ASSEMBLY_BOARD,
        ASSEMBLY_FIDUCIALS,
        ASSEMBLY_SPACING,
        ASSEMBLY_EDGE,
        ASSEMBLY_BREAK_LINE,
        ASSEMBLY_STENCIL,
        ASSEMBLY_TOMBSTONE,
        ASSEMBLY_THERMAL,
        ASSEMBLY_VIA_IN_PAD,
    ];
}

/// One rule violation.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Violation {
    pub code: Code,
    pub severity: Severity,
    pub message: String,
    /// Where on the board, in board coordinates; `None` for a finding about a statement.
    pub at: Option<Rect>,
    /// The copper layer's name, for findings on one layer.
    pub layer: Option<String>,
    /// The parts involved, in path order.
    pub paths: Vec<Path>,
    /// The nets involved, in name order.
    pub nets: Vec<String>,
    /// The statement a finding about one is at; detached for board geometry.
    pub span: Span,
    /// Other statements involved, and what they are.
    pub labels: Vec<(Span, String)>,
    pub hint: Option<String>,
    pub fix: Option<Fix>,
    /// The gap there is, where two things come too close.
    pub gap: Option<Nm>,
}

/// The bodies in each other's way in one fold state, for a view that shows that state: the paths of two things, or of
/// one that is in the way of the board.
pub fn colliding(
    design: &Design,
    board: &Board,
    layout: &BoardLayout,
    footprints: &Footprints,
    state: &FoldState,
) -> BTreeSet<(Path, Option<Path>)> {
    let e = elements::collect(design, board, footprints);
    bodies::colliding(design, board, layout, footprints, (&e, state))
}

/// What the rules found on a board.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drc {
    /// The fab target checked against.
    pub target: String,
    /// In order of rule, then location.
    pub violations: Vec<Violation>,
    /// The findings with one of [`codes::NOTES`], which `zap ready` alone tells.
    pub notes: Vec<Violation>,
}

impl Drc {
    /// The violations as diagnostics: at the instance path of the first part involved, with the location
    /// in millimeters in the message and as arguments (`x`, `y`, `width`, `height` in mm, `layer`, `nets`).
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        self.violations.iter().map(Violation::diagnostic).collect()
    }

    /// Where the findings with a place on the board are, for drawing them
    /// (`zap_scene::board::mark`).
    pub fn marks(&self) -> impl Iterator<Item = (Rect, Severity)> + '_ {
        self.violations
            .iter()
            .filter_map(|v| v.at.map(|at| (at, v.severity)))
    }

    pub fn errors(&self) -> usize {
        self.violations
            .iter()
            .filter(|v| v.severity == Severity::Error)
            .count()
    }
}

impl Violation {
    pub fn diagnostic(&self) -> Diagnostic {
        let mut message = self.message.clone();
        if let Some(at) = &self.at {
            message.push_str(&format!(", {}", describe(at)));
            if let Some(layer) = &self.layer {
                message.push_str(&format!(" on {layer}"));
            }
        }
        let mut d = Diagnostic::new(self.severity, self.code, self.span, message);
        if let Some(path) = self.paths.first() {
            d = d.with_path(path.to_string());
        }
        if let Some(at) = &self.at {
            d = d
                .with_arg("x", Value::float(to_mm(at.min.x)))
                .with_arg("y", Value::float(to_mm(at.min.y)))
                .with_arg("width", Value::float(to_mm(Nm(at.max.x.0 - at.min.x.0))))
                .with_arg("height", Value::float(to_mm(Nm(at.max.y.0 - at.min.y.0))));
        }
        if let Some(layer) = &self.layer {
            d = d.with_arg("layer", Value::text(layer.clone()));
        }
        if !self.nets.is_empty() {
            d = d.with_arg(
                "nets",
                Value::record(
                    self.nets
                        .iter()
                        .enumerate()
                        .map(|(i, n)| Arg::new(i.to_string(), Value::text(n.clone()))),
                ),
            );
        }
        if let Some(gap) = self.gap {
            d = d.with_arg("gap", Value::float(to_mm(gap)));
        }
        for (span, text) in &self.labels {
            d = d.with_label(*span, text.clone());
        }
        d.fixes.extend(self.fix.clone());
        if let Some(hint) = &self.hint {
            d = d.with_hint(hint.clone());
        }
        for path in self.paths.iter().skip(1) {
            d = d.with_hint(format!("also involves `{path}`"));
        }
        d
    }
}

#[allow(clippy::cast_precision_loss)]
fn to_mm(n: Nm) -> f64 {
    n.0 as f64 / 1e6
}

/// A length in millimeters, trailing zeros dropped (`0.127mm`).
pub fn mm(n: Nm) -> String {
    let sign = if n.0 < 0 { "-" } else { "" };
    let abs = n.0.unsigned_abs();
    let (whole, frac) = (abs / 1_000_000, abs % 1_000_000);
    let frac = format!("{frac:06}");
    let frac = frac.trim_end_matches('0');
    if frac.is_empty() {
        format!("{sign}{whole}mm")
    } else {
        format!("{sign}{whole}.{frac}mm")
    }
}

fn coord(n: Nm) -> String {
    mm(n).trim_end_matches("mm").to_owned()
}

/// `at (x, y) mm`, or `within (x0, y0)..(x1, y1) mm` for a box with an area.
fn describe(r: &Rect) -> String {
    if r.min == r.max {
        format!("at ({}, {}) mm", coord(r.min.x), coord(r.min.y))
    } else {
        format!(
            "within ({}, {})..({}, {}) mm",
            coord(r.min.x),
            coord(r.min.y),
            coord(r.max.x),
            coord(r.max.y)
        )
    }
}
