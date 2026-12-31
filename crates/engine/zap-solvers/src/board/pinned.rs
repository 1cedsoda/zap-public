//! The board from its pins: placement, then routing, each through the solver contract ([`crate::solver::run`]). What
//! is laid out is always what the pins say, so a reused result and the one just solved draw the same board. A
//! design that can have no pins goes the same way from [`FromPins::none`].

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use zap_geom::board::joins::{Found, Group, Terminal, copper_groups};
use zap_geom::board::{Board, Footprints, Placements};
use zap_model::{Affinity, BoardLayout, Design, Path, Placed};

use crate::board::layout::LayoutSolution;
use crate::board::panel::PanelSolver;
use crate::board::place::{self, PlaceInput, PlaceSolver};
use crate::board::setup::{BoardSetup, LayoutCache, finish};
use crate::board::tracks::{RouteOptions, TO};
use crate::board::view::{MemoRouter, outline_of, scores_of};
use crate::board::wires::{self, RouteInput, RouteSolver};
use crate::quote::QuoteSolver;
use crate::route::GridRouter;
use crate::solver::{Answer, Ask, Bounds, Budget, Conflict, Gap, PinFile, Request, Solver, State, gap, run};
use crate::supply::{self, pinned::SelectSolver};

#[cfg(test)]
mod tests;

/// The name of an item of `solver` with each path in it as `now` gives it.
pub fn rename_item(solver: &str, item: &str, mut now: impl FnMut(&str) -> String) -> String {
    match solver {
        s if s == RouteSolver::ID.name => wires::rename(item, now),
        s if s == SelectSolver::ID.name => supply::pinned::rename(item, now),
        // Columns, rows and designs by number.
        s if s == PanelSolver::ID.name => item.to_owned(),
        // Numbers of boards, stages and part numbers: no paths.
        s if s == QuoteSolver::ID.name => item.to_owned(),
        _ => now(item),
    }
}

/// The paths the items of a pin file name, from the module it belongs to and from the root of each design that uses it.
pub fn paths(file: &PinFile) -> BTreeSet<Path> {
    let mut out = BTreeSet::new();
    for claim in file.claims() {
        let users = claim
            .used_by
            .iter()
            .filter_map(|user| Path::parse(user.split_once(':')?.1));
        let copies: Vec<Path> = users.chain([Path::root()]).collect();
        for item in claim.items.keys() {
            rename_item(&file.solver, item, |path| {
                if let Some(item) = Path::parse(path) {
                    out.extend(copies.iter().map(|copy| copy.join(&item)));
                }
                path.to_owned()
            });
        }
    }
    out
}

/// Which results somebody wants solved now. The others are asked for by the build.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Solve {
    pub place: Option<Wanted>,
    pub route: Option<Wanted>,
    /// The symbols on the sheets of the schematic.
    pub arrange: Option<Wanted>,
    /// Whether to solve from nothing beside it and say what the pinned results cost more.
    pub gap: bool,
    /// The numbers of the parts and the marks of the boards.
    pub designators: Option<Wanted>,
    /// How many boards lie on a panel and where its tabs are.
    pub panel: Option<Wanted>,
    /// Shows what is pinned and stated: routing nobody asked for is not solved, not even where nothing is pinned.
    pub read: bool,
}

/// How somebody wants a result solved.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Wanted {
    /// As if nothing had been pinned.
    pub fresh: bool,
    /// The parts to place, the nets to route; all without one.
    pub only: BTreeSet<String>,
}

impl Wanted {
    /// What it asks a solver for; `items` turns the names it has into those of the solver.
    pub fn ask(this: Option<&Wanted>, items: impl FnOnce(&BTreeSet<String>) -> BTreeSet<String>) -> Ask {
        let Some(wanted) = this else { return Ask::Build };
        let bounds = match wanted.only.is_empty() {
            true => Bounds::All,
            false => Bounds::Only(items(&wanted.only)),
        };
        match wanted.fresh {
            true => Ask::Fresh(bounds),
            false => Ask::Solve(bounds),
        }
    }
}

/// The pins a board is laid out from, and who asks.
#[derive(Clone, Copy, Debug)]
pub struct FromPins<'a> {
    pub place: Option<&'a PinFile>,
    pub route: Option<&'a PinFile>,
    /// [`crate::solver::pins::user`].
    pub user: &'a str,
    /// Only what is pinned for exactly this design counts.
    pub frozen: bool,
    /// What is pinned stays; what never was may be solved.
    pub keeps_geometry: bool,
    pub solve: &'a Solve,
}

/// How one result came about, without the result.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub solver: &'static str,
    pub state: State,
    /// How many items the result has.
    pub items: usize,
    /// What it breaks; of a stale one, what no longer fits.
    pub conflicts: Vec<Conflict>,
    /// The items that say themselves that they are unsolved.
    pub unsolved: Vec<Conflict>,
    pub derivation: Vec<String>,
    /// The items that differ from what was pinned.
    pub changed: BTreeSet<String>,
    /// The pin file with this result; `None` where it says so already, or where nothing is to be pinned.
    pub file: Option<PinFile>,
    pub gap: Option<Gap>,
}

/// A board with what its pins say.
#[derive(Clone, Debug)]
pub struct PinnedBoard {
    pub board: Board,
    /// What hangs together on the nets with a zone.
    pub joins: Found,
    pub solution: LayoutSolution,
    pub place: Outcome,
    pub route: Outcome,
}

/// Who asks for one result, and how.
#[derive(Clone, Copy, Debug)]
pub struct Asker<'a> {
    /// [`crate::solver::pins::user`].
    pub user: &'a str,
    /// Nothing is solved again.
    pub frozen: bool,
    /// Whether to solve from nothing beside it.
    pub gap: bool,
}

/// [`FromPins::none`] asks for nothing.
static BUILD: Solve = Solve {
    place: None,
    route: None,
    arrange: None,
    gap: false,
    designators: None,
    panel: None,
    read: false,
};

impl<'a> FromPins<'a> {
    /// Of a design that can have no pins. Everything is solved: what waits for a pin would wait for ever.
    pub fn none() -> FromPins<'a> {
        FromPins {
            place: None,
            route: None,
            user: "",
            frozen: false,
            keeps_geometry: false,
            solve: &BUILD,
        }
    }
    fn asker(&self, file: Option<&PinFile>) -> Asker<'a> {
        Asker {
            user: self.user,
            frozen: self.frozen || self.keeps_geometry && file.is_some(),
            gap: self.solve.gap,
        }
    }
}
/// What a request comes to: the answer for the board, the outcome for people.
pub fn outcome<S: Solver>(
    solver: &S,
    input: &S::Input<'_>,
    file: Option<&PinFile>,
    ask: &Ask,
    asker: Asker<'_>,
) -> (Answer<S::Item>, Outcome) {
    let request = Request {
        user: asker.user,
        ask,
        frozen: asker.frozen,
        budget: Budget::default(),
    };
    let answer = run(solver, input, file, request);
    let conflicts = match answer.state {
        State::Stale => solver.verify(input, &answer.result),
        _ => answer.conflicts.clone(),
    };
    let next = answer.pinned(file, S::ID, asker.user);
    let told = Outcome {
        solver: S::ID.name,
        state: answer.state,
        items: answer.result.items.len(),
        conflicts,
        unsolved: answer
            .result
            .items
            .iter()
            .filter_map(|(item, pin)| {
                Some(Conflict {
                    item: item.clone(),
                    why: pin.unsolved.clone()?,
                })
            })
            .collect(),
        derivation: answer.derivation.clone(),
        changed: answer.changed.clone(),
        // A board where nothing is left to a solver has no pins, only whoever had some gives them up.
        file: next.filter(|_| file.is_some() || !answer.result.items.is_empty()),
        gap: asker
            .gap
            .then(|| gap(solver, input, &answer.result, request.budget)),
    };
    (answer, told)
}

/// Where the parts of [`layout_design`] lie, without wires.
pub fn placements(
    design: &Design,
    placed: &BTreeMap<Path, Placed>,
    layout: &BoardLayout,
    affinities: &[Affinity],
    setup: &BoardSetup,
    from: &FromPins<'_>,
) -> Placements {
    let footprints = &setup.footprints;
    let input = PlaceInput {
        design,
        placed,
        layout,
        affinities,
        footprints,
        options: &crate::board::affinity::place_options(design, affinities, footprints),
    };
    let ask = Wanted::ask(from.solve.place.as_ref(), Clone::clone);
    let (spots, _) = outcome::<PlaceSolver>(&PlaceSolver, &input, from.place, &ask, from.asker(from.place));
    place::place(&input, &spots.result).placements
}
/// The board of a design with its open positions and automatic wires from the pins, those that are there and those a
/// solver finds now by the policy of its run class. `cache` changes how fast, never what.
#[allow(clippy::too_many_arguments)]
pub fn layout_design(
    design: &Design,
    placed: &BTreeMap<Path, Placed>,
    layout: &BoardLayout,
    affinities: &[Affinity],
    setup: &BoardSetup,
    cache: &mut LayoutCache,
    from: &FromPins<'_>,
) -> PinnedBoard {
    let footprints = &setup.footprints;
    let options = crate::board::affinity::place_options(design, affinities, footprints);
    let input = PlaceInput {
        design,
        placed,
        layout,
        affinities,
        footprints,
        options: &options,
    };
    let ask = Wanted::ask(from.solve.place.as_ref(), Clone::clone);
    let (spots, place) =
        outcome::<PlaceSolver>(&PlaceSolver, &input, from.place, &ask, from.asker(from.place));
    let place::Arranged {
        placements,
        mut solution,
        loose,
    } = place::place(&input, &spots.result);

    let mut bare = Board {
        outline: outline_of(design, layout, &placements, footprints),
        stackup: setup.stackup.clone(),
        regions: setup.regions.clone(),
        placements,
        copper: Vec::new(),
        vias: Vec::new(),
        markings: Vec::new(),
        untuned: Default::default(),
        legends: Vec::new(),
        scores: scores_of(layout),
        distances: None,
        silk_gaps: BTreeMap::new(),
    };
    // Stated copper is there before the first wire, which keeps clear of it or joins it.
    let drawn = zap_geom::board::artwork(&layout.artwork, design, &bare);
    bare.markings = drawn.markings;
    bare.copper = drawn.copper;
    solution.diagnostics.extend(drawn.diagnostics);
    let router = MemoRouter {
        grid: GridRouter::default(),
        memo: RefCell::new(std::mem::take(&mut cache.route)),
    };
    let pours = RefCell::new(std::mem::take(&mut cache.pour));
    let route_options = RouteOptions {
        rules: setup.rules.clone(),
        fan_out: true,
        ..RouteOptions::from_place(&options)
    };
    let input = RouteInput {
        design,
        board: &bare,
        layout,
        footprints,
        options: &route_options,
        router: &router,
        pour_width: setup.pour_width,
        pours: &pours,
    };
    let ask = match &from.solve.route {
        None if from.solve.read => Ask::Read,
        wanted => Wanted::ask(wanted.as_ref(), |nets| {
            wires::items_of(design, layout, footprints, nets)
        }),
    };
    let (found, mut route) =
        outcome::<RouteSolver>(&RouteSolver, &input, from.route, &ask, from.asker(from.route));
    let (mut board, laid) = wires::lay(&input, &found.result);
    cache.route = router.memo.into_inner();
    cache.route.sweep();
    cache.pour = pours.into_inner();
    cache.pour.sweep();

    solution.diagnostics.extend(laid.poured);
    // Nobody stated where it lies, but the lock does.
    let pinned = matches!(place.state, State::Reused | State::Stale);
    solution.diagnostics.extend(loose.into_iter().filter(|d| {
        let pin = d.path.as_ref().and_then(|path| spots.result.items.get(path));
        !(pinned && pin.is_some_and(|pin| pin.result.is_some()))
    }));
    solution.diagnostics.extend(laid.routed);
    solution.placements = board.placements.clone();
    finish(design, &mut board, &mut solution, setup, &mut cache.silk);
    cache.silk.sweep();
    drop_joined(&mut route.unsolved, design, &board, footprints);
    PinnedBoard {
        board,
        joins: laid.joins,
        solution,
        place,
        route,
    }
}

/// Takes the wires out of `open` whose two pins are joined all the same, by a plane or by way of other wires. The pin
/// still says that the wire found no way.
fn drop_joined(open: &mut Vec<Conflict>, design: &Design, board: &Board, footprints: &Footprints) {
    if open.is_empty() {
        return;
    }
    let groups = copper_groups(design, board, footprints);
    open.retain(|wire| {
        let ends = wire.item.split_once(TO);
        let ends = ends.and_then(|(a, b)| Some((Terminal::parse(a)?, Terminal::parse(b)?)));
        let Some((a, b)) = ends else { return true };
        let joined = |g: &Group| g.terminals.contains(&a) && g.terminals.contains(&b);
        !groups.values().flatten().any(joined)
    });
}
