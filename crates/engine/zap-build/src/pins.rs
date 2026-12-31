//! The pinned results of a build (docs 20, "Pinned results"): which files of the lock directory the board of the
//! context in force is laid out from, what a build says about them (`pin.stale`, `pin.diverged`), and what a front end
//! that may write the lock puts there. A build itself writes nothing.

use std::collections::BTreeSet;

use zap_base::diag::{Code, Diagnostic, FileId, Span};
use zap_geom::board::fingerprint::Fingerprint;
use zap_lang::facts::production::ChangeClass;
use zap_lang::query::context;
use zap_model::{BoardLayout, Path};
use zap_solvers::board::pinned::{self, FromPins, Outcome, Solve, Wanted};
use zap_solvers::solver::{PinFile, State, diverged, pins};

use crate::Build;
use crate::routed::missing;
use crate::target::{LOCK_UNREADABLE, read};

#[cfg(test)]
mod tests;

/// A pinned result was solved for other inputs (warning; error in a context that allows no change; at the subject).
pub const PIN_STALE: Code = Code("pin.stale");
/// Two contexts of which one extends the other have different results for one board (warning, at the subject).
pub const PIN_DIVERGED: Code = Code("pin.diverged");

/// The solvers of a board, in the order they run.
pub const PLACE: &str = "place";
pub const ROUTE: &str = "route";
/// Who uses the pins of a project without contexts.
pub(crate) const UNNAMED: &str = "Default";

/// The pin files of the board of one build.
#[derive(Clone, Debug)]
pub struct PinSet {
    /// The module that is solved.
    pub subject: String,
    /// The context, with the path of the subject where it is not the root.
    pub user: String,
    /// The change class of the context allows no change at all.
    pub frozen: bool,
    /// It allows changes, but none of the geometry.
    pub keeps_geometry: bool,
    place: Pinned,
    route: Pinned,
}

/// One pin file as the project has it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Pinned {
    pub file: Option<PinFile>,
    /// Where it lies and why it cannot be read.
    pub unreadable: Option<(FileId, String)>,
    /// The paths in it as they are written, before they follow a `moved`; none where nothing moved.
    pub paths: BTreeSet<Path>,
}

impl Pinned {
    /// The pins of `solver` for `subject`, under the paths that `design` has now.
    pub fn load(build: &Build, solver: &str, subject: &str) -> Pinned {
        let moves = build.elaborated().design.moves();
        let Some((id, text)) = read(build.world(), &pins::path(solver, subject)) else {
            return Pinned::default();
        };
        match text.and_then(|t| PinFile::from_text(&t).map_err(|e| e.to_string())) {
            Ok(mut file) => {
                let mut paths = BTreeSet::new();
                if !moves.is_empty() {
                    paths = pinned::paths(&file);
                    file.rename(|item| pinned::rename_item(solver, item, |path| moves.follow_text(path)));
                }
                Pinned {
                    file: Some(file),
                    unreadable: None,
                    paths,
                }
            }
            Err(why) => Pinned {
                unreadable: Some((id, why)),
                ..Pinned::default()
            },
        }
    }
}

/// `lock.unreadable` for the pins of `solver`.
pub(crate) fn unreadable(solver: &str, subject: &str, file: FileId, why: &str) -> Diagnostic {
    let path = pins::path(solver, subject);
    let hint = match solver {
        crate::quote::QUOTE => "ask again from nothing with `zap quote --fresh`".to_owned(),
        _ => format!("solve it from nothing with `zap solve {solver} --fresh`"),
    };
    Diagnostic::error(
        LOCK_UNREADABLE,
        Span::new(file, 0, 0),
        format!("`{path}` cannot be read: {why}"),
    )
    .with_hint(hint)
}

/// A file of the lock directory with its new text, for the owner of the lock to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinWrite {
    /// Relative to the project.
    pub path: String,
    pub text: String,
}

impl PinSet {
    fn of(&self, solver: &str) -> &Pinned {
        match solver {
            PLACE => &self.place,
            _ => &self.route,
        }
    }

    pub(crate) fn from<'a>(&'a self, solve: &'a Solve) -> FromPins<'a> {
        FromPins {
            place: self.place.file.as_ref(),
            route: self.route.file.as_ref(),
            user: &self.user,
            frozen: self.frozen,
            keeps_geometry: self.keeps_geometry,
            solve,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        [&self.place, &self.route]
            .iter()
            .all(|p| p.file.is_none() && p.unreadable.is_none())
    }
}

impl Build {
    /// The pins the board is laid out from; `None` where there are none by design: for a root file
    /// that is not the project's, and without a design.
    pub fn pins(&self) -> Option<&PinSet> {
        self.pins
            .get_or_init(|| {
                let e = self.elaborated();
                if !e.elaborated || !self.is_main() {
                    return None;
                }
                let subject = e.design.instances().get(&Path::root())?.type_name().to_owned();
                let allow = self.production().map(|p| p.allow).unwrap_or_default();
                let context = self.context_name();
                Some(PinSet {
                    user: self.part_user().map_or_else(
                        || pins::user(context.as_deref().unwrap_or(UNNAMED), &Path::root()),
                        str::to_owned,
                    ),
                    frozen: allow == ChangeClass::Frozen,
                    keeps_geometry: matches!(allow, ChangeClass::Sourcing | ChangeClass::Value),
                    place: Pinned::load(self, PLACE, &subject),
                    route: Pinned::load(self, ROUTE, &subject),
                    subject,
                })
            })
            .as_ref()
    }

    /// The paths the pin files and the release name: a `moved` one of them still needs is not done yet.
    pub(crate) fn pinned_paths(&self) -> BTreeSet<Path> {
        let mut out = self.selected_paths();
        out.extend(self.arranged_paths());
        out.extend(self.designators().paths().iter().cloned());
        if let Some(pins) = self.pins() {
            out.extend(pins.place.paths.iter().chain(&pins.route.paths).cloned());
        }
        if let Some(Ok(release)) = self.base() {
            out.extend(release.elaborated().design.instances().keys().cloned());
        }
        out
    }
    /// Whether the board has something to say once it is laid out: rules of a target, routing, zones, pins, or a release to
    /// compare with.
    pub fn checks_board(&self) -> bool {
        self.target().is_some()
            || self.is_routed()
            || !self.elaborated().layout.zones.is_empty()
            || self.keeps_pins()
            || self.base().is_some()
            || self.device().is_some()
    }

    /// Whether the placement is worth a pin nobody asked for: the design says something about its board, or has pins
    /// already. A schematic alone gets none.
    fn keeps_pins(&self) -> bool {
        let Some(pins) = self.pins() else { return false };
        let e = self.elaborated();
        !pins.is_empty()
            || self.designators().has_pins()
            || pins.frozen
            || !e.placements.is_empty()
            || e.layout != BoardLayout::default()
    }

    /// Adds what the pins do to the board, for a key of boards that were laid out before.
    pub fn pins_fingerprint(&self, into: &mut Fingerprint) {
        let Some(pins) = self.pins() else { return };
        into.debug(&(
            &pins.user,
            pins.frozen,
            pins.keeps_geometry,
            &self.options().solve,
        ));
        for pinned in [&pins.place, &pins.route] {
            into.debug(&pinned.file.as_ref().map(PinFile::to_text))
                .debug(&pinned.unreadable);
        }
    }

    /// The files of the lock that change if the results of this build are kept: those of the solvers that run by
    /// themselves, and of the ones the options ask for. Lays the board out where it has pins; of the schematic only the
    /// sheets count that somebody looked at.
    pub fn pin_writes(&self) -> Vec<PinWrite> {
        if self.pins().is_none() {
            return Vec::new();
        }
        let mut out = self.arrangement_writes();
        let solve = &self.options().solve;
        let of_device = self.device().unwrap_or_default().iter();
        let board = self.keeps_pins()
            || solve.place.is_some()
            || solve.route.is_some()
            || of_device.clone().any(|b| b.build.keeps_pins());
        if board || solve.designators.is_some() {
            out.extend(self.designator_writes());
        }
        if !board {
            return out;
        }
        if self.device().is_some() {
            out.extend(self.device_writes());
            return out;
        }
        out.extend(self.panel_writes());
        out.extend(self.layout_writes());
        out
    }

    /// The pins of the placement and the routing of the board.
    pub(crate) fn layout_writes(&self) -> Vec<PinWrite> {
        let Some(pins) = self.pins() else {
            return Vec::new();
        };
        let solve = &self.options().solve;
        let known = self.known_contexts();
        let board = self.layout();
        let writes = board
            .pinned
            .iter()
            .flat_map(|p| [(&p.place, &solve.place), (&p.route, &solve.route)])
            .filter_map(|(outcome, wanted)| {
                let anew = |w: &Wanted| w.fresh && w.only.is_empty();
                // What cannot be read may be a merge somebody still works on.
                if pins.of(outcome.solver).unreadable.is_some() && !wanted.as_ref().is_some_and(anew) {
                    return None;
                }
                let mut file = outcome.file.clone()?;
                file.retain_users(|user| known.contains(user.split(':').next().unwrap_or(user)));
                Some(PinWrite {
                    path: pins::path(outcome.solver, &pins.subject),
                    text: file.to_text(),
                })
            });
        writes.collect()
    }

    /// Who may use a pin: the contexts of the project.
    pub(crate) fn known_contexts(&self) -> BTreeSet<String> {
        match self.context_names() {
            names if names.is_empty() => BTreeSet::from([UNNAMED.to_owned()]),
            names => names.into_iter().collect(),
        }
    }

    /// The files of the lock that change if the designators of this build are kept. Needs no board.
    pub fn designator_writes(&self) -> Vec<PinWrite> {
        if self.pins().is_none() || self.module().is_some() {
            return Vec::new();
        }
        let known = self.known_contexts();
        let wanted = self.options().solve.designators.as_ref();
        let anew = wanted.is_some_and(|w| w.fresh && w.only.is_empty());
        self.designators().writes(|context| known.contains(context), anew)
    }
    /// `pin.stale`, `pin.missing`, `pin.diverged` and `lock.unreadable` of the pin files. Lays the board out where there
    /// is a pin, has to be one, or is something to route.
    pub fn pin_findings(&self) -> Vec<Diagnostic> {
        if self.pins().is_none() {
            return Vec::new();
        }
        let mut out = self.arrangement_findings();
        out.extend(self.quote_findings().iter().cloned());
        out.extend(self.fixture_findings());
        if self.device().is_some() {
            out.extend(self.device_pin_findings());
            return out;
        }
        out.extend(self.panel_pin_findings());
        out.extend(self.layout_pin_findings());
        out
    }

    /// Those of the placement and the routing.
    pub(crate) fn layout_pin_findings(&self) -> Vec<Diagnostic> {
        let Some(pins) = self.pins() else {
            return Vec::new();
        };
        let root = self.elaborated().design.instances().get(&Path::root());
        let at = root.map_or(Span::DETACHED, |i| i.span);
        let mut out = Vec::new();
        for solver in [PLACE, ROUTE] {
            if let Some((file, why)) = &pins.of(solver).unreadable {
                out.push(unreadable(solver, &pins.subject, *file, why));
            }
        }
        let is_laid_out = !pins.is_empty() || pins.frozen || self.is_routed();
        let laid = is_laid_out.then(|| self.layout().pinned.as_ref()).flatten();
        let outcomes = laid.iter().flat_map(|p| [&p.place, &p.route]);
        out.extend(outcomes.filter_map(|o| stale(pins, o, at)));
        // A context that allows no change has said so already, as an error.
        let route = laid.iter().filter(|_| !pins.frozen).map(|p| &p.route);
        out.extend(route.filter_map(|o| missing(&pins.subject, o, at)));
        for solver in [PLACE, ROUTE] {
            // What is laid out now counts, whether somebody keeps it (an editor does, a command does not) or not.
            let solved = laid.and_then(|p| match solver {
                PLACE => p.place.file.as_ref(),
                _ => p.route.file.as_ref(),
            });
            let kept = pins.of(solver);
            let Some(file) = solved
                .filter(|_| kept.unreadable.is_none())
                .or(kept.file.as_ref())
            else {
                continue;
            };
            for (a, b) in diverged(file, |a, b| self.is_related(a, b)) {
                let other = match (a == pins.user, b == pins.user) {
                    (true, _) => b,
                    (_, true) => a,
                    _ => continue,
                };
                out.push(
                    Diagnostic::warning(
                        PIN_DIVERGED,
                        at,
                        format!(
                            "`{}` has another {} in `{}` than in `{other}`",
                            pins.subject,
                            word(solver),
                            pins.user
                        ),
                    )
                    .with_hint("contexts with the same rules, outline and parts share one result"),
                );
            }
        }
        out
    }

    /// Whether one of two contexts extends the other.
    fn is_related(&self, a: &str, b: &str) -> bool {
        let checked = self.checked();
        let program = &checked.checked.program;
        let world = checked.values(self.outside());
        let extends = |from: &str, to: &str| {
            context::named(program, from).is_some_and(|def| {
                let chain = context::chain(&world, def);
                chain.iter().any(|d| program.def(*d).name == to)
            })
        };
        extends(a, b) || extends(b, a)
    }
}

/// What a solver makes, in a sentence.
fn word(solver: &str) -> &'static str {
    match solver {
        PLACE => "placement",
        _ => "routing",
    }
}

fn stale(pins: &PinSet, outcome: &Outcome, at: Span) -> Option<Diagnostic> {
    let what = word(outcome.solver);
    let subject = &pins.subject;
    let message = match outcome.state {
        State::Stale if outcome.conflicts.is_empty() => {
            format!("the pinned {what} of `{subject}` was made for another design; all of it still fits")
        }
        State::Stale => {
            let names: Vec<&str> = outcome.conflicts.iter().map(|c| c.item.as_str()).collect();
            let mut some: Vec<String> = names.iter().take(3).map(|n| format!("`{n}`")).collect();
            if names.len() > some.len() {
                some.push(format!("{} more", names.len() - some.len()));
            }
            let some = some.join(", ");
            format!("the pinned {what} of `{subject}` is out of date: {some} no longer fit")
        }
        State::Provisional | State::Open
            if pins.frozen && (outcome.items > 0 || !outcome.conflicts.is_empty()) =>
        {
            format!("no {what} of `{subject}` is pinned, and the context allows no change")
        }
        _ => return None,
    };
    Some(match pins.frozen {
        true => Diagnostic::error(PIN_STALE, at, message)
            .with_hint("take the change back, or allow it: `allow: Geometry` in the context"),
        false => Diagnostic::warning(PIN_STALE, at, message)
            .with_hint(format!("solve what changed with `zap solve {}`", outcome.solver)),
    })
}
