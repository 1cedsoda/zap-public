//! Whether what a context makes can be ordered: one verdict from the findings that the checks, the solver
//! contract and the export have anyway. It lays out no board that is not pinned or stated, and computes nothing of its
//! own but which parts an assembler cannot order.

use zap_base::diag::{Code, Diagnostic, Severity, Span};
use zap_geom::board::codes::ROUTE_UNROUTED;
use zap_io::gerber::jlcpcb;
use zap_lang::facts::codes::{RELEASE_UNSTATED, WAIVE_EXPIRED};
use zap_model::Path;
use zap_rules::drc::codes::{SPACING_SOURCE, SPACING_UNJUDGED};
use zap_solvers::parts::{PartId, Requirement, Way, select};
use zap_solvers::supply::{STALE, UNRATED};

use crate::datasheet::DATASHEET_UNCONFIRMED;
use crate::device::NO_FILES;
use crate::lifecycle::MARKET_UNKNOWN;
use crate::limits::LIMITS_UNKNOWN;
use crate::manufacture::is_open_net;
use crate::pins::PIN_STALE;
use crate::routed::PIN_MISSING;
use crate::{Build, Checks};

#[cfg(test)]
mod tests;

/// Limits of the fab profile that nobody compared with what the fab publishes (information, at the root). A waiver says who
/// did.
pub const FAB_UNVERIFIED: Code = Code("fab.unverified");
/// Limits of an assembly service that nobody compared with what the provider publishes (information, at the root).
pub const ASSEMBLY_UNVERIFIED: Code = Code("assembly.unverified");
/// The context names no fab, so no design rule was checked (error, in the verdict alone).
pub const FAB_NO_TARGET: Code = Code("fab.no_target");
/// There is no design, and no error says why (error, in the verdict alone).
pub const FAB_NO_DESIGN: Code = Code("fab.no_design");
/// The context has parts and states no stage, so nobody is named who puts them on the board (information, in the verdict alone).
pub const FAB_NO_STAGE: Code = Code("fab.no_stage");
/// No part of any family has everything an instance asks for (error where an assembler is to place it, else information; in the
/// verdict alone).
pub const FAB_NO_PART: Code = Code("fab.no_part");
/// Parts whose rotation in the placement file is a guess (information, in the verdict alone).
pub const FAB_ROTATION: Code = Code("fab.rotation");
/// The areas of the codes about how the source reads: nobody who orders a board has to look at them.
const SOURCE: [&str; 3] = ["lint.", "style.", "allow."];

/// Why somebody has to do something before the board is ordered, or should look at it. In the order they are told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    /// An error of the program or of a rule.
    Error,
    /// The design was made by code the project does not trust.
    Code,
    /// The context names no fab.
    Target,
    /// Pads of a net that no copper joins.
    Open,
    /// Connections that wait for the router.
    Unrouted,
    /// A result in the lock was made for something else.
    Pins,
    /// A part that nobody makes as it is asked for.
    NoPart,
    /// A part without an order number in a stage that needs one.
    Number,
    /// A chosen substitute without ratings.
    Ratings,
    /// A part of which nobody says what its supply pins bear.
    Unknown,
    /// Limits of the fab that nobody compared with a source.
    Limits,
    /// A waiver past its date.
    Waiver,
    /// Nothing that keeps the board from being made.
    Look,
}

impl Cause {
    pub fn blocks(self) -> bool {
        self != Cause::Look
    }

    /// Why it keeps the board from being ordered, or why somebody should look.
    pub fn why(self) -> &'static str {
        match self {
            Cause::Error => "a rule is broken: the board cannot be made or will not work as it is",
            Cause::Code => {
                "code made a part of the design that the project does not trust: nobody else gets this board"
            }
            Cause::Target => "without a fab no design rule was checked",
            Cause::Open => "pads of one net are not joined: the finished board would not work",
            Cause::Unrouted => {
                "connections wait for the router: the copper that is ordered has to be there and pinned"
            }
            Cause::Pins => {
                "what is pinned was made for something else: the files may not be what was checked"
            }
            Cause::NoPart => "there is no such part: choosing parts again or fetching offers does not help",
            Cause::Number => "the assembler orders by this number, and leaves the part off without one",
            Cause::Ratings => {
                "the rules know the limits of the part that is named, not of the one that is bought"
            }
            Cause::Unknown => "no rule can find a wrong voltage on a part that states no limits",
            Cause::Limits => {
                "a board that keeps a limit nobody has checked may still be one the fab does not make"
            }
            Cause::Waiver => "a finding was let through until a day that is past",
            Cause::Look => {
                "it does not keep the board from being made, but somebody should have looked at it"
            }
        }
    }

    /// What to do where the finding itself does not say.
    fn what_to_do(self) -> &'static str {
        match self {
            Cause::Error => "change the design at the place it names",
            Cause::Code => {
                "read what the module declares, then accept it for the project in `[trust]` of `zap.toml`"
            }
            Cause::Target => "name the profile of the fab in the context: `target: JlcpcbStandard2L`",
            Cause::Open => {
                "state `route(all)`, with `width: 0.2mm, clearance: 0.15mm` where pads are close, or a track in the layout, then run `zap solve route`"
            }
            Cause::Unrouted => "run `zap solve route`",
            Cause::Pins => "run `zap solve` for the board and `zap lock` for the parts",
            Cause::NoPart => "ask for less, or name a part of your own with its data",
            Cause::Number => "run `zap lock`, or give the part to a stage by hand",
            Cause::Ratings => {
                "state the ratings of the substitute from its datasheet, or choose another part"
            }
            Cause::Unknown => "state the limits of the part from its datasheet, with the page",
            Cause::Limits => {
                "compare them with what the fab publishes, then waive `fab.unverified` with the source as reason"
            }
            Cause::Waiver => "fix what it covers, or state a new `until` with a reason",
            Cause::Look => "look at it, and waive it with a reason if it is meant",
        }
    }
}

/// One thing between the design and the order.
#[derive(Clone, Debug, PartialEq)]
pub struct Reason {
    pub cause: Cause,
    /// Names the thing and says what is wrong with it.
    pub finding: Diagnostic,
}

impl Reason {
    /// What to do about it: the hints of the finding, else what helps against its cause.
    pub fn todo(&self) -> String {
        // The other findings of a statement and the other things involved stand among the hints too.
        let is_advice = |h: &&String| {
            !["also here: ", "also involves "]
                .iter()
                .any(|other| h.starts_with(other))
        };
        let hints = self.finding.hints.iter().filter(is_advice);
        let hints: Vec<&str> = hints.map(String::as_str).collect();
        match hints.is_empty() {
            true => self.cause.what_to_do().to_owned(),
            false => hints.join("; "),
        }
    }
}

/// The verdict about one context.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ready {
    /// `None` for the unnamed one.
    pub context: Option<String>,
    pub blocks: Vec<Reason>,
    /// What does not block, and a person should have seen before the order.
    pub looks: Vec<Reason>,
}

impl Ready {
    pub fn is_ready(&self) -> bool {
        self.blocks.is_empty()
    }
}

impl Build {
    /// Whether the context in force can be ordered. A build that only reads its pins ([`zap_solvers::board::pinned::Solve::read`])
    /// routes nothing for it.
    pub fn ready(&self) -> Ready {
        let mut found: Vec<Diagnostic> = self.analysis(Checks::All).diagnostics.to_vec();
        found.extend(self.model_findings().iter().cloned());
        self.ready_by(&found)
    }

    /// [`Build::ready`] from `found`, all findings of this design, for a front end that has them already.
    pub fn ready_by(&self, found: &[Diagnostic]) -> Ready {
        let elaborated = self.elaborated().elaborated;
        let mut all = found.to_vec();
        // `[lints]` may drop a finding; what the design lacks it lacks all the same.
        let withheld = self.unmade().cloned().into_iter().chain(self.preview_only());
        all.extend(withheld.filter(|d| !found.iter().any(|f| f.code == d.code)));
        if !elaborated && !all.iter().any(Diagnostic::is_error) {
            let none = Diagnostic::error(FAB_NO_DESIGN, Span::DETACHED, "there is no design to order");
            all.push(none.with_hint("name a board in the context: `root: Main()`"));
        }
        if elaborated {
            all.extend(self.unstated());
            all.extend(self.without_footprint());
            all.extend(self.estimates());
            all.extend(self.guessed_rotations());
            all.extend(self.without_part(self.without_number(false)));
            all.extend(self.unknown_markets());
            all.extend(self.notes());
        }
        let ruled = elaborated && self.target().is_some();
        let numberless: Vec<String> = all
            .iter()
            .filter(|d| [zap_io::gerber::codes::NOT_ASSEMBLED, FAB_NO_PART].contains(&d.code))
            .filter_map(|d| d.path.clone())
            .collect();
        // A quote is about the price of the board, not about the board.
        let of_quote = |d: &Diagnostic| {
            [PIN_STALE, PIN_MISSING].contains(&d.code)
                && self
                    .quote_findings()
                    .iter()
                    .any(|q| q.code == d.code && q.message == d.message)
        };
        let mut out = Ready {
            context: self.context_name(),
            ..Ready::default()
        };
        for finding in all {
            // Where the rules look at the copper, they have said it; and a part that has to be chosen is one reason.
            let told = ruled && finding.code == ROUTE_UNROUTED
                || finding.code == STALE && finding.path.as_ref().is_some_and(|p| numberless.contains(p));
            if told {
                continue;
            }
            let cause = match of_quote(&finding) {
                true => Some(Cause::Look),
                false => cause(&finding),
            };
            let Some(cause) = cause else { continue };
            // An editor routes for the view and a command does not, and each finding tells what its board shows. What is
            // missing for the order is the same.
            let finding = match cause {
                Cause::Unrouted => unpinned(finding),
                _ => finding,
            };
            match cause.blocks() {
                true => out.blocks.push(Reason { cause, finding }),
                false => out.looks.push(Reason { cause, finding }),
            }
        }
        out.blocks.sort_by_key(|r| r.cause);
        out
    }

    /// `footprint.unspecified`: the parts on the board whose package nobody decided. The checks let them be, as a design
    /// may leave it open; an export refuses them.
    fn without_footprint(&self) -> Vec<Diagnostic> {
        let design = &self.elaborated().design;
        let footprints = &self.setup().footprints;
        let on_board = design.instances().iter().map(|(path, _)| path);
        on_board
            .filter(|path| design.is_on_board(path))
            .filter(|path| {
                let part = zap_geom::board::resolve(design, path, footprints);
                part.placeholder && part.diagnostics.is_empty()
            })
            .map(|path| zap_geom::board::undecided(design, path))
            .collect()
    }
    /// `fab.rotation`: a finding for each footprint that JLCPCB may turn otherwise than the placement file says.
    fn guessed_rotations(&self) -> Vec<Diagnostic> {
        let design = &self.elaborated().design;
        let numbers = &self.designators().assembly;
        let lines = self.purchase(&Default::default());
        let guessed = jlcpcb::guessed_rotations(design, &lines, &self.stage_parts());
        let finding = |(footprint, paths): (&str, Vec<Path>)| {
            let first = paths.first()?;
            let names: Vec<String> = paths
                .iter()
                .map(|p| format!("`{}`", numbers.reference(p)))
                .collect();
            let message = format!(
                "the rotation of {} in the placement file is a guess: nobody has compared `{footprint}` with JLCPCB's footprint",
                names.join(", ")
            );
            let at = design.instance(first).map_or(Span::DETACHED, |i| i.span);
            let found = Diagnostic::info(FAB_ROTATION, at, message).with_path(first.to_string());
            Some(found.with_hint(
                "look at pin 1 in JLCPCB's placement preview; what it is turned by goes into the component as \
                 `cpl_rotation: Int = 0`",
            ))
        };
        guessed.into_iter().filter_map(finding).collect()
    }
    /// `numberless`, the findings about parts without an order number, with `fab.no_part` in the place of those no family has
    /// a part for, and the same as information about parts that no assembler orders.
    fn without_part(&self, mut numberless: Vec<Diagnostic>) -> Vec<Diagnostic> {
        let design = &self.as_written().elaborated().design;
        let catalog = self.catalog();
        let bought = self.purchase(&Default::default());
        for path in bought
            .iter()
            .flat_map(|line| &line.references)
            .filter_map(|p| Path::parse(p))
        {
            if PartId::of(design, &path).is_some() {
                continue;
            }
            let Some(asked) = Requirement::of(design, &path) else {
                continue;
            };
            if !select(catalog, &asked).matches.is_empty() {
                continue;
            }
            let at = design.instance(&path).map_or(Span::DETACHED, |i| i.span);
            let message = format!("no part has what `{path}` asks for: {}", asked.wants().join(", "));
            let name = path.to_string();
            let held = numberless.iter_mut().find(|d| d.path.as_ref() == Some(&name));
            let mut found = match held {
                Some(_) => Diagnostic::error(FAB_NO_PART, at, message),
                None => Diagnostic::info(FAB_NO_PART, at, message),
            };
            for way in asked.ways_out(catalog) {
                found = found.with_hint(way.to_string());
            }
            found = found.with_path(name);
            match held {
                Some(held) => *held = found,
                None => numberless.push(found),
            }
        }
        numberless
    }

    /// What to ask of the part at `path` instead, where no family has one as it is written.
    pub fn ways_out(&self, path: &str) -> Vec<Way> {
        let design = &self.as_written().elaborated().design;
        let asked = Path::parse(path).and_then(|path| Requirement::of(design, &path));
        asked.map_or_else(Vec::new, |asked| asked.ways_out(self.catalog()))
    }
    /// `fab.no_target` and `fab.no_stage`.
    fn unstated(&self) -> Vec<Diagnostic> {
        let design = &self.elaborated().design;
        let at = design.instance(&Path::root()).map_or(Span::DETACHED, |i| i.span);
        let context = self.context_name();
        let who = context.map_or_else(|| "the design".to_owned(), |c| format!("the context `{c}`"));
        let mut out = Vec::new();
        if self.target().is_none() {
            out.push(Diagnostic::error(
                FAB_NO_TARGET,
                at,
                format!("{who} names no fab"),
            ));
        }
        if let Some(parts) = self.is_made_in_parts() {
            out.push(Diagnostic {
                severity: Severity::Info,
                ..parts
            });
            return out;
        }
        let stated = self.production().is_some_and(|p| !p.stages.is_empty());
        if !stated && !self.purchase(&Default::default()).is_empty() {
            let message = format!("{who} does not say who puts the parts on the board");
            out.push(Diagnostic::info(FAB_NO_STAGE, at, message).with_hint(
                "state it, so that every part is checked for an order number: `stages: [fab(Jlcpcb), smt(Jlcpcb)]`; \
                 for boards alone there is nothing to do",
            ));
        }
        out
    }

    /// `assembly.unverified`: what the services of the stages claim without a source. They are estimates about what may
    /// fail, none that an assembler would refuse a board for.
    fn estimates(&self) -> Vec<Diagnostic> {
        let design = &self.elaborated().design;
        let at = design.instance(&Path::root()).map_or(Span::DETACHED, |i| i.span);
        let assemblies = self.production().map_or(&[][..], |p| &p.assemblies);
        let services = assemblies.iter().filter_map(|a| a.service.as_ref());
        let open = services.filter(|s| !s.unverified.is_empty());
        open.map(|service| {
            let message = format!(
                "nobody has read these limits of \"{}\" from a page of the provider: {}",
                service.name,
                service.unverified.join(", ")
            );
            Diagnostic::info(ASSEMBLY_UNVERIFIED, at, message).with_hint(
                "ask the provider, then name the source in `sources` of a service of your own: `JlcpcbEconomicAssembly with { .. }`",
            )
        })
        .collect()
    }
    /// `fab.unverified`: what the profile of the fab claims without a source.
    pub(crate) fn limit_findings(&self) -> Vec<Diagnostic> {
        let Some(target) = self.target() else {
            return Vec::new();
        };
        let open = target.unverified();
        if open.is_empty() {
            return Vec::new();
        }
        let design = &self.elaborated().design;
        let at = design.instance(&Path::root()).map_or(Span::DETACHED, |i| i.span);
        let message = format!(
            "nobody has compared these limits of `{}` with what the fab publishes: {}",
            target.name,
            open.join(", ")
        );
        vec![Diagnostic::info(FAB_UNVERIFIED, at, message).with_hint(Cause::Limits.what_to_do())]
    }
}

/// `pin.missing` of the routing as the verdict says it.
fn unpinned(finding: Diagnostic) -> Diagnostic {
    let message = "the routing is not pinned: nobody has decided which copper is ordered";
    Diagnostic {
        severity: Severity::Warning,
        message: message.to_owned(),
        hints: vec!["route it and pin the result with `zap solve route`".to_owned()],
        ..finding
    }
}
/// What a finding means for the order; `None` for what nobody has to look at for it.
fn cause(d: &Diagnostic) -> Option<Cause> {
    let code = d.code;
    let of_code = [
        (WAIVE_EXPIRED, Cause::Waiver),
        (UNRATED, Cause::Ratings),
        (LIMITS_UNKNOWN, Cause::Unknown),
        (DATASHEET_UNCONFIRMED, Cause::Unknown),
        (FAB_UNVERIFIED, Cause::Limits),
        (ASSEMBLY_UNVERIFIED, Cause::Look),
        (FAB_NO_TARGET, Cause::Target),
        (FAB_NO_STAGE, Cause::Look),
        (NO_FILES, Cause::Look),
        (
            FAB_NO_PART,
            if d.is_error() { Cause::NoPart } else { Cause::Look },
        ),
        (FAB_ROTATION, Cause::Look),
        (MARKET_UNKNOWN, Cause::Look),
        (RELEASE_UNSTATED, Cause::Look),
        (SPACING_UNJUDGED, Cause::Look),
        (SPACING_SOURCE, Cause::Look),
        (zap_io::gerber::codes::NOT_ASSEMBLED, Cause::Number),
        (PIN_MISSING, Cause::Unrouted),
        (PIN_STALE, Cause::Pins),
        (STALE, Cause::Pins),
    ];
    if let Some((_, cause)) = of_code.iter().find(|(c, _)| *c == code) {
        return Some(*cause);
    }
    let text = code.as_str();
    match d.severity {
        _ if text.starts_with("wasm.") && (d.is_error() || d.severity == Severity::Warning) => {
            Some(Cause::Code)
        }
        _ if is_open_net(d) => Some(Cause::Open),
        Severity::Error => Some(Cause::Error),
        Severity::Warning if !SOURCE.iter().any(|area| text.starts_with(area)) => Some(Cause::Look),
        _ => None,
    }
}
