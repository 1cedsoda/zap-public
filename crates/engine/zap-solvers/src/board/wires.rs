//! Routing on the solver contract ([`crate::solver`]): the copper nobody drew, one item per wire.
//!
//! | Item | What it is |
//! | --- | --- |
//! | `u1.vdd -> c1.a` | a link of `route(..)` between two pins |
//! | `u1.vcc#1 -> u1.vcc#10` | the same where a pin has several pads: each is an end of its own |
//! | `usb_dp: a -> b` | an automatic span of a track, between two of its nodes |
//! | `usb: 0` | an automatic piece of a bundle's centre line |
//! | `fan c1.b`, `join a -> b` | for a net with a zone: a stub with a via beside a pin, a link between two pieces |
//!
//! Tracks and zones a person wrote are input: no pass moves them. The board is always laid from the items ([`lay`]), so
//! what is pinned is what is drawn. Pours follow from the copper and are not pinned.

use std::cell::RefCell;
use std::collections::BTreeSet;

use zap_base::num::Nm;
use zap_geom::board::fingerprint::Fingerprint;
use zap_geom::board::footprint::{Footprints, resolve};
use zap_geom::board::joins::Terminal;
use zap_geom::board::relation::Judge;
use zap_geom::board::zones::PourCache;
use zap_geom::board::{Board, Placements};
use zap_geom::footprint::PadKind;
use zap_model::{BoardLayout, Design, Path};

use crate::board::copies::{Copies, in_first, way};
use crate::board::layout::is_part;
use crate::board::tracks::{self, Keep, Mode, RouteOptions, Wire};
use crate::board::view::{LaidCopper, lay_copper};
use crate::route::Router;
use crate::solver::{
    Bounds, Budget, Conflict, Measure, Objective, Pin, Pins, RunClass, Solved, Solver, SolverId,
};

#[cfg(test)]
mod tests;

/// Everything routing reads.
#[derive(Clone, Copy)]
pub struct RouteInput<'a> {
    pub design: &'a Design,
    /// The parts in place, the outline and the copper the source draws, without wires and pours.
    pub board: &'a Board,
    pub layout: &'a BoardLayout,
    pub footprints: &'a Footprints,
    pub options: &'a RouteOptions,
    pub router: &'a dyn Router,
    /// The narrowest copper of a pour. No wire is made for it, so pins do not go stale by it.
    pub pour_width: Nm,
    /// Speed, never another result.
    pub pours: &'a RefCell<PourCache>,
}

impl std::fmt::Debug for RouteInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RouteInput").finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RouteSolver;

fn pass<'p>(input: &RouteInput<'_>, previous: Option<&'p Pins<Wire>>, mode: Mode) -> (Board, LaidCopper<'p>) {
    let mut board = input.board.clone();
    let laid = lay_copper(
        input.design,
        &mut board,
        input.layout,
        input.footprints,
        input.options,
        input.router,
        input.pour_width,
        &mut input.pours.borrow_mut(),
        Some(Keep::new(previous, mode)),
    );
    (board, laid)
}

/// The board with the wires of `pins` and the pours around them, and what laying them said (of the zones, of the
/// wires).
pub(crate) fn lay<'p>(input: &RouteInput<'_>, pins: &'p Pins<Wire>) -> (Board, LaidCopper<'p>) {
    pass(input, Some(pins), Mode::Lay)
}

/// The items a request to route `nets` alone may change.
pub fn items_of(
    design: &Design,
    layout: &BoardLayout,
    footprints: &Footprints,
    nets: &BTreeSet<String>,
) -> BTreeSet<String> {
    tracks::wires_of(design, layout, footprints, nets)
}

/// The name of an item with each path in it as `now` gives it.
pub(super) fn rename(item: &str, mut now: impl FnMut(&str) -> String) -> String {
    // The number of a pad stays behind its pin.
    let mut now = |text: &str| match Terminal::parse(text) {
        Some(end) if end.pad.is_some() => {
            let pad = text
                .strip_prefix(&end.pin.to_string())
                .unwrap_or_default()
                .to_owned();
            format!("{}{pad}", now(&end.pin.to_string()))
        }
        _ => now(text),
    };
    let kinds = [tracks::FAN, tracks::JOIN];
    let kind = kinds.into_iter().find(|k| item.starts_with(k)).unwrap_or("");
    let name = item.strip_prefix(kind).unwrap_or(item);
    // A key in a path may read like a separator: what is before a real one is a path.
    let split = |text: &str, by: &str| -> Option<(String, String)> {
        text.match_indices(by)
            .filter_map(|(at, _)| Some((text.get(..at)?, text.get(at + by.len()..)?)))
            .find(|(first, _)| Terminal::parse(first).is_some())
            .map(|(first, rest)| (first.to_owned(), rest.to_owned()))
    };
    if let Some((track, piece)) = split(name, ": ") {
        // A node is called like its pad, or has a name within the track.
        let mut node = |node: &str| match Path::parse(node) {
            Some(path) if path.segments().len() > 1 => now(node),
            _ => node.to_owned(),
        };
        let piece = match split(&piece, tracks::TO) {
            Some((a, b)) => format!("{}{}{}", node(&a), tracks::TO, node(&b)),
            None => piece,
        };
        return format!("{}: {piece}", now(&track));
    }
    match split(name, tracks::TO) {
        Some((a, b)) => format!("{kind}{}{}{}", now(&a), tracks::TO, now(&b)),
        None => format!("{kind}{}", now(name)),
    }
}
/// The kinds of items that exist because of the pours, not because a statement asks for them.
fn is_extra(name: &str) -> bool {
    name.starts_with(tracks::FAN) || name.starts_with(tracks::JOIN)
}

/// How many wires are missing that nothing else can make up for.
fn open(pins: &Pins<Wire>) -> usize {
    pins.items.values().filter(|p| p.result.is_none()).count()
}

/// `found` with the new wires inside the copies of a module as the first instance has them; `None` where they are so
/// already. What was pinned before stays.
fn like_the_first(
    input: &RouteInput<'_>,
    found: &Pins<Wire>,
    previous: Option<&Pins<Wire>>,
    bounds: &Bounds,
) -> Option<Pins<Wire>> {
    let placements = &input.board.placements;
    let copies = Copies::of(input.design, placements);
    if copies.is_empty() {
        return None;
    }
    let mut out = found.clone();
    let mut changed = false;
    for (name, pin) in &found.items {
        let before = previous.and_then(|p| p.items.get(name));
        if !bounds.allows(name) || before.is_some_and(|b| b.asked == pin.asked && b.result.is_some()) {
            continue;
        }
        let mut paths = Vec::new();
        rename(name, |path| {
            paths.extend(Path::parse(path));
            path.to_owned()
        });
        let Some((copy, first)) = copies.around(&paths) else {
            continue;
        };
        let theirs = rename(name, |path| {
            let there = Path::parse(path).and_then(|p| in_first(&p, copy, first));
            there.map_or_else(|| path.to_owned(), |p| p.to_string())
        });
        let wire = found.items.get(&theirs).and_then(|p| p.result.as_ref());
        let like = wire.and_then(|wire| wire.carried(&way(placements, first, copy)?));
        if let Some(like) = like.filter(|like| pin.result.as_ref() != Some(like))
            && let Some(pin) = out.items.get_mut(name)
        {
            *pin = Pin::solved(pin.asked.clone(), like);
            changed = true;
        }
    }
    changed.then_some(out)
}
impl Solver for RouteSolver {
    const ID: SolverId = SolverId {
        name: "route",
        version: 2,
    };
    const CLASS: RunClass = RunClass::Explicit;
    type Input<'a> = RouteInput<'a>;
    type Item = Wire;

    fn is_idle(&self, input: &RouteInput<'_>) -> bool {
        !tracks::asks_for_wires(input.layout)
    }

    fn inputs(&self, input: &RouteInput<'_>) -> Fingerprint {
        let mut read = Fingerprint::new();
        let placements: &Placements = &input.board.placements;
        let mut has_bare_hole = false;
        for path in input
            .design
            .instances()
            .keys()
            .filter(|p| is_part(input.design, p))
        {
            let part = resolve(input.design, path, input.footprints);
            let mut pads = part.footprint.pads.iter();
            has_bare_hole |= pads.any(|p| matches!(p.kind, PadKind::Hole(_)));
            read.part(path.to_string().as_bytes())
                .debug(&part.footprint.pads)
                .debug(&part.pins)
                .debug(&placements.world(path).map(|w| (w.frame, w.side)));
        }
        let netlist = input.design.netlist();
        for net in netlist.nets() {
            read.debug(&(&net.name, &net.pins))
                .debug(&tracks::net_current(input.design, &net.members));
        }
        let l = input.layout;
        // Not `tunes`, nor of `track_relations` those the search does not keep: a wire is pinned without lobes and with its
        // corners; both are changed on every build.
        let drawn = input.board.copper.iter();
        let drawn: Vec<_> = drawn.map(|c| (c.layer, &c.net, &c.geometry)).collect();
        read.debug(&input.board.outline)
            .debug(&input.board.stackup)
            .debug(&input.board.regions)
            .debug(&l.tracks)
            .debug(&l.bundles)
            .debug(&l.zones)
            .debug(&l.keepouts)
            .debug(&drawn)
            .debug(&l.autoroutes)
            .debug(input.options);
        // Only where a wire may come closer to such a hole by its clearance, so that others stay pinned.
        let rules = &input.options.rules;
        let stated = l.tracks.iter().filter_map(|t| t.clearance);
        let stated = stated.chain(l.autoroutes.iter().filter_map(|r| r.clearance));
        let least = stated.fold(rules.clearance, Nm::min);
        if has_bare_hole && least < rules.bare_hole {
            read.debug(&rules.bare_hole);
        }
        for relation in l.track_relations.iter().filter(|r| r.rule.is_searched()) {
            read.debug(&(&relation.rule, &relation.between, &relation.within))
                .debug(&placements.frame(&relation.scope));
        }
        // What the places above say of the area of a zone around parts, with their courtyards.
        let judge = Judge::new(input.design, input.footprints, placements);
        for zone in l.zones.iter().filter(|z| !z.shape.follows().is_empty()) {
            read.debug(&judge.area(&zone.shape, &zone.instance));
        }
        // The frames of the modules whose tracks and areas are stated in them.
        let of_tracks = l.tracks.iter().map(|t| &t.instance);
        let of_areas = l.zones.iter().map(|z| &z.instance);
        let of_areas = of_areas.chain(l.keepouts.iter().map(|k| &k.instance));
        for module in of_tracks.chain(of_areas) {
            read.debug(&placements.frame(module));
        }
        read
    }

    fn objective(&self, _: &RouteInput<'_>) -> Objective {
        Objective {
            wishes: [("every wire", 100), ("short", 10), ("few vias", 1)]
                .map(|(name, weight)| (name.to_owned(), weight))
                .into(),
            rate: None,
        }
    }

    fn solve(
        &self,
        input: &RouteInput<'_>,
        previous: Option<&Pins<Wire>>,
        _: &Objective,
        bounds: &Bounds,
        budget: Budget,
    ) -> Solved<Wire> {
        let solve = |previous: Option<&Pins<Wire>>| -> Solved<Wire> {
            let mode = Mode::Solve {
                bounds: bounds.clone(),
                rounds: budget.rounds,
            };
            let keep = pass(input, previous, mode).1.keep;
            keep.map_or_else(
                || Solved {
                    result: Pins::default(),
                    derivation: Vec::new(),
                },
                |k| Solved {
                    result: k.found,
                    derivation: k.derivation,
                },
            )
        };
        let mut solved = solve(previous);
        // What a pour needed may stand in the way of a link now; without it the pours find their own way again.
        if let Some(previous) =
            previous.filter(|p| *bounds == Bounds::All && p.items.keys().any(|n| is_extra(n)))
            && open(&solved.result) > open(previous)
        {
            let mut bare = previous.clone();
            bare.items.retain(|name, _| !is_extra(name));
            let other = solve(Some(&bare));
            if open(&other.result) < open(&solved.result) {
                solved = other;
                solved.derivation.push("fanned the zones out again".to_owned());
            }
        }
        // A pad no pour reaches and no link found a way to any more, past the wires laid before the pours: its link is
        // routed with them.
        if *bounds == Bounds::All {
            let mut seed = solved.result.clone();
            seed.items.retain(|name, _| !is_extra(name));
            let kept = seed.items.len();
            let stranded = solved.result.items.iter().filter(|(_, p)| p.result.is_none());
            seed.items.extend(
                stranded
                    .filter_map(|(name, p)| Some((name.strip_prefix(tracks::JOIN)?.to_owned(), p.clone()))),
            );
            if seed.items.len() > kept {
                let other = solve(Some(&seed));
                if open(&other.result) < open(&solved.result) {
                    solved = other;
                    solved
                        .derivation
                        .push("routed what the pours left apart with the other wires".to_owned());
                }
            }
        }
        if let Some(seed) = like_the_first(input, &solved.result, previous, bounds) {
            let other = solve(Some(&seed));
            if open(&other.result) <= open(&solved.result) {
                solved = other;
                solved
                    .derivation
                    .push("the copies of a module start from the wires of the first".to_owned());
            }
        }
        // Items outside the bounds that belong to nothing any more are nobody's to remove but the next full solve's.
        if let (Bounds::Only(_), Some(previous)) = (bounds, previous) {
            for (name, pin) in previous.items.iter().filter(|(name, _)| !bounds.allows(name)) {
                solved
                    .result
                    .items
                    .entry(name.clone())
                    .or_insert_with(|| pin.clone());
            }
        }
        solved
    }

    fn verify(&self, input: &RouteInput<'_>, result: &Pins<Wire>) -> Vec<Conflict> {
        pass(input, Some(result), Mode::Check)
            .1
            .keep
            .map_or_else(Vec::new, |k| k.conflicts)
    }

    fn measure(&self, _: &RouteInput<'_>, result: &Pins<Wire>) -> Measure {
        let share = |part: f64, of: f64| -> u32 {
            let value = if of > 0.0 { 1000.0 * part / of } else { 1000.0 };
            let value = zap_base::num::round::round_f64_to_i64(value).unwrap_or(0);
            u32::try_from(value).unwrap_or(0).min(1000)
        };
        let count = |n: usize| u32::try_from(n).map_or(f64::MAX, f64::from);
        let wires: Vec<&Wire> = result.results().map(|(_, w)| w).collect();
        let (mut direct, mut length) = (0.0, 0.0);
        for wire in &wires {
            direct += wire.direct();
            length += wire.length();
        }
        let vias: usize = wires.iter().map(|w| w.vias()).sum();
        Measure {
            cost: None,
            scores: [
                ("every wire", share(count(wires.len()), count(result.items.len()))),
                ("short", share(direct, length)),
                ("few vias", share(count(wires.len()), count(wires.len() + vias))),
            ]
            .map(|(name, score)| (name.to_owned(), score))
            .into(),
        }
    }
}
