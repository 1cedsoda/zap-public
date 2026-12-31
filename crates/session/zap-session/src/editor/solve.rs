//! What solving comes to ([`zap_protocol::Query::Solve`]), and the files of the lock that pin it
//! ([`zap_protocol::Request::Solve`]): `zap solve` for the session. Slow: it lays the board out and routes it.

use std::collections::BTreeSet;

use zap_base::world::{Root, VPath};
use zap_build::pins::PinWrite;
use zap_build::supply::LockRequest;
use zap_build::{Build, BuildOptions, Numbering, Outcomes};
use zap_model::Path;
use zap_protocol::order::{Solvable, SolveReport, SolvedChange, SolvedOpen, SolvedResult};
use zap_solvers::board::pinned::{Outcome, Solve, Wanted};
use zap_solvers::solver::State;
use zap_solvers::supply::{ChangeClass, LockedPart, PartOrigin};

use super::codes;
use super::query::NoAnswer;

const KEPT: &str = "the context allows no change of what is pinned (`allow`)";

/// A report with what pinning it writes.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Solved {
    pub report: SolveReport,
    pub writes: Vec<PinWrite>,
}

/// Solves `of` for the texts of `now`; `fresh` as if nothing had been pinned.
pub(super) fn solve(now: &Build, of: Solvable, fresh: bool) -> Result<Solved, NoAnswer> {
    if now.pins().is_none() {
        return Err(NoAnswer::new(codes::NO_DESIGN, "there is no design to solve"));
    }
    let mut solved = match of {
        Solvable::Parts => parts(now, fresh)?,
        Solvable::Board | Solvable::Sheets => laid_out(now, of, fresh),
    };
    solved.report.context = now.context_name().unwrap_or_default();
    solved
        .writes
        .retain(|write| text(now, &write.path).as_deref() != Some(write.text.as_str()));
    if solved.report.refused.is_some() {
        solved.writes.clear();
    }
    solved.report.files = solved.writes.iter().map(|w| w.path.clone()).collect();
    Ok(solved)
}

fn text(build: &Build, path: &str) -> Option<String> {
    let id = build
        .world()
        .resolve(&Root::Project, &VPath::new(path).ok()?)
        .ok()?;
    Some(build.world().source(id).ok()?.text().to_owned())
}

fn laid_out(now: &Build, of: Solvable, fresh: bool) -> Solved {
    let wanted = |on: bool| {
        on.then(|| Wanted {
            fresh,
            ..Wanted::default()
        })
    };
    let board = of == Solvable::Board;
    let options = BuildOptions {
        solve: Solve {
            place: wanted(board),
            route: wanted(board),
            panel: wanted(board),
            // Numbers may be printed on boards that exist: nobody gives them anew by the way.
            designators: wanted(board && !fresh),
            arrange: wanted(!board),
            gap: false,
            read: false,
        },
        // What the edits of the board that is shown go by stays.
        layouts: Default::default(),
        ..now.options().clone()
    };
    let build = Build::new(now.files().clone(), now.root(), options).after(now);
    let mut out = Solved::default();
    if !board {
        for sheet in build.sheets() {
            let outcome = &build.arrangement(&sheet).outcome;
            if outcome.items > 0 {
                out.add(&sheet.to_string(), outcome, |item| told(item, "", ""));
            }
        }
        out.writes = build.arrangement_writes();
        return out;
    }
    let (before, after) = (Places::of(now), Places::of(&build));
    let placed = |item: &str| {
        let (was, is) = (before.at(item), after.at(item));
        // What nobody had pinned lies where the view put it already.
        told(item, if was == is { "" } else { &was }, &is)
    };
    if let Some(outcome) = build.panel_outcome() {
        out.add("Panel", outcome, |item| told(item, "", ""));
        for (subject, Outcomes { place, route }) in build.board_outcomes() {
            out.add(&subject, place, |item| told(item, "", ""));
            out.add(&subject, route, |item| told(item, "", ""));
        }
    } else if let (Some(pins), Some(Outcomes { place, route })) = (build.pins(), &build.layout().pinned) {
        out.add(&pins.subject, place, placed);
        out.add(&pins.subject, route, |item| told(item, "", ""));
    }
    let (had, has) = (now.designators(), build.designators());
    for made in &has.made {
        let numbered = |item: &String| {
            let path = Path::parse(item);
            let number = |of: &Numbering| {
                path.as_ref()
                    .map(|p| of.print.reference(p).to_owned())
                    .unwrap_or_default()
            };
            let (was, is) = (number(had), number(has));
            told(item, if was == is { "" } else { &was }, &is)
        };
        if made.items > 0 && is_kept(made.state) {
            out.report.refused = Some(KEPT.to_owned());
        }
        out.report.results.push(SolvedResult {
            solver: "designators".to_owned(),
            subject: made.subject.clone(),
            items: count(made.items),
            changed: made.changed.iter().map(numbered).collect(),
            open: Vec::new(),
        });
    }
    out.writes = build.pin_writes();
    out
}

fn is_kept(state: State) -> bool {
    matches!(state, State::Stale | State::Provisional)
}

fn told(item: &str, before: &str, after: &str) -> SolvedChange {
    SolvedChange {
        item: item.to_owned(),
        before: before.to_owned(),
        after: after.to_owned(),
    }
}

fn count(items: usize) -> u32 {
    u32::try_from(items).unwrap_or(u32::MAX)
}

impl Solved {
    fn add(&mut self, subject: &str, outcome: &Outcome, change: impl Fn(&str) -> SolvedChange) {
        if outcome.items > 0 && is_kept(outcome.state) {
            self.report.refused = Some(KEPT.to_owned());
        }
        let open = outcome.unsolved.iter().chain(&outcome.conflicts);
        self.report.results.push(SolvedResult {
            solver: outcome.solver.to_owned(),
            subject: subject.to_owned(),
            items: count(outcome.items),
            changed: outcome.changed.iter().map(|item| change(item)).collect(),
            open: open
                .map(|c| SolvedOpen {
                    item: c.item.clone(),
                    why: c.why.clone(),
                })
                .collect(),
        });
    }
}

/// Where the parts of a board lie, for people.
struct Places<'b>(&'b zap_geom::board::Placements);

impl<'b> Places<'b> {
    fn of(build: &'b Build) -> Places<'b> {
        Places(&build.layout().board.placements)
    }

    fn at(&self, item: &str) -> String {
        let Some(world) = Path::parse(item).and_then(|path| self.0.world(&path)) else {
            return String::new();
        };
        let at = world.frame.translation;
        let mm = |v: zap_base::num::Nm| crate::ops::text::decimal(v.0 / 10_000, 100, 2, "");
        let mut out = format!("{}, {} mm", mm(at.x), mm(at.y));
        if world.frame.rotation.0 != 0 {
            out.push_str(&format!(
                ", {}°",
                crate::ops::text::decimal(world.frame.rotation.0 / 1_000, 1_000, 3, "")
            ));
        }
        if world.side == zap_geom::layers::Side::Bottom {
            out.push_str(", bottom");
        }
        out
    }
}

/// The parts that are bought, against the newest offers the project has.
fn parts(now: &Build, fresh: bool) -> Result<Solved, NoAnswer> {
    let supply = match now.context_supply() {
        Some((_, problems)) if !problems.is_empty() => {
            let why: Vec<String> = problems.into_iter().map(|d| d.message).collect();
            return Ok(Solved {
                report: SolveReport {
                    refused: Some(why.join("; ")),
                    ..SolveReport::default()
                },
                writes: Vec::new(),
            });
        }
        Some((supply, _)) => supply,
        None => now.market(),
    };
    let previous = match now.selection() {
        Some(Ok(selection)) => Some(selection.lock.clone()),
        _ => None,
    };
    let boards = now
        .production()
        .filter(|p| p.context.is_some())
        .map(|p| p.plan_quantity);
    let request = LockRequest {
        boards: boards.or(previous.as_ref().map(|l| l.boards)).unwrap_or(1),
        previous,
        supply,
        update: fresh.then(Vec::new),
        profile: now.selection_profile().unwrap_or_default(),
    };
    let new = match now.lock(&request) {
        Some(Ok(new)) => new,
        Some(Err(problem)) => return Err(NoAnswer::new(codes::NOT_SOLVED, problem.message)),
        None => {
            return Err(NoAnswer::new(
                codes::NO_DESIGN,
                "there is no design to choose parts for",
            ));
        }
    };
    let locked = &new.locked;
    let bought = |path: &str| {
        let part = locked.lock.parts.get(path)?;
        let offer = part.offer.as_ref()?;
        let price = format!("{} {}", offer.unit_price, offer.currency);
        Some(format!(
            "{} ({} {}, {price})",
            part.mpn, offer.distributor, offer.sku
        ))
    };
    let changed = locked
        .changes
        .iter()
        .filter(|c| c.class != ChangeClass::Unchanged);
    let mut changed: Vec<SolvedChange> = changed
        .map(|c| told(&c.path, &c.from, &bought(&c.path).unwrap_or_else(|| c.to.clone())))
        .collect();
    if request.previous.is_none() {
        let first = locked
            .lock
            .parts
            .iter()
            .filter(|(_, p)| p.origin != PartOrigin::Open);
        changed.extend(
            first.map(|(path, part)| told(path, "", &bought(path).unwrap_or_else(|| part.mpn.clone()))),
        );
    }
    let said: BTreeSet<&str> = locked.changes.iter().map(|c| c.path.as_str()).collect();
    let why = |path: &str, part: &LockedPart| match (part.origin, &part.offer) {
        (PartOrigin::Open, _) => Some("no part is chosen: nothing that is offered fits".to_owned()),
        (_, None) if request.supply.is_known() && said.contains(path) => {
            Some(format!("{} has no offer", part.mpn))
        }
        _ => None,
    };
    let open = locked.lock.parts.iter();
    let open = open.filter_map(|(path, part)| {
        Some(SolvedOpen {
            item: path.clone(),
            why: why(path, part)?,
        })
    });
    let report = SolveReport {
        results: vec![SolvedResult {
            solver: "select".to_owned(),
            subject: new.selection.subject.clone(),
            items: count(locked.lock.parts.len()),
            changed,
            open: open.collect(),
        }],
        refused: (new.selection.outcome.state == State::Stale).then(|| KEPT.to_owned()),
        ..SolveReport::default()
    };
    let writes = new
        .writes()
        .map_err(|e| NoAnswer::new(codes::NOT_SOLVED, e.to_string()))?;
    Ok(Solved { report, writes })
}
