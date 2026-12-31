//! Placement on the solver contract ([`crate::solver`]): where the parts lie whose position nobody states, one item per
//! part, in the frame of what contains it.
//!
//! Two kinds of parts have one: those a rule places or moves ([`solve_layout`]), and the *loose* ones no statement
//! mentions, which go beside the others ([`auto_place`]), or inside the outline where one is stated ([`attach::inside`]). A part whose own rules did not change stays where it is, and so
//! does one that another version of the solver placed, as long as the rules hold. If
//! the rules cannot hold that way, the parts of the broken rules are let go, then those that share a rule with them, and
//! so on; a loose part goes elsewhere only when something else needs its place.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use zap_base::diag::Diagnostic;
use zap_base::num::{Decimal, Nm, Point2};
use zap_geom::board::fingerprint::Fingerprint;
use zap_geom::board::footprint::{Footprints, resolve};
use zap_geom::board::relation::Judge;
use zap_geom::board::{Placement, Placements};
use zap_geom::layers::Side;
use zap_geom::solve::codes::CONFLICT;
use zap_model::{Affinity, BoardLayout, Design, Path, Placed};

use crate::board::copies::{Copies, in_first};
use crate::board::layout::{Broken, anchor_text, broken, in_the_way, is_part, mm, rule_text, solve_layout};
use crate::board::view::{auto_place, auto_placed};
use crate::board::{LayoutSolution, PlaceOptions, SoftTerm};
use crate::solver::{
    Bounds, Budget, Conflict, Measure, Objective, Pin, Pins, RunClass, Solved, Solver, SolverId,
};

mod attach;
#[cfg(test)]
mod tests;

/// Everything placement reads.
#[derive(Clone, Copy, Debug)]
pub struct PlaceInput<'a> {
    pub design: &'a Design,
    pub placed: &'a BTreeMap<Path, Placed>,
    pub layout: &'a BoardLayout,
    pub affinities: &'a [Affinity],
    pub footprints: &'a Footprints,
    /// The affinities as objectives ([`crate::board::affinity::place_options`]).
    pub options: &'a PlaceOptions,
}

/// A position as the lock writes it: `12.5mm, 3mm`, exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Spot(pub Point2);

impl From<Spot> for String {
    fn from(spot: Spot) -> String {
        format!("{}, {}", mm(spot.0.x), mm(spot.0.y))
    }
}

impl TryFrom<String> for Spot {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Spot, &'static str> {
        let length = |text: &str| -> Option<Nm> {
            let value = Decimal::parse(text.trim().strip_suffix("mm")?).ok()?;
            Some(Nm(i64::try_from(value.to_scaled_i128(6)?).ok()?))
        };
        text.split_once(',')
            .and_then(|(x, y)| Some(Spot(Point2::new(length(x)?, length(y)?))))
            .ok_or("a position is written `12.5mm, 3mm`")
    }
}

/// A part whose position the solver chooses.
struct Wanted {
    /// A hash of what the design asks of this part alone.
    asked: String,
    /// A rule places it or may move it.
    ruled: bool,
}

/// Where the parts lie, and what the statements say to that.
#[derive(Clone, Debug)]
pub struct Arranged {
    pub placements: Placements,
    pub solution: LayoutSolution,
    /// A warning for each part no statement places.
    pub loose: Vec<Diagnostic>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PlaceSolver;

/// The parts with an item, by path.
fn wanted(input: &PlaceInput<'_>) -> BTreeMap<Path, Wanted> {
    let stated = Placements::from_placed(input.placed);
    let mut rules: BTreeMap<&Path, Vec<String>> = BTreeMap::new();
    for constraint in &input.layout.constraints {
        for path in constraint.rule.movable() {
            rules.entry(path).or_default().push(rule_text(&constraint.rule));
        }
    }
    let mut pulls: BTreeMap<&Path, Vec<String>> = BTreeMap::new();
    for SoftTerm::Attract { a, b, weight } in &input.options.soft {
        let text = format!("{} ~ {} {weight}", anchor_text(a), anchor_text(b));
        for end in [a, b] {
            pulls.entry(end.instance()).or_default().push(text.clone());
        }
    }
    for (kind, ends) in [("+", &input.options.gather), ("-", &input.options.repel)] {
        for (a, b) in ends {
            let text = format!("{} {kind} {}", anchor_text(a), anchor_text(b));
            for end in [a, b] {
                pulls.entry(end.instance()).or_default().push(text.clone());
            }
        }
    }
    for (implied, _) in &input.layout.implied {
        for path in implied.rule.movable() {
            pulls.entry(path).or_default().push(rule_text(&implied.rule));
        }
    }
    let mut out = BTreeMap::new();
    for path in input
        .design
        .instances()
        .keys()
        .filter(|p| is_part(input.design, p))
    {
        // A stated position is source: no solver moves it.
        if stated.world(path).is_some() {
            continue;
        }
        let ruled = rules.contains_key(path);
        let mut asked = Fingerprint::new();
        let footprint = resolve(input.design, path, input.footprints);
        asked
            .debug(&footprint.footprint.courtyard)
            .debug(&input.layout.poses.get(path));
        for texts in [rules.get(path), pulls.get(path)] {
            let mut texts = texts.cloned().unwrap_or_default();
            texts.sort();
            asked.debug(&texts);
        }
        let asked = format!("{:016x}", asked.finish() >> 64);
        out.insert(path.clone(), Wanted { asked, ruled });
    }
    out
}

/// Lays the parts out from `spots`: a ruled part starts there and stays if it is `held`, a loose one stays unless
/// something lies on it (or it is `held`).
fn arrange(
    input: &PlaceInput<'_>,
    wanted: &BTreeMap<Path, Wanted>,
    spots: &BTreeMap<Path, Point2>,
    held: &BTreeSet<Path>,
) -> Arranged {
    let pose = |path: &Path, at: Point2| -> Placement {
        let mut placement = Placement::at(at);
        if let Some(pose) = input.layout.poses.get(path) {
            placement = placement.rotated(pose.rotation);
            if pose.bottom {
                placement = placement.on(Side::Bottom);
            }
        }
        placement
    };
    let stated = Placements::from_placed(input.placed);
    let mut previous = Placements::new();
    for (path, at) in spots {
        previous.place(path.clone(), pose(path, *at));
    }
    let options = PlaceOptions {
        held: held.iter().chain(input.placed.keys()).cloned().collect(),
        ..input.options.clone()
    };
    let solution = solve_layout(
        input.design,
        &stated,
        input.layout,
        input.footprints,
        Some(&previous),
        &options,
    );
    let mut placements = solution.placements.clone();
    let mut kept = BTreeSet::new();
    for (path, at) in spots {
        if wanted.get(path).is_some_and(|w| !w.ruled) && placements.get(path).is_none() {
            placements.place(path.clone(), pose(path, *at));
            kept.insert(path.clone());
        }
    }
    for path in in_the_way(input.design, &placements, input.footprints, &kept) {
        if !held.contains(&path) {
            placements.remove(&path);
            kept.remove(&path);
        }
    }
    for path in attach::outside(input, &placements, &kept) {
        if !held.contains(&path) {
            placements.remove(&path);
            kept.remove(&path);
        }
    }
    // One that lies where its purpose does not hold looks for another place.
    for (parts, _) in broken_purposes(input, &placements, &kept) {
        for path in parts.iter().filter(|p| !held.contains(*p)) {
            placements.remove(path);
            kept.remove(path);
        }
    }
    let open = wanted
        .iter()
        .filter(|(path, w)| !w.ruled && placements.get(path).is_none());
    let open: BTreeSet<Path> = open.map(|(path, _)| path.clone()).collect();
    let _ = attach::attach(input, &mut placements, &open, |path| pose(path, Point2::ORIGIN));
    attach::inside(input, &mut placements, &open, |path| pose(path, Point2::ORIGIN));
    kept.extend(open.into_iter().filter(|p| placements.get(p).is_some()));
    let mut loose: Vec<Diagnostic> = kept
        .iter()
        .filter_map(|path| auto_placed(input.design, &placements, path))
        .collect();
    loose.extend(auto_place(input.design, &mut placements, input.footprints));
    loose.sort_by(|a, b| a.path.cmp(&b.path));
    Arranged {
        placements,
        solution,
        loose,
    }
}

/// The bounds that purposes imply and `placements` break, with the parts of `loose` that could give way.
fn broken_purposes(input: &PlaceInput<'_>, placements: &Placements, loose: &BTreeSet<Path>) -> Vec<Broken> {
    let judge = Judge::new(input.design, input.footprints, placements);
    let mut out = Vec::new();
    for (constraint, _) in &input.layout.implied {
        let parts = constraint.rule.movable().into_iter();
        let parts: Vec<Path> = parts.filter(|p| loose.contains(*p)).take(1).cloned().collect();
        if !parts.is_empty() && judge.judge(constraint).is_some_and(|v| !v.holds) {
            out.push((parts, rule_text(&constraint.rule)));
        }
    }
    out
}

fn spots(pins: &Pins<Spot>) -> BTreeMap<Path, Point2> {
    pins.results()
        .filter_map(|(name, spot)| Some((Path::parse(name)?, spot.0)))
        .collect()
}

/// The board's placements with every solved part where `pins` has it: what every reader of the pinned result draws.
pub fn place(input: &PlaceInput<'_>, pins: &Pins<Spot>) -> Arranged {
    let spots = spots(pins);
    let held = spots.keys().cloned().collect();
    let mut arranged = arrange(input, &wanted(input), &spots, &held);
    drop_kept_rules(input, &mut arranged);
    arranged
}

/// Takes out the conflicts about rules that `arranged` keeps. The sketch takes a pad for the circle inside it, which is
/// stricter than the outline a rule is judged by, so between parts that do not move it can miss what holds.
fn drop_kept_rules(input: &PlaceInput<'_>, arranged: &mut Arranged) {
    let judge = Judge::new(input.design, input.footprints, &arranged.placements);
    let holds = |span| {
        let mut stated = input
            .layout
            .constraints
            .iter()
            .filter(|c| c.span == span)
            .peekable();
        // What is no relation, as the outline, has nobody else to judge it.
        stated.peek().is_some() && stated.all(|c| judge.judge(c).is_some_and(|v| v.holds))
    };
    arranged
        .solution
        .diagnostics
        .retain(|d| d.code != CONFLICT || !(holds(d.span) && d.labels.iter().all(|label| holds(label.span))));
    let left = arranged.solution.diagnostics.iter();
    arranged.solution.solved |= !left.into_iter().any(Diagnostic::is_error);
}

/// What is broken once every part lies where `placements` has it.
fn problems(input: &PlaceInput<'_>, wanted: &BTreeMap<Path, Wanted>, placements: &Placements) -> Vec<Broken> {
    let of = |ruled: bool| -> BTreeSet<Path> {
        let some = wanted.iter().filter(|(_, w)| w.ruled == ruled);
        some.map(|(path, _)| path.clone()).collect()
    };
    let mut out = broken(
        input.design,
        placements,
        input.layout,
        input.footprints,
        &of(true),
    );
    for path in in_the_way(input.design, placements, input.footprints, &of(false)) {
        let why = format!("{path} beside the other parts");
        out.push((vec![path], why));
    }
    out
}

/// The layout solved from nothing. Where the rules cannot all hold, the last one that is broken is left out until the
/// others do, so that one impossible wish spoils no other part.
fn anew(
    input: &PlaceInput<'_>,
    wanted: &BTreeMap<Path, Wanted>,
    budget: Budget,
) -> (Placements, Vec<Broken>) {
    let nothing = BTreeMap::new();
    let mut layout = input.layout.clone();
    let mut best: Option<(Placements, Vec<Broken>)> = None;
    for _ in 0..=budget.rounds {
        let part = PlaceInput {
            layout: &layout,
            ..*input
        };
        let arranged = arrange(&part, wanted, &nothing, &BTreeSet::new());
        let left = problems(&part, wanted, &arranged.placements);
        let broken = problems(input, wanted, &arranged.placements);
        if best.as_ref().is_none_or(|(_, b)| broken.len() < b.len()) {
            best = Some((arranged.placements, broken));
        }
        let last = layout
            .constraints
            .iter()
            .rposition(|c| left.iter().any(|(_, why)| *why == rule_text(&c.rule)));
        match last {
            Some(last) => layout.constraints.remove(last),
            None => break,
        };
    }
    best.unwrap_or_default()
}

/// The parts that share a rule with one of `free`.
fn neighbours(layout: &BoardLayout, free: &BTreeSet<Path>) -> BTreeSet<Path> {
    layout
        .constraints
        .iter()
        .map(|c| c.rule.movable())
        .filter(|parts| parts.iter().any(|p| free.contains(*p)))
        .flat_map(|parts| parts.into_iter().cloned())
        .collect()
}

impl PlaceSolver {
    fn pins(wanted: &BTreeMap<Path, Wanted>, placements: &Placements, broken: &[Broken]) -> Pins<Spot> {
        let mut why: BTreeMap<&Path, &str> = BTreeMap::new();
        for (parts, text) in broken {
            for path in parts {
                why.entry(path).or_insert(text);
            }
        }
        let items = wanted.iter().filter_map(|(path, w)| {
            let mut pin = Pin::solved(w.asked.clone(), Spot(placements.get(path)?.position));
            pin.unsolved = why.get(path).map(|s| (*s).to_owned());
            Some((path.to_string(), pin))
        });
        Pins {
            items: items.collect(),
            ..Pins::default()
        }
    }
}

/// `found` with the new places inside the copies of a module as the first instance has them, in the frame of the module;
/// `None` where they are so already. What was pinned before stays.
fn like_the_first(
    input: &PlaceInput<'_>,
    found: &Pins<Spot>,
    previous: Option<&Pins<Spot>>,
    bounds: &Bounds,
) -> Option<Pins<Spot>> {
    let copies = Copies::of(input.design, &Placements::from_placed(input.placed));
    let mut out = found.clone();
    for (name, pin) in &mut out.items {
        let before = previous.and_then(|p| p.items.get(name));
        if !bounds.allows(name) || before.is_some_and(|b| b.asked == pin.asked && b.result.is_some()) {
            continue;
        }
        let Some(path) = Path::parse(name) else { continue };
        let like = copies
            .around(std::slice::from_ref(&path))
            .and_then(|(copy, first)| in_first(&path, copy, first))
            .and_then(|there| found.items.get(&there.to_string())?.result);
        if like.is_some() && pin.result != like {
            pin.result = like;
            pin.unsolved = None;
        }
    }
    (out != *found).then_some(out)
}
impl Solver for PlaceSolver {
    const ID: SolverId = SolverId {
        name: "place",
        version: 2,
    };
    const CLASS: RunClass = RunClass::Background;
    type Input<'a> = PlaceInput<'a>;
    type Item = Spot;

    fn is_idle(&self, input: &PlaceInput<'_>) -> bool {
        let stated = Placements::from_placed(input.placed);
        let mut parts = input
            .design
            .instances()
            .keys()
            .filter(|p| is_part(input.design, p));
        parts.all(|path| stated.world(path).is_some())
    }

    fn inputs(&self, input: &PlaceInput<'_>) -> Fingerprint {
        let mut read = Fingerprint::new();
        for path in input
            .design
            .instances()
            .keys()
            .filter(|p| is_part(input.design, p))
        {
            let part = resolve(input.design, path, input.footprints);
            read.part(path.to_string().as_bytes())
                .debug(&part.footprint)
                .debug(&part.pins);
        }
        for net in input.design.netlist().nets() {
            read.debug(&net.pins);
        }
        read.debug(input.placed)
            .debug(&input.layout.constraints)
            .debug(&input.layout.poses)
            .debug(&input.layout.rooms)
            .debug(&input.layout.keepouts)
            .debug(&input.options.soft)
            .debug(&input.options.gather)
            .debug(&input.options.repel)
            .debug(&input.layout.implied);
        // An outline around the parts follows them.
        match &input.layout.outline {
            Some((zap_model::OutlineSpec::Fit { .. }, _)) | None => read.debug(&None::<()>),
            Some((outline, _)) => read.debug(outline),
        };
        read
    }

    fn objective(&self, input: &PlaceInput<'_>) -> Objective {
        Objective {
            wishes: (0..input.affinities.len())
                .map(|i| (format!("affinity {i}"), 1))
                .collect(),
            rate: None,
        }
    }

    fn solve(
        &self,
        input: &PlaceInput<'_>,
        previous: Option<&Pins<Spot>>,
        _: &Objective,
        bounds: &Bounds,
        budget: Budget,
    ) -> Solved<Spot> {
        let wanted = wanted(input);
        let solve = |previous: Option<&Pins<Spot>>| -> Solved<Spot> {
            let Some(previous) = previous else {
                let (placements, broken) = anew(input, &wanted, budget);
                return Solved {
                    result: PlaceSolver::pins(&wanted, &placements, &broken),
                    derivation: Vec::new(),
                };
            };
            let mut start = spots(previous);
            start.retain(|path, _| wanted.contains_key(path));
            let may_change = |path: &Path| bounds.allows(&path.to_string());
            let as_before = |path: &Path| {
                let before = previous.items.get(&path.to_string());
                before.is_some_and(|p| previous.older || wanted.get(path).is_some_and(|w| w.asked == p.asked))
            };
            let mut free: BTreeSet<Path> = wanted
                .keys()
                .filter(|p| !start.contains_key(*p) || (may_change(p) && !as_before(p)))
                .cloned()
                .collect();
            let mut derivation = Vec::new();
            let mut best: Option<(Placements, Vec<Broken>)> = None;
            for _ in 0..=budget.rounds {
                // A loose part nobody may move is held; the others make room by themselves.
                let held = start
                    .keys()
                    .filter(|p| !free.contains(*p))
                    .filter(|p| !may_change(p) || wanted.get(*p).is_some_and(|w| w.ruled))
                    .cloned()
                    .collect();
                let arranged = arrange(input, &wanted, &start, &held);
                let broken = problems(input, &wanted, &arranged.placements);
                let involved: BTreeSet<Path> = broken.iter().flat_map(|(parts, _)| parts.clone()).collect();
                let done = broken.is_empty();
                if best.as_ref().is_none_or(|(_, b)| broken.len() < b.len()) {
                    best = Some((arranged.placements, broken));
                }
                if done {
                    break;
                }
                let can_go = |parts: BTreeSet<Path>| -> BTreeSet<Path> {
                    parts
                        .into_iter()
                        .filter(|p| may_change(p) && held.contains(p))
                        .collect()
                };
                let mut more = can_go(involved);
                if more.is_empty() {
                    more = can_go(neighbours(input.layout, &free));
                }
                if more.is_empty() {
                    break;
                }
                let names: Vec<String> = more.iter().map(Path::to_string).collect();
                derivation.push(format!(
                    "the rules do not hold with {} in place",
                    names.join(", ")
                ));
                free.append(&mut more);
            }
            // Hard facts come before least change.
            if *bounds == Bounds::All && best.as_ref().is_none_or(|(_, b)| !b.is_empty()) {
                let (placements, broken) = anew(input, &wanted, budget);
                if best.as_ref().is_none_or(|(_, b)| broken.len() < b.len()) {
                    derivation.push("solved from nothing".to_owned());
                    best = Some((placements, broken));
                }
            }
            let (placements, broken) = best.unwrap_or_default();
            Solved {
                result: PlaceSolver::pins(&wanted, &placements, &broken),
                derivation,
            }
        };
        let solved = solve(previous);
        let Some(seed) = like_the_first(input, &solved.result, previous, bounds) else {
            return solved;
        };
        let broken = |s: &Solved<Spot>| s.result.items.values().filter(|p| p.unsolved.is_some()).count();
        let mut other = solve(Some(&seed));
        if broken(&other) > broken(&solved) {
            return solved;
        }
        let why = "the copies of a module start from the places of the first".to_owned();
        other.derivation.push(why);
        other
    }

    fn verify(&self, input: &PlaceInput<'_>, result: &Pins<Spot>) -> Vec<Conflict> {
        let wanted = wanted(input);
        let mut out = Vec::new();
        for path in wanted.keys().map(Path::to_string) {
            if result.items.get(&path).is_none_or(|p| p.result.is_none()) {
                out.push(Conflict {
                    item: path,
                    why: "it has no position".to_owned(),
                });
            }
        }
        let unsolved = |item: &String| result.items.get(item).is_some_and(|p| p.unsolved.is_some());
        for (parts, why) in problems(input, &wanted, &place(input, result).placements) {
            let items = parts.iter().map(Path::to_string).filter(|item| !unsolved(item));
            out.extend(items.map(|item| Conflict {
                item,
                why: why.clone(),
            }));
        }
        out
    }

    fn follow(&self, input: &PlaceInput<'_>, previous: &Pins<Spot>) -> Pins<Spot> {
        let wanted = wanted(input);
        let mut left = previous.clone();
        left.items
            .retain(|name, _| Path::parse(name).is_some_and(|p| wanted.contains_key(&p)));
        left
    }

    fn measure(&self, input: &PlaceInput<'_>, result: &Pins<Spot>) -> Measure {
        let placements = place(input, result).placements;
        let found = zap_geom::board::affinity::evaluate(
            input.design,
            input.affinities,
            &placements,
            input.footprints,
        );
        let points = |score: f64| {
            let of_thousand = zap_base::num::round::round_f64_to_i64(score * 1000.0).unwrap_or(0);
            u32::try_from(of_thousand).unwrap_or(0)
        };
        Measure {
            cost: None,
            scores: found
                .iter()
                .filter_map(|s| Some((format!("affinity {}", s.index), points(s.score?))))
                .collect(),
        }
    }
}
