//! The panel solver (spec section 12.11): how many boards of which design lie on a panel, how they are turned, and where
//! the tabs between them are. It sees the finished boards; [`compose()`] puts them together.
//!
//! Items: `array` with its columns and rows, `turn 0` for each design in degrees, and `column 0` and `row 0` with the
//! middles of the tabs along the edges there, from the lower left corner of the cells. The rest of a [`PanelPlan`]
//! follows from them.

use std::collections::BTreeMap;

use zap_base::num::{Angle, Nm, Point2};
use zap_geom::board::fingerprint::Fingerprint;
use zap_geom::board::relation::mm;
use zap_geom::poly::Shape;
use zap_model::{PanelBoard, PanelLimits, PanelPlan, PanelRules, PanelTab};

use crate::solver::{
    Bounds, Budget, Conflict, Measure, Objective, Pin, Pins, RunClass, Solved, Solver, SolverId,
};

mod compose;
#[cfg(test)]
mod tests;

pub use compose::{Laid, compose};

const MM: i64 = 1_000_000;
/// Between a part that reaches over the edge of its board and what is beside it.
const BESIDE: i64 = MM / 2;
/// The steps in which a tab is moved along an edge.
const STEP: i64 = MM / 2;
/// The most columns and rows the solver tries.
const MOST: i64 = 60;
/// The most designs it turns independently.
const MOST_TURNED: usize = 6;
/// The least edge a board hangs on at a V-score (JLCPCB).
const SCORED_EDGE: i64 = 3 * MM;

/// Lower left and upper right corner.
type Box2 = (Point2, Point2);

/// A finished board, as far as its place on a panel depends on it.
#[derive(Clone, Debug)]
pub struct BoardShape {
    /// The outline without cutouts.
    pub outline: Vec<Point2>,
    /// The bodies and lands of its parts, which may reach over its edge.
    pub parts: Vec<Box2>,
    /// What copper lies near its edge.
    pub copper: Vec<Box2>,
}

#[derive(Clone, Debug)]
pub struct PanelInput {
    pub designs: Vec<BoardShape>,
    pub array: Option<(i64, i64)>,
    pub score: bool,
    pub most: Option<i64>,
    /// Of the boards.
    pub thickness: Nm,
    pub rules: PanelRules,
    pub limits: PanelLimits,
}

/// A design as it lies on the panel, with the lower left corner of its outline at the origin.
struct Turned {
    size: [i64; 2],
    /// Where the origin of the board is.
    origin: Point2,
    outline: Vec<Point2>,
    /// How far parts reach over the edge: left and lower, right and upper.
    over: [[i64; 2]; 2],
    /// What a break line keeps away from, and how far.
    near: Vec<(Box2, i64)>,
}

impl Turned {
    fn new(of: &BoardShape, degrees: i64, limits: &PanelLimits) -> Turned {
        let turn = |p: Point2| match degrees {
            90 => Point2::new(Nm(-p.y.0), p.x),
            _ => p,
        };
        let turned: Vec<Point2> = of.outline.iter().map(|p| turn(*p)).collect();
        let (min, max) = corners(&turned).unwrap_or((Point2::ORIGIN, Point2::ORIGIN));
        let shift = |p: Point2| point(p.x.0 - min.x.0, p.y.0 - min.y.0);
        let moved = |b: &Box2| {
            let ends = [shift(turn(b.0)), shift(turn(b.1))];
            corners(&ends).unwrap_or((ends[0], ends[1]))
        };
        let size = [max.x.0 - min.x.0, max.y.0 - min.y.0];
        let parts: Vec<Box2> = of.parts.iter().map(moved).collect();
        let mut over = [[0; 2]; 2];
        for (low, high) in &parts {
            for axis in 0..2 {
                over[0][axis] = over[0][axis].max(-along(*low, axis));
                over[1][axis] = over[1][axis].max(along(*high, axis) - size[axis]);
            }
        }
        let near = parts.into_iter().map(|b| (b, limits.part_to_break.0));
        let copper = of.copper.iter().map(|b| (moved(b), limits.copper_to_break.0));
        Turned {
            size,
            origin: shift(Point2::ORIGIN),
            outline: turned.into_iter().map(shift).collect(),
            over,
            near: near.chain(copper).collect(),
        }
    }

    /// Where the outline ends in the direction of `axis` at `at` across it, on its upper or its lower side.
    fn edge(&self, axis: usize, upper: bool, at: i64) -> Option<i64> {
        let ends = self.outline.iter().zip(self.outline.iter().cycle().skip(1));
        let hits = ends.filter_map(|(a, b)| {
            let (p, q) = (along(*a, 1 - axis), along(*b, 1 - axis));
            let (from, to) = (along(*a, axis), along(*b, axis));
            if at < p.min(q) || at > p.max(q) {
                return None;
            }
            if p == q {
                return Some(if upper { from.max(to) } else { from.min(to) });
            }
            let part = i128::from(to - from) * i128::from(at - p) / i128::from(q - p);
            Some(from + i64::try_from(part).unwrap_or(0))
        });
        if upper { hits.max() } else { hits.min() }
    }

    /// Whether the board hangs on a straight edge long enough at each of its sides.
    fn is_scorable(&self) -> bool {
        let sides = self.outline.iter().zip(self.outline.iter().cycle().skip(1));
        let mut held = [[0; 2]; 2];
        for (a, b) in sides {
            for axis in 0..2 {
                let at = along(*a, axis);
                let length = (along(*a, 1 - axis) - along(*b, 1 - axis)).abs();
                for (upper, end) in [0, self.size[axis]].into_iter().enumerate() {
                    if at == end && along(*b, axis) == end {
                        held[upper][axis] += length;
                    }
                }
            }
        }
        held.iter().flatten().all(|l| *l >= SCORED_EDGE) && self.over == [[0; 2]; 2]
    }
}

/// The cells of an array and where they are.
struct Cells {
    /// By column, then by row.
    of: Vec<Vec<usize>>,
    turned: Vec<Turned>,
    /// Where each column and each row begins and how large it is.
    spans: [Vec<(i64, i64)>; 2],
    size: [i64; 2],
    rails: [i64; 2],
}

impl Cells {
    fn new(input: &PanelInput, (columns, rows): (i64, i64), turns: &[i64]) -> Cells {
        let designs = input.designs.iter().zip(turns);
        let turned: Vec<Turned> = designs.map(|(d, t)| Turned::new(d, *t, &input.limits)).collect();
        let of: Vec<Vec<usize>> = (0..columns)
            .map(|x| {
                (0..rows)
                    .map(|y| design_at(x, y, columns, rows, turned.len()))
                    .collect()
            })
            .collect();
        let lines = [columns, rows].map(|n| usize::try_from(n).unwrap_or(0));
        let at = |axis: usize, line: usize, across: usize| match axis {
            0 => &turned[of[line][across]],
            _ => &turned[of[across][line]],
        };
        let all = |axis: usize, line: usize| (0..lines[1 - axis]).map(move |across| (axis, line, across));
        let most = |axis, line, what: &dyn Fn(&Turned) -> i64| {
            all(axis, line)
                .map(|(a, l, c)| what(at(a, l, c)))
                .max()
                .unwrap_or(0)
        };
        let gap = |over: i64| match (input.score, over > 0) {
            (true, _) => 0,
            (false, true) => input.rules.gap.0.max(over + BESIDE),
            (false, false) => input.rules.gap.0,
        };
        let least = match input.score {
            true => input.limits.min_side.max(input.rules.score_min_side).0,
            false => input.limits.min_side.0,
        };
        let mut spans = [Vec::new(), Vec::new()];
        let mut size = [0; 2];
        let mut rails = [0; 2];
        for axis in 0..2 {
            let sizes: Vec<i64> = (0..lines[axis])
                .map(|l| most(axis, l, &|t| t.size[axis]))
                .collect();
            let below: Vec<i64> = (0..lines[axis])
                .map(|l| most(axis, l, &|t| t.over[0][axis]))
                .collect();
            let above: Vec<i64> = (0..lines[axis])
                .map(|l| most(axis, l, &|t| t.over[1][axis]))
                .collect();
            let gaps: Vec<i64> = (1..lines[axis]).map(|l| gap(above[l - 1] + below[l])).collect();
            let inner = sizes.iter().sum::<i64>() + gaps.iter().sum::<i64>();
            // The rails are below and above the rows.
            let (before, after) = match axis {
                0 => (0, 0),
                _ => (gap(below[0]), gap(above[lines[1] - 1])),
            };
            let missing = (least - inner - before - after).max(0);
            // A strip at a V-score has to hold as well.
            let strip = match input.score && missing > 0 {
                true => ((missing + 1) / 2).max(input.rules.rail.0),
                false => (missing + 1) / 2,
            };
            rails[axis] = if axis == 1 {
                strip.max(input.rules.rail.0)
            } else {
                strip
            };
            let mut here = rails[axis] + before;
            for (line, length) in sizes.iter().enumerate() {
                spans[axis].push((here, *length));
                here += length + gaps.get(line).copied().unwrap_or(0);
            }
            size[axis] = here + after + rails[axis];
        }
        Cells {
            of,
            turned,
            spans,
            size,
            rails,
        }
    }

    /// The design of a cell with the lower left corner of its outline.
    fn board(&self, column: usize, row: usize) -> (usize, [i64; 2]) {
        let of = self.of[column][row];
        let (x, width) = self.spans[0][column];
        let (y, height) = self.spans[1][row];
        // A smaller board lies in the middle of its cell, so that its tabs meet those around it.
        let size = self.turned[of].size;
        (of, [x + (width - size[0]) / 2, y + (height - size[1]) / 2])
    }

    /// What the panel takes of the sheet it is made from, which is routed all around it.
    fn area(&self, input: &PanelInput) -> i128 {
        let [w, h] = self.size.map(|s| i128::from(s + input.rules.gap.0));
        w * h
    }

    /// The boards one after the other along `axis` in the column or row `line`.
    fn line(&self, axis: usize, line: usize) -> Vec<(usize, [i64; 2])> {
        (0..self.spans[axis].len())
            .map(|i| {
                if axis == 1 {
                    self.board(line, i)
                } else {
                    self.board(i, line)
                }
            })
            .collect()
    }

    /// Why the boards cannot be broken apart along straight lines.
    fn unscorable(&self, input: &PanelInput) -> Option<String> {
        let rules = &input.rules;
        if self.turned.iter().any(|t| !t.is_scorable()) {
            return Some(
                "a V-score needs boards with four straight edges that no part reaches over; use `by: tabs`"
                    .to_owned(),
            );
        }
        let is_even = |axis: usize| {
            (0..self.spans[axis].len()).all(|l| {
                let mut sizes = self
                    .line(1 - axis, l)
                    .into_iter()
                    .map(|(of, _)| self.turned[of].size[axis]);
                let first = sizes.next();
                sizes.all(|s| Some(s) == first)
            })
        };
        if !is_even(0) || !is_even(1) {
            return Some("a V-score goes straight across the panel, and the boards beside each other differ in size; use `by: tabs`".to_owned());
        }
        if input.thickness < rules.score_min_thickness {
            return Some(format!(
                "{} scores boards of {} or more",
                rules.name,
                mm(rules.score_min_thickness)
            ));
        }
        let scores = [self.scores(0), self.scores(1)];
        if scores.iter().any(|s| s.len() as i64 > rules.max_scores) {
            return Some(format!(
                "{} takes {} V-scores in one direction",
                rules.name, rules.max_scores
            ));
        }
        let close = |s: &Vec<i64>| s.windows(2).any(|w| w[1] - w[0] < rules.score_spacing.0);
        if scores.iter().any(close) {
            return Some(format!(
                "two V-scores are closer than {}",
                mm(rules.score_spacing)
            ));
        }
        None
    }

    /// Where the V-scores across `axis` are.
    fn scores(&self, axis: usize) -> Vec<i64> {
        let ends = self.spans[axis].iter().flat_map(|(at, size)| [*at, at + size]);
        let mut out: Vec<i64> = ends.filter(|s| *s > 0 && *s < self.size[axis]).collect();
        out.dedup();
        out
    }

    /// How many tabs hold the boards of a line at their edges across `axis`. Those along the rows are enough for boards
    /// up to the distance between two tabs.
    fn tabs(&self, input: &PanelInput, axis: usize, line: usize) -> i64 {
        let length = self.spans[1 - axis][line].1;
        let spacing = input.rules.tab_spacing.0.max(1);
        match axis {
            1 if length < 3 * input.rules.tab.0 => 1,
            1 => (length / spacing + 1).max(2),
            _ if self.spans[0].len() < 2 => 0,
            _ => length / spacing,
        }
    }

    /// What a tab with its middle at `at` across the line costs: what it is too close to, how uneven the edges are there,
    /// and `None` where it reaches no board.
    fn cost(&self, input: &PanelInput, axis: usize, line: usize, at: i64) -> Option<(usize, i64)> {
        let half = input.rules.tab.0 / 2;
        let begin = self.spans[1 - axis][line].0;
        let boards = self.line(axis, line);
        let last = boards.len() - 1;
        let (mut hits, mut uneven) = (0, 0);
        for (i, (of, corner)) in boards.iter().enumerate() {
            let board = &self.turned[*of];
            let here = begin + at - corner[1 - axis];
            for upper in [false, true] {
                // Beside the outer columns is no rail.
                if axis == 0 && (i == 0 && !upper || i == last && upper) {
                    continue;
                }
                let edges = [here - half, here, here + half].map(|a| board.edge(axis, upper, a));
                let [Some(a), Some(edge), Some(b)] = edges else {
                    return None;
                };
                uneven = uneven.max((a - edge).abs()).max((b - edge).abs());
                let (p, q) = (
                    oriented(axis, here - half, edge),
                    oriented(axis, here + half, edge),
                );
                let row = (p, q);
                hits += board.near.iter().filter(|(b, gap)| apart(*b, row) < *gap).count();
            }
        }
        Some((hits, uneven))
    }

    /// The best places for the tabs of a line.
    fn placed(&self, input: &PanelInput, axis: usize, line: usize) -> Vec<i64> {
        let length = self.spans[1 - axis][line].1;
        let count = self.tabs(input, axis, line);
        let half = input.rules.tab.0 / 2;
        let one = |i: i64| {
            let (from, to) = (length * i / count, length * (i + 1) / count);
            let middle = (from + to) / 2;
            let steps = ((to - from) / 2 - half).max(0) / STEP;
            let tries = (-steps..=steps).map(|s| middle + s * STEP);
            let rated = tries.filter_map(|at| {
                let (hits, uneven) = self.cost(input, axis, line, at)?;
                Some(((hits, uneven, (at - middle).abs(), at), at))
            });
            rated.min().map(|(_, at)| at)
        };
        (0..count).filter_map(one).collect()
    }
}

/// Which design lies in a cell: columns by turns where there are enough of them, else rows, else one after the other.
fn design_at(x: i64, y: i64, columns: i64, rows: i64, designs: usize) -> usize {
    let n = i64::try_from(designs).unwrap_or(1).max(1);
    let i = match (columns >= n, rows >= n) {
        (true, _) => x,
        (_, true) => y,
        _ => y * columns + x,
    };
    usize::try_from(i % n).unwrap_or(0)
}

fn along(p: Point2, axis: usize) -> i64 {
    if axis == 0 { p.x.0 } else { p.y.0 }
}

fn point(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

/// The point `along` the direction of `axis` and `across` it.
fn oriented(axis: usize, across: i64, along: i64) -> Point2 {
    if axis == 0 {
        point(along, across)
    } else {
        point(across, along)
    }
}

fn corners(points: &[Point2]) -> Option<Box2> {
    let xs = || points.iter().map(|p| p.x.0);
    let ys = || points.iter().map(|p| p.y.0);
    Some((point(xs().min()?, ys().min()?), point(xs().max()?, ys().max()?)))
}

/// Between two boxes; a line along an axis is one.
fn apart(a: Box2, b: Box2) -> i64 {
    let one = |axis| {
        let gap = along(b.0, axis) - along(a.1, axis);
        gap.max(along(a.0, axis) - along(b.1, axis)).max(0)
    };
    let (dx, dy) = (one(0) as f64, one(1) as f64);
    dx.hypot(dy) as i64
}

fn degrees(of: i64) -> Angle {
    Angle(of * 1_000_000)
}
fn rectangle(from: [i64; 2], to: [i64; 2]) -> Vec<Point2> {
    vec![
        point(from[0], from[1]),
        point(to[0], from[1]),
        point(to[0], to[1]),
        point(from[0], to[1]),
    ]
}

/// What the items say, if they are all there.
struct Choice {
    array: (i64, i64),
    turns: Vec<i64>,
}

impl Choice {
    fn of(input: &PanelInput, result: &Pins<Vec<i64>>) -> Option<Choice> {
        let get = |name: &str| result.items.get(name).and_then(|p| p.result.as_ref());
        let [columns, rows] = get("array")?[..] else {
            return None;
        };
        let turns = (0..input.designs.len()).map(|i| get(&format!("turn {i}"))?.first().copied());
        Some(Choice {
            array: (columns, rows),
            turns: turns.collect::<Option<_>>()?,
        })
    }

    /// Why this array cannot be had.
    fn refused(&self, input: &PanelInput) -> Option<String> {
        let (columns, rows) = self.array;
        if !(1..=MOST).contains(&columns) || !(1..=MOST).contains(&rows) {
            return Some(format!("an array has 1 to {MOST} columns and rows"));
        }
        if self.turns.iter().any(|t| !matches!(t, 0 | 90)) {
            return Some("a board on a panel is turned by 0 or 90 degrees".to_owned());
        }
        if input.array.is_some_and(|a| a != self.array) {
            return Some("another array is stated".to_owned());
        }
        let cells = Cells::new(input, self.array, &self.turns);
        let [w, h] = cells.size;
        if let Some((short, long)) = input.limits.max
            && (w.min(h) > short.0 || w.max(h) > long.0)
        {
            return Some(format!(
                "a panel of {} x {} is larger than the {} x {} the assembler takes",
                mm(Nm(w)),
                mm(Nm(h)),
                mm(short),
                mm(long)
            ));
        }
        if input.score {
            let most = input.rules.score_max_side;
            if w.max(h) > most.0 {
                return Some(format!(
                    "{} scores panels of up to {}",
                    input.rules.name,
                    mm(most)
                ));
            }
            return cells.unscorable(input);
        }
        None
    }
}

/// The array and the turns that waste least.
fn best(input: &PanelInput) -> Option<Choice> {
    let n = input.designs.len();
    let all_turns: Vec<Vec<i64>> = match n {
        0 => return None,
        n if n > MOST_TURNED => vec![vec![0; n]],
        n => (0..1_u32 << n)
            .map(|bits| (0..n).map(|i| if bits >> i & 1 == 1 { 90 } else { 0 }).collect())
            .collect(),
    };
    let designs = i64::try_from(n).ok()?;
    let arrays: Vec<(i64, i64)> = match input.array {
        Some(array) => vec![array],
        None => (1..=MOST)
            .flat_map(|x| (1..=MOST).map(move |y| (x, y)))
            .filter(|(x, y)| {
                let is_fair = match (*x >= designs, *y >= designs) {
                    (true, _) => x % designs == 0,
                    (_, true) => y % designs == 0,
                    _ => x * y == designs,
                };
                is_fair && input.most.is_none_or(|most| x * y / designs <= most)
            })
            .collect(),
    };
    let mut found = None;
    for turns in all_turns {
        let boards: Vec<i128> = input
            .designs
            .iter()
            .map(|d| Shape::polygon(&d.outline).map_or(0, |s| s.area()))
            .collect();
        for array in &arrays {
            let choice = Choice {
                array: *array,
                turns: turns.clone(),
            };
            let cells = Cells::new(input, *array, &turns);
            let long = cells.size[0].max(cells.size[1]);
            let refused = choice.refused(input).is_some();
            let used: i128 = cells.of.iter().flatten().map(|of| boards[*of]).sum();
            let waste = 1000 - (used * 1000 / cells.area(input).max(1)).min(1000);
            let turned = turns.iter().filter(|t| **t != 0).count();
            // Of two that waste alike the one with more boards is handled less often.
            let beyond = (long - input.rules.side.0).max(0);
            // One that cannot be made is only shown, and the smallest shows as much as any.
            let count = array.0 * array.1;
            let first = if refused { count } else { beyond };
            let rank = (refused, first, waste, -count, turned, array.0);
            if found.as_ref().is_none_or(|(best, _)| rank < *best) {
                found = Some((rank, choice));
            }
        }
    }
    found.map(|(_, choice)| choice)
}

/// The names of the items with tabs, with their axis and line.
fn lines(cells: &Cells) -> impl Iterator<Item = (String, usize, usize)> + use<> {
    let (columns, rows) = (cells.spans[0].len(), cells.spans[1].len());
    let columns = (0..columns).map(|i| (format!("column {i}"), 1, i));
    columns.chain((0..rows).map(|i| (format!("row {i}"), 0, i)))
}

/// The plan that the items of `result` give; `None` where they do not say an array.
pub fn plan(input: &PanelInput, result: &Pins<Vec<i64>>) -> Option<PanelPlan> {
    let choice = Choice::of(input, result)?;
    let (columns, rows) = choice.array;
    if !(1..=MOST).contains(&columns) || !(1..=MOST).contains(&rows) {
        return None;
    }
    let cells = Cells::new(input, choice.array, &choice.turns);
    let size = cells.size;
    let mut out = PanelPlan {
        width: Nm(size[0]),
        height: Nm(size[1]),
        ..PanelPlan::default()
    };
    let mut pieces = Vec::new();
    for x in 0..cells.spans[0].len() {
        for y in 0..cells.spans[1].len() {
            let (of, corner) = cells.board(x, y);
            let board = &cells.turned[of];
            let key = (i64::try_from(x).ok()?, i64::try_from(y).ok()?);
            out.boards.insert(
                key,
                PanelBoard {
                    of,
                    at: point(corner[0] + board.origin.x.0, corner[1] + board.origin.y.0),
                    turn: degrees(choice.turns[of]),
                },
            );
            let moved = board.outline.iter();
            pieces.push(
                moved
                    .map(|p| point(p.x.0 + corner[0], p.y.0 + corner[1]))
                    .collect::<Vec<_>>(),
            );
        }
    }
    if input.score {
        out.outline = vec![rectangle([0, 0], size)];
        let across = |x: i64| (point(x, 0), point(x, size[1]));
        out.scores.extend(cells.scores(0).into_iter().map(across));
        let along = |y: i64| (point(0, y), point(size[0], y));
        out.scores.extend(cells.scores(1).into_iter().map(along));
    } else {
        pieces.push(rectangle([0, 0], [size[0], cells.rails[1]]));
        pieces.push(rectangle([0, size[1] - cells.rails[1]], size));
        for (name, axis, line) in lines(&cells) {
            let places = result.items.get(&name).and_then(|p| p.result.clone());
            for at in places.unwrap_or_default() {
                pieces.extend(tab(input, &cells, axis, line, at, &mut out.tabs));
            }
        }
        out.outline = joined(&pieces);
    }
    let scores: Vec<i64> = if input.score { cells.scores(0) } else { Vec::new() };
    marks(input, &mut out, &scores);
    Some(out)
}

/// The bridges of one tab along a whole column or row, with the rows of holes at the edges of the boards.
fn tab(
    input: &PanelInput,
    cells: &Cells,
    axis: usize,
    line: usize,
    at: i64,
    tabs: &mut Vec<PanelTab>,
) -> Vec<Vec<Point2>> {
    let rules = &input.rules;
    let half = rules.tab.0 / 2;
    let middle = cells.spans[1 - axis][line].0 + at;
    let boards = cells.line(axis, line);
    // The edges that face each other, one after the other; a rail has none to break at.
    let mut ends: Vec<Option<i64>> = Vec::new();
    for (of, corner) in &boards {
        for upper in [false, true] {
            let edge = cells.turned[*of].edge(axis, upper, middle - corner[1 - axis]);
            ends.push(edge.map(|e| e + corner[axis]));
        }
    }
    match axis {
        1 => {
            ends.insert(0, None);
            ends.push(None);
        }
        _ => {
            ends.remove(0);
            ends.pop();
        }
    }
    let mut out = Vec::new();
    for (i, pair) in ends.chunks(2).enumerate() {
        let &[low, high] = pair else { continue };
        let rails = (axis == 1).then_some((i == 0, 2 * i + 2 == ends.len()));
        let (from, to) = match (low, high, rails) {
            (Some(a), Some(b), _) => (a, b),
            (None, Some(b), Some((true, _))) => (cells.rails[1], b),
            (Some(a), None, Some((_, true))) => (a, cells.size[1] - cells.rails[1]),
            _ => continue,
        };
        // Into both sides, so that nothing but the holes parts them.
        let into = rules.bite_drill.0;
        let (a, b) = (
            oriented(axis, middle - half, from - into),
            oriented(axis, middle + half, to + into),
        );
        out.push(rectangle([a.x.0, a.y.0], [b.x.0, b.y.0]));
        let outwards = rules.bite_drill.0 / 2 - rules.bite_into.0;
        for (edge, outwards) in [(low, outwards), (high, -outwards)] {
            let Some(edge) = edge else { continue };
            tabs.push(PanelTab {
                at: oriented(axis, middle, edge + outwards),
                turn: degrees(if axis == 1 { 0 } else { 90 }),
                from: oriented(axis, middle - half, edge),
                to: oriented(axis, middle + half, edge),
            });
        }
    }
    out
}

fn joined(pieces: &[Vec<Point2>]) -> Vec<Vec<Point2>> {
    let shapes: Vec<Shape> = pieces.iter().filter_map(|p| Shape::polygon(p).ok()).collect();
    let all = Shape::union_all(&shapes);
    all.rings().map(|c| c.points().to_vec()).collect()
}

/// The fiducials and the tooling holes on the rails, clear of the V-scores that cross them.
fn marks(input: &PanelInput, plan: &mut PanelPlan, scores: &[i64]) {
    let (width, height) = (plan.width.0, plan.height.0);
    let clear = |x: i64, step: i64| {
        let is_clear = |x: &i64| scores.iter().all(|s| (s - x).abs() >= 2 * MM);
        (0..200).map(|i| x + i * step).find(is_clear).unwrap_or(x)
    };
    let edge = input.rules.fiducial_to_edge.0;
    let mark = (12 * MM).min(width / 3);
    let (left, right) = (clear(mark, STEP), clear(width - mark, -STEP));
    plan.fiducials = vec![point(left, edge), point(right, edge), point(left, height - edge)];
    let rail = input.rules.rail.0 / 2;
    let hole = (5 * MM).min(width / 8);
    let further = (8 * MM).min(width / 5);
    plan.tooling = vec![
        point(hole, rail),
        point(width - hole, rail),
        point(hole, height - rail),
        point(width - further, height - rail),
    ];
}

fn asked(of: &Fingerprint) -> String {
    format!("{:016x}", of.finish() as u64)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PanelSolver;

impl Solver for PanelSolver {
    const ID: SolverId = SolverId {
        name: "panel",
        version: 1,
    };
    const CLASS: RunClass = RunClass::Background;
    type Input<'a> = PanelInput;
    type Item = Vec<i64>;

    fn inputs(&self, input: &PanelInput) -> Fingerprint {
        let mut read = Fingerprint::new();
        read.debug(input);
        read
    }

    fn objective(&self, _: &PanelInput) -> Objective {
        Objective {
            wishes: BTreeMap::from([("used area".to_owned(), 1)]),
            rate: None,
        }
    }

    fn solve(
        &self,
        input: &PanelInput,
        previous: Option<&Pins<Vec<i64>>>,
        _: &Objective,
        bounds: &Bounds,
        _: Budget,
    ) -> Solved<Vec<i64>> {
        let mut result = Pins::default();
        let mut derivation = Vec::new();
        let before = previous.and_then(|p| Choice::of(input, p));
        let sizes: Vec<_> = input.designs.iter().map(|d| corners(&d.outline)).collect();
        let mut of_array = Fingerprint::new();
        of_array.debug(&(
            &sizes,
            input.array,
            input.score,
            input.most,
            &input.rules,
            &input.limits,
        ));
        let of_array = asked(&of_array);
        let is_same = previous.is_some_and(|p| {
            p.older || !bounds.allows("array") || p.items.get("array").is_some_and(|i| i.asked == of_array)
        });
        let kept = before.filter(|c| is_same && c.refused(input).is_none());
        let is_kept = kept.is_some();
        let Some(choice) = kept.or_else(|| best(input)) else {
            result
                .items
                .insert("array".to_owned(), Pin::unsolved(of_array, "there is no board"));
            return Solved { result, derivation };
        };
        let (columns, rows) = choice.array;
        let cells = Cells::new(input, choice.array, &choice.turns);
        let array = vec![columns, rows];
        let array = match choice.refused(input) {
            Some(why) => Pin {
                asked: of_array.clone(),
                result: Some(array),
                unsolved: Some(why),
            },
            None => Pin::solved(of_array.clone(), array),
        };
        result.items.insert("array".to_owned(), array);
        for (i, turn) in choice.turns.iter().enumerate() {
            let turn = Pin::solved(of_array.clone(), vec![*turn]);
            result.items.insert(format!("turn {i}"), turn);
        }
        derivation.push(format!(
            "{columns} x {rows} boards on {} x {}{}",
            mm(Nm(cells.size[0])),
            mm(Nm(cells.size[1])),
            if is_kept { ", as before" } else { "" }
        ));
        if input.score {
            return Solved { result, derivation };
        }
        let mut edges = Fingerprint::new();
        edges.debug(input);
        let edges = asked(&edges);
        for (name, axis, line) in lines(&cells) {
            if cells.tabs(input, axis, line) == 0 {
                continue;
            }
            let before = previous.and_then(|p| p.items.get(&name));
            let kept = before.filter(|p| {
                let places = p.result.as_deref().unwrap_or_default();
                let is_clear = |at: &i64| {
                    cells
                        .cost(input, axis, line, *at)
                        .is_some_and(|(hits, _)| hits == 0)
                };
                let fits = !places.is_empty() && is_kept;
                fits && (!bounds.allows(&name) || p.asked == edges || places.iter().all(is_clear))
            });
            let pin = kept.cloned().unwrap_or_else(|| {
                let places = cells.placed(input, axis, line);
                match places.is_empty() && axis == 1 {
                    true => Pin::unsolved(edges.clone(), "no tab reaches every board of this column"),
                    false => Pin::solved(edges.clone(), places),
                }
            });
            result.items.insert(name, pin);
        }
        Solved { result, derivation }
    }

    fn verify(&self, input: &PanelInput, result: &Pins<Vec<i64>>) -> Vec<Conflict> {
        let conflict = |item: &str, why: String| Conflict {
            item: item.to_owned(),
            why,
        };
        let is_open = |name: &str| result.items.get(name).is_some_and(|p| p.unsolved.is_some());
        let Some(choice) = Choice::of(input, result) else {
            let missing = conflict("array", "no array is chosen".to_owned());
            return if is_open("array") {
                Vec::new()
            } else {
                vec![missing]
            };
        };
        let mut out = Vec::new();
        if let Some(why) = choice.refused(input).filter(|_| !is_open("array")) {
            return vec![conflict("array", why)];
        }
        if input.score || !(1..=MOST).contains(&choice.array.0) || !(1..=MOST).contains(&choice.array.1) {
            return out;
        }
        let cells = Cells::new(input, choice.array, &choice.turns);
        for (name, axis, line) in lines(&cells) {
            let places = result.items.get(&name).and_then(|p| p.result.as_ref());
            let wanted = cells.tabs(input, axis, line) > 0 && axis == 1;
            let reaches = |at: &i64| cells.cost(input, axis, line, *at).is_some();
            let is_held = places.is_some_and(|p| !p.is_empty() && p.iter().all(reaches));
            if !is_held && (wanted || places.is_some_and(|p| !p.is_empty())) && !is_open(&name) {
                out.push(conflict(&name, "a tab reaches no board".to_owned()));
            }
        }
        out
    }

    fn measure(&self, input: &PanelInput, result: &Pins<Vec<i64>>) -> Measure {
        let used = Choice::of(input, result).map_or(0, |choice| {
            let cells = Cells::new(input, choice.array, &choice.turns);
            let area = |of: &usize| Shape::polygon(&input.designs[*of].outline).map_or(0, |s| s.area());
            let boards: i128 = cells.of.iter().flatten().map(area).sum();
            u32::try_from(boards * 1000 / cells.area(input).max(1))
                .unwrap_or(0)
                .min(1000)
        });
        Measure {
            cost: None,
            scores: BTreeMap::from([("used area".to_owned(), used)]),
        }
    }
}
