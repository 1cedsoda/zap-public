//! Which waivers of a design are of no use: only for a rule that has run can that be said (spec section 11.1).

use std::collections::BTreeSet;

use zap_base::diag::{Diagnostic, Span};
use zap_lang::facts::codes::WAIVE_UNUSED;
use zap_lang::project::Analysis;

use crate::build::{Build, Checks};

/// What finds a code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    /// The front end.
    Program,
    /// The rules of std over the design.
    Design,
    /// What looks at the footprints, the designators and the sheets.
    Drawing,
    /// The lock and what follows from the parts in it.
    Lock,
    /// What needs the board, whatever it is made for.
    Board,
    /// The comparison with the last release.
    Change,
    /// The rules of the fab target.
    Target,
    /// `zap ready`, `zap test` and the exports, each when it is asked.
    Asked,
    /// Nobody of the toolchain: a `check` module of the project or of a package.
    Own,
}

/// By the start of the code; the first that fits counts. What more than one of them finds is with the last one that runs.
const RULES: &[(&str, Rule)] = &[
    ("fab.device", Rule::Asked),
    ("fab.no_", Rule::Asked),
    ("fab.not_assembled", Rule::Asked),
    ("fab.rotation", Rule::Asked),
    ("fab.unverified", Rule::Asked),
    ("fab.unplaced", Rule::Asked),
    ("fab.overflow", Rule::Asked),
    ("fab.other_board", Rule::Asked),
    ("assembly.unverified", Rule::Asked),
    ("spacing.source", Rule::Asked),
    ("spacing.unjudged", Rule::Asked),
    ("footprint.unspecified", Rule::Asked),
    ("test.", Rule::Asked),
    ("model.", Rule::Asked),
    ("step.", Rule::Asked),
    ("cad.", Rule::Asked),
    ("jlcpcb.", Rule::Asked),
    ("lock.", Rule::Lock),
    ("market.", Rule::Lock),
    ("release.", Rule::Lock),
    ("datasheet.", Rule::Lock),
    ("limits.", Rule::Lock),
    ("supply.", Rule::Lock),
    ("parts.", Rule::Lock),
    ("designator.unlocked", Rule::Lock),
    ("designator.", Rule::Drawing),
    ("footprint.", Rule::Drawing),
    ("sch.", Rule::Drawing),
    ("change.", Rule::Change),
    ("board.", Rule::Board),
    ("route.", Rule::Board),
    ("pin.", Rule::Board),
    ("panel.", Rule::Board),
    ("fixture.", Rule::Board),
    ("moved.stale", Rule::Board),
    ("layout.relation", Rule::Board),
    ("layout.room", Rule::Board),
    ("layout.keepout", Rule::Target),
    ("layer.region", Rule::Target),
    ("fab.", Rule::Target),
    ("bend.", Rule::Target),
    ("stack.", Rule::Target),
    ("via.", Rule::Target),
    ("si.no_path", Rule::Program),
    ("si.", Rule::Target),
    ("pdn.", Rule::Target),
    ("spacing.", Rule::Target),
    ("assembly.", Rule::Target),
    ("drc.", Rule::Target),
    ("mech.unplaced", Rule::Program),
    ("mech.", Rule::Target),
    ("erc.", Rule::Design),
    ("style.", Rule::Program),
];

fn rule(code: &str) -> Rule {
    if let Some((_, rule)) = RULES.iter().find(|(start, _)| code.starts_with(start)) {
        return *rule;
    }
    let front = zap_lang::query::codes::ALL
        .iter()
        .chain(zap_lang::facts::codes::ALL);
    if zap_lang::codes::is_owned(code) || front.into_iter().any(|c| c.as_str() == code) {
        return Rule::Program;
    }
    Rule::Own
}

impl Build {
    /// Whether `checks` ask everything that finds `code`.
    fn has_asked(&self, checks: Checks, code: &str) -> bool {
        let over_design = checks != Checks::Edit;
        let with_board = matches!(checks, Checks::Rules | Checks::All) && self.checks_board();
        match rule(code) {
            Rule::Program => true,
            Rule::Design => over_design,
            Rule::Drawing => match code.starts_with("footprint.") {
                true => checks != Checks::Program,
                false => !matches!(checks, Checks::Program | Checks::Footprints),
            },
            Rule::Lock => matches!(checks, Checks::Design | Checks::Edit | Checks::All),
            Rule::Board => with_board,
            Rule::Change => checks == Checks::All && self.checks_board(),
            // What is in each other's way in a device, it is without a target.
            Rule::Target => {
                with_board
                    && (self.target().is_some() || self.device().is_some() && code.starts_with("mech."))
            }
            Rule::Asked => false,
            Rule::Own => {
                let is_over_board = || {
                    let program = self.checked();
                    zap_lang::facts::has_rules_of_a_board(&program.values(self.outside()))
                };
                over_design && (with_board && self.target().is_some() || !is_over_board())
            }
        }
    }

    /// The waivers of which `checks` cannot know whether they are of use, by their place.
    pub fn undecided_waivers(&self, checks: Checks) -> BTreeSet<Span> {
        let waivers = self.elaborated().waivers.iter();
        waivers
            .filter(|w| !self.has_asked(checks, &w.code))
            .map(|w| w.span)
            .collect()
    }

    /// `analysis` without `waive.unused` for the rules that `checks` leave out.
    pub(crate) fn without_undecided(&self, checks: Checks, analysis: &mut Analysis) {
        if analysis.diagnostics.iter().all(|d| d.code != WAIVE_UNUSED) {
            return;
        }
        let undecided = self.undecided_waivers(checks);
        let is_known = |d: &Diagnostic| d.code != WAIVE_UNUSED || !undecided.contains(&d.span);
        let before = analysis.diagnostics.len();
        analysis.program_diagnostics.retain(is_known);
        analysis.diagnostics.retain(is_known);
        if analysis.diagnostics.len() < before {
            // The reports are made from what is left.
            analysis.with(self.world(), Vec::new());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A code of the specification that no line above knows would count as one of the project.
    #[test]
    fn every_code_of_the_specification_has_a_rule() {
        let spec = include_str!("../../../../spec/spec.md");
        let section = spec
            .split("\n## 17. ")
            .nth(1)
            .unwrap()
            .split("\n## 18. ")
            .next()
            .unwrap();
        let rows = section.lines().filter(|l| l.starts_with("| `"));
        let cells = rows.filter_map(|l| l.split('|').nth(1));
        let codes = cells.flat_map(|c| c.split('`').skip(1).step_by(2));
        let unknown: Vec<&str> = codes
            // Those of the command line and of the modules in WebAssembly are found on the way to a design.
            .filter(|c| {
                !["project.", "deps.", "wasm.", "lint.", "allow."]
                    .iter()
                    .any(|a| c.starts_with(a))
            })
            .filter(|c| rule(c) == Rule::Own)
            .collect();
        assert_eq!(unknown, Vec::<&str>::new());
    }
}
