//! Whether the board of a build can be handed to a fabricator.

use zap_base::diag::{Code, Diagnostic, Severity};
use zap_geom::board::codes::ROUTE_UNROUTED;
use zap_io::gerber::{Assembler, StageParts};
use zap_lang::facts::codes::LAYOUT_KEEPOUT;
use zap_model::Path;
use zap_rules::drc::codes::UNROUTED;

use crate::{Build, Checks};

/// What says that a net is not connected: a warning as long as somebody works on the board, and a board that does not work
/// once it is made.
const OPEN: [Code; 2] = [UNROUTED, ROUTE_UNROUTED];

/// The areas of the codes that are about the board as it is made: its parts, copper, layers and holes, and what the lock says
/// of them. What the circuit is worth (`erc`) or how the source reads is not among them.
const MADE: [&str; 18] = [
    "bend",
    "board",
    "drc",
    "fab",
    "footprint",
    "layer",
    "layout",
    "lock",
    "mech",
    "package",
    "pdn",
    "pin",
    "route",
    "select",
    "si",
    "stackup",
    "supply",
    "via",
];

/// Whether a finding of `code` is about what is manufactured.
pub fn is_about_the_board(code: &str) -> bool {
    code.split_once('.').is_some_and(|(area, _)| MADE.contains(&area))
}
/// Whether `d` is an error of the source that leaves the board complete: it can be laid out and made as it is stated, and
/// only whoever makes it can say whether it should be.
pub fn is_makeable(d: &Diagnostic) -> bool {
    d.code == LAYOUT_KEEPOUT
}

/// Whether `d` says that a net is not connected.
pub fn is_open_net(d: &Diagnostic) -> bool {
    OPEN.contains(&d.code)
}

impl Build {
    /// Whether errors of the design leave no board to make, with or without the [`Build::blockers`].
    pub fn is_unmakeable(&self) -> bool {
        let mut found = self.analysis(Checks::Footprints).diagnostics.iter();
        !self.elaborated().elaborated || found.any(|d| d.is_error() && !is_makeable(d))
    }

    /// The warnings about what is manufactured. They do not keep it from being made, and whoever orders it should know them:
    /// copper that floats, a pad no pin names, wires pinned for another design. Without the [`Build::blockers`].
    pub fn cautions(&self) -> Vec<Diagnostic> {
        let found = self.analysis(Checks::All).diagnostics.iter();
        found
            .filter(|d| d.severity == Severity::Warning && !is_open_net(d))
            .filter(|d| is_about_the_board(d.code.as_str()))
            .cloned()
            .collect()
    }
    /// What keeps the board from being made, as errors: those of `zap check` (electrical rules, design rules, the lock) and
    /// the nets that are not connected, and the parts without an order number for the stage that needs one. A waived finding
    /// is none. Lays the board out and checks it.
    pub fn blockers(&self) -> Vec<Diagnostic> {
        // The rules look at the copper that is there, the router says what it could not do: of a net that is not connected
        // both speak, and a waiver names the finding of the rules.
        let ruled = self.drc().is_some();
        let found = self.analysis(Checks::All).diagnostics.iter();
        let found = found
            .filter(|d| d.is_error() || is_open_net(d) && !(ruled && d.code == ROUTE_UNROUTED))
            .map(|d| Diagnostic {
                severity: Severity::Error,
                ..d.clone()
            });
        found.chain(self.without_number(false)).collect()
    }

    /// `fab.not_assembled`: the parts that an assembler has to order and that have no number to order them by. A stage by hand
    /// needs none. `for_jlcpcb` also asks where no stage says who assembles: then JLCPCB does.
    pub fn without_number(&self, for_jlcpcb: bool) -> Vec<Diagnostic> {
        let mut stages = self.stage_parts();
        let lines = self.purchase(&Default::default());
        if stages.is_empty() && for_jlcpcb {
            let paths = lines.iter().flat_map(|l| &l.references);
            stages.push(StageParts {
                by: Assembler::Jlcpcb,
                by_hand: false,
                parts: paths.filter_map(|r| Path::parse(r)).collect(),
            });
        }
        zap_io::gerber::without_number(
            &self.elaborated().design,
            &lines,
            &stages,
            &self.designators().assembly,
        )
    }
}
