//! Parts chosen together (spec 10.5): instances whose fields one condition of the design reads, such as the two resistors of
//! a divider, get the cheapest parts that hold it. A choice for each on its own would hardly ever.
//!
//! The search goes through ranges of parts, cheapest first: a range that the condition rules out as a whole is dropped, any
//! other is halved until it is one part each. So the first choice that comes up is the best one there is, and most are never
//! looked at. Of choices that cost the same to a thousandth of the currency, the one nearest to the middle of the narrowest
//! range asked for wins, then the order of the candidates.

use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BinaryHeap};

use zap_base::diag::Diagnostic;
use zap_base::num::{Limits, round::round_f64_to_i64};

use super::{Adding, Demand, Line, PlacedPart, Placing, Profile, SelectInput, Selector};
use crate::supply::layers::Supply;

#[cfg(test)]
mod tests;

/// Ranges of parts one search looks at. A pair out of a thousand values each takes a few thousand.
pub const MAX_STEPS: usize = 200_000;

/// What a condition comes to with certain values of the parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Judged {
    /// True only if it holds for every value within the tolerances; for ranges of parts false only if none of them holds it.
    pub holds: Option<bool>,
    /// By how much it misses, relative to the bound; for ranges of parts the least that any of them can miss.
    pub miss: f64,
    /// How far the middle is from the middle of the range asked for; for ranges of parts the least of any.
    pub off: f64,
}

/// A condition of the design that several items decide together.
pub trait Relation {
    /// The item and the field of every value it takes.
    fn reads(&self) -> &[(String, String)];
    /// `sets` has the values in the order of [`Relation::reads`]; with `is_wide` each holds those of many parts.
    fn judge(&self, sets: &[Limits], is_wide: bool) -> Judged;
    /// How narrow the range is that it asks for, relative to its values; `None` if it asks for no range.
    fn width(&self) -> Option<f64>;
    /// What it comes to with `sets`, in words.
    fn told(&self, sets: &[Limits]) -> String;
    /// The finding that it does not hold.
    fn fault(&self, message: String) -> Diagnostic;
    /// All that decides which parts fit.
    fn key(&self) -> String;
}

/// `demand` with the parts of every group in place.
#[derive(Debug)]
pub(super) struct Placed {
    pub demand: Demand,
    /// Of the groups that no choice holds: the items, with what is wrong. They have the nearest parts.
    pub missed: Vec<(Vec<String>, Diagnostic)>,
}

/// The relation at `relation` holds with these fields; `None` if one of them is not known.
pub(crate) fn holds_with<'v>(
    relation: &dyn Relation,
    field: impl Fn(&str, &str) -> Option<&'v zap_model::field::ValueSet>,
) -> Option<Result<(), Diagnostic>> {
    let sets = relation
        .reads()
        .iter()
        .map(|(item, name)| field(item, name)?.hull());
    let sets: Vec<Limits> = sets.collect::<Option<_>>()?;
    Some(match relation.judge(&sets, false).holds {
        Some(true) => Ok(()),
        _ => Err(relation.fault(relation.told(&sets))),
    })
}

/// The lines that are chosen for together, each group with its relations, in the order of the demand.
fn groups(demand: &Demand, relations: &[Box<dyn Relation>]) -> Vec<(Vec<usize>, Vec<usize>)> {
    let at: BTreeMap<&str, usize> = demand
        .lines
        .iter()
        .enumerate()
        .map(|(l, line)| (line.path.as_str(), l))
        .collect();
    let mut out: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
    for (r, relation) in relations.iter().enumerate() {
        let known = relation.reads().iter().map(|(item, field)| {
            let l = *at.get(item.as_str())?;
            let mut open = demand.lines[l].open().peekable();
            open.peek()?;
            let has = |c: usize| demand.lines[l].candidates[c].fields.get(field)?.hull();
            open.all(|c| has(c).is_some()).then_some(l)
        });
        let Some(mut lines) = known.collect::<Option<Vec<usize>>>() else {
            continue;
        };
        let mut of = vec![r];
        out.retain(|(others, theirs)| {
            let apart = !others.iter().any(|l| lines.contains(l));
            if !apart {
                lines.extend(others);
                of.extend(theirs);
            }
            apart
        });
        lines.sort_unstable();
        lines.dedup();
        of.sort_unstable();
        out.push((lines, of));
    }
    out.sort();
    out
}

/// Chooses for every group of `demand` and fixes its lines.
pub(super) fn place(
    demand: &Demand,
    selector: &dyn Selector,
    supply: &Supply,
    profile: &Profile,
    relations: &[Box<dyn Relation>],
) -> Placed {
    let mut out = Placed {
        demand: demand.clone(),
        missed: Vec::new(),
    };
    let groups = groups(demand, relations);
    for (g, (lines, of)) in groups.iter().enumerate() {
        let of: Vec<&dyn Relation> = of.iter().map(|r| &*relations[*r]).collect();
        // Nothing is known yet of the groups after this one.
        let left_out: Vec<usize> = groups[g..].iter().flat_map(|(lines, _)| lines).copied().collect();
        let input = SelectInput {
            demand: &out.demand,
            supply,
            profile,
        };
        let group = Group::new(&input, selector, lines, &of, &left_out);
        let (chosen, is_cut) = group.best(MAX_STEPS);
        let (chosen, how) = match chosen {
            Some(chosen) if is_cut => (chosen, Placing::CheapestFound),
            Some(chosen) => (chosen, Placing::Cheapest),
            None => match group.nearest(MAX_STEPS).0 {
                // The search for what fits was cut short before it.
                Some(nearest) if group.holds(&nearest) => (nearest, Placing::CheapestFound),
                Some(nearest) => (nearest, Placing::Nearest),
                None => continue,
            },
        };
        let paths: Vec<String> = lines.iter().map(|l| demand.lines[*l].path.clone()).collect();
        if how == Placing::Nearest {
            let diagnostic = group.missed(&chosen, &paths, is_cut);
            out.missed.push((paths.clone(), diagnostic));
        }
        let unfit: Vec<Vec<usize>> = (0..lines.len()).map(|m| group.unfit(m, &chosen)).collect();
        for ((&l, part), unfit) in lines.iter().zip(&chosen.parts).zip(unfit) {
            let line = &mut out.demand.lines[l];
            line.excluded.extend(unfit);
            let same = |pin: &&super::Pin| pin.candidate == part.candidate && pin.mpn == part.mpn;
            let kept = line
                .pinned
                .as_ref()
                .or(line.earlier.as_ref())
                .filter(same)
                .cloned();
            line.placed = match kept {
                Some(_) => None,
                None => Some(PlacedPart {
                    candidate: part.candidate,
                    mpn: part.mpn.clone(),
                    with: paths.iter().filter(|p| **p != line.path).cloned().collect(),
                    how,
                }),
            };
            line.pinned = kept;
        }
    }
    out
}

/// A part, or the same part for several members, that stands for all with its values.
#[derive(Clone, Debug)]
struct Entry {
    /// How many members would change their part.
    changes: usize,
    /// In thousandths of the currency.
    cost: i64,
    /// The candidate of each member.
    candidates: Vec<usize>,
    mpn: String,
    /// By [`Variable::fields`].
    sets: Vec<Limits>,
}

impl Entry {
    fn rank(&self) -> (usize, i64, &[usize]) {
        (self.changes, self.cost, &self.candidates)
    }
}

/// A run of neighbouring entries.
#[derive(Clone, Debug)]
struct Node {
    /// The two halves, or the one entry.
    of: Result<(usize, usize), usize>,
    count: usize,
    sets: Vec<Limits>,
    changes: usize,
    cost: i64,
    /// The least candidate of each member.
    candidates: Vec<usize>,
}

/// What is chosen as one: a member of the group, or several that get the same part.
#[derive(Clone, Debug)]
struct Variable {
    members: Vec<usize>,
    fields: Vec<String>,
    entries: Vec<Entry>,
    /// The first one holds all entries.
    nodes: Vec<Node>,
}

impl Variable {
    fn new(members: Vec<usize>, fields: Vec<String>, entries: Vec<Entry>) -> Variable {
        // Parts with the same values are one to every relation.
        let mut best: BTreeMap<String, Entry> = BTreeMap::new();
        for entry in entries {
            let known = best
                .entry(format!("{:?}", entry.sets))
                .or_insert_with(|| entry.clone());
            if entry.rank() < known.rank() {
                *known = entry;
            }
        }
        let mut entries: Vec<Entry> = best.into_values().collect();
        let middle = |e: &Entry| e.sets.first().map_or(0.0, |set| (low(set) + high(set)) / 2.0);
        entries.sort_by(|a, b| {
            middle(a)
                .total_cmp(&middle(b))
                .then_with(|| a.candidates.cmp(&b.candidates))
        });
        let mut out = Variable {
            members,
            fields,
            entries,
            nodes: Vec::new(),
        };
        if !out.entries.is_empty() {
            out.node(0, out.entries.len());
        }
        out
    }

    fn node(&mut self, from: usize, to: usize) -> usize {
        let at = self.nodes.len();
        let first = &self.entries[from];
        self.nodes.push(Node {
            of: Err(from),
            count: to - from,
            sets: first.sets.clone(),
            changes: first.changes,
            cost: first.cost,
            candidates: first.candidates.clone(),
        });
        if to - from > 1 {
            let half = from + (to - from) / 2;
            let (a, b) = (self.node(from, half), self.node(half, to));
            let (x, y) = (&self.nodes[a], &self.nodes[b]);
            let least = |(a, b): (&usize, &usize)| *a.min(b);
            self.nodes[at] = Node {
                of: Ok((a, b)),
                count: to - from,
                sets: x.sets.iter().zip(&y.sets).map(|(a, b)| a.hull(b)).collect(),
                changes: x.changes.min(y.changes),
                cost: x.cost.min(y.cost),
                candidates: x.candidates.iter().zip(&y.candidates).map(least).collect(),
            };
        }
        at
    }
}

fn low(set: &Limits) -> f64 {
    set.lower().map_or(f64::NEG_INFINITY, |b| b.to_f64())
}

fn high(set: &Limits) -> f64 {
    set.upper().map_or(f64::INFINITY, |b| b.to_f64())
}

/// What is best first. For ranges of parts no part of it is more than that of any choice in them.
#[derive(Clone, Debug)]
struct Rank {
    /// Where nothing holds.
    miss: f64,
    changes: usize,
    cost: i64,
    off: f64,
    /// By member.
    candidates: Vec<usize>,
}

impl Ord for Rank {
    fn cmp(&self, other: &Rank) -> Ordering {
        self.miss
            .total_cmp(&other.miss)
            .then(self.changes.cmp(&other.changes))
            .then(self.cost.cmp(&other.cost))
            .then(self.off.total_cmp(&other.off))
            .then_with(|| self.candidates.cmp(&other.candidates))
    }
}

impl PartialOrd for Rank {
    fn partial_cmp(&self, other: &Rank) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Rank {
    fn eq(&self, other: &Rank) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Rank {}

#[derive(Clone, Debug, PartialEq)]
struct Part {
    candidate: usize,
    mpn: String,
}

#[derive(Clone, Debug)]
struct Chosen {
    rank: Rank,
    /// By member.
    parts: Vec<Part>,
}

#[derive(Clone, Copy, PartialEq)]
enum Goal {
    Holds,
    Nearest,
}

struct Group<'g> {
    lines: Vec<&'g Line>,
    relations: &'g [&'g dyn Relation],
    /// The relation that asks for the narrowest range.
    guide: Option<usize>,
    /// The ways to choose: each member for itself, and two of them with the same part, which is bought once.
    ways: Vec<Vec<Variable>>,
}

impl<'g> Group<'g> {
    fn new(
        input: &SelectInput<'g>,
        selector: &dyn Selector,
        lines: &[usize],
        relations: &'g [&'g dyn Relation],
        left_out: &[usize],
    ) -> Group<'g> {
        let of = |m: usize| &input.demand.lines[lines[m]];
        let count = lines.len();
        let alike = |a: usize, b: usize| of(a).def == of(b).def && of(a).draw == of(b).draw;
        let pairs = (0..count).flat_map(|a| (a + 1..count).map(move |b| vec![a, b]));
        let mut sets: Vec<Vec<usize>> = (0..count).map(|m| vec![m]).collect();
        sets.extend(pairs.filter(|p| alike(p[0], p[1])));
        let asked: Vec<Vec<usize>> = sets
            .iter()
            .map(|set| set.iter().map(|m| lines[*m]).collect())
            .collect();
        let added = selector.adding(input, left_out, &asked);
        let variable = |(members, added): (&Vec<usize>, Vec<Adding>)| {
            let mut fields: Vec<String> = Vec::new();
            for (item, field) in relations.iter().flat_map(|r| r.reads()) {
                if members.iter().any(|m| of(*m).path == *item) && !fields.contains(field) {
                    fields.push(field.clone());
                }
            }
            let entries = added.into_iter().filter_map(|a| {
                let mut changes = 0;
                for (m, c) in members.iter().zip(&a.candidates) {
                    let line = of(*m);
                    let is_now =
                        |pin: &super::Pin| pin.candidate == *c && pin.mpn.eq_ignore_ascii_case(&a.mpn);
                    if line.stays() && !line.pinned.as_ref().is_some_and(is_now) {
                        return None;
                    }
                    let now = line.pinned.as_ref().or(line.earlier.as_ref());
                    changes += usize::from(now.is_some_and(|pin| !is_now(pin)));
                }
                let first = &of(*members.first()?).candidates[*a.candidates.first()?];
                let sets = fields.iter().map(|f| first.fields.get(f)?.hull());
                Some(Entry {
                    changes,
                    cost: round_f64_to_i64(a.cost * 1000.0).unwrap_or(i64::MAX / 8),
                    sets: sets.collect::<Option<_>>()?,
                    candidates: a.candidates,
                    mpn: a.mpn,
                })
            });
            Variable::new(members.clone(), fields.clone(), entries.collect())
        };
        let variables: Vec<Variable> = sets.iter().zip(added).map(variable).collect();
        let (alone, tied) = variables.split_at(count);
        let mut ways = vec![alone.to_vec()];
        for pair in tied {
            let rest = alone.iter().filter(|v| !pair.members.contains(&v.members[0]));
            ways.push(rest.chain([pair]).cloned().collect());
        }
        ways.retain(|way| way.iter().all(|v| !v.nodes.is_empty()));
        let widths = relations
            .iter()
            .enumerate()
            .filter_map(|(i, r)| Some((i, r.width()?)));
        Group {
            lines: (0..count).map(of).collect(),
            relations,
            guide: widths.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i),
            ways,
        }
    }

    /// The best choice that holds every relation, and whether the search was cut short.
    fn best(&self, steps: usize) -> (Option<Chosen>, bool) {
        self.of_all_ways(Goal::Holds, steps)
    }

    /// The choice that misses least.
    fn nearest(&self, steps: usize) -> (Option<Chosen>, bool) {
        self.of_all_ways(Goal::Nearest, steps)
    }

    fn of_all_ways(&self, goal: Goal, steps: usize) -> (Option<Chosen>, bool) {
        let mut best: Option<Chosen> = None;
        let mut is_cut = false;
        for way in &self.ways {
            let (found, cut) = self.search(way, goal, steps);
            is_cut |= cut;
            if let Some(found) = found.filter(|f| best.as_ref().is_none_or(|b| f.rank < b.rank)) {
                best = Some(found);
            }
        }
        (best, is_cut)
    }

    /// The rank of the parts under `at`, a node of each variable; `None` if none of them will do.
    fn rank(&self, way: &[Variable], at: &[usize], goal: Goal) -> Option<Rank> {
        let nodes: Vec<&Node> = way.iter().zip(at).map(|(v, n)| &v.nodes[*n]).collect();
        let is_wide = nodes.iter().any(|n| n.count > 1);
        let (mut miss, mut off) = (0.0_f64, 0.0);
        for (i, relation) in self.relations.iter().enumerate() {
            let sets = relation.reads().iter().filter_map(|(item, field)| {
                let has = |v: &Variable| v.members.iter().any(|m| self.lines[*m].path == *item);
                let v = way.iter().position(has)?;
                let slot = way[v].fields.iter().position(|f| f == field)?;
                nodes[v].sets.get(slot).copied()
            });
            let judged = relation.judge(&sets.collect::<Vec<_>>(), is_wide);
            let fails = match is_wide {
                true => judged.holds == Some(false),
                false => judged.holds != Some(true),
            };
            if goal == Goal::Holds && fails {
                return None;
            }
            miss = miss.max(judged.miss);
            if self.guide == Some(i) {
                off = judged.off;
            }
        }
        let mut candidates = vec![0; self.lines.len()];
        for (v, node) in way.iter().zip(&nodes) {
            for (m, c) in v.members.iter().zip(&node.candidates) {
                candidates[*m] = *c;
            }
        }
        Some(Rank {
            miss: if goal == Goal::Holds { 0.0 } else { miss },
            changes: nodes.iter().map(|n| n.changes).sum(),
            cost: nodes.iter().map(|n| n.cost).fold(0, i64::saturating_add),
            off,
            candidates,
        })
    }

    fn search(&self, way: &[Variable], goal: Goal, steps: usize) -> (Option<Chosen>, bool) {
        let mut open = BinaryHeap::new();
        // The best single choice met, for a search that is cut short.
        let mut met: Option<(Rank, Vec<usize>)> = None;
        let mut left = steps;
        let start = vec![0; way.len()];
        open.extend(self.rank(way, &start, goal).map(|rank| Reverse((rank, start))));
        while let Some(Reverse((rank, at))) = open.pop() {
            let widest = (0..way.len()).max_by_key(|v| (way[*v].nodes[at[*v]].count, Reverse(*v)));
            let halves = widest.and_then(|v| Some((v, way[v].nodes[at[v]].of.ok()?)));
            let Some((v, (a, b))) = halves else {
                return (Some(self.chosen(way, rank, &at)), false);
            };
            if left < 2 {
                return (met.map(|(rank, at)| self.chosen(way, rank, &at)), true);
            }
            left -= 2;
            for half in [a, b] {
                let mut at = at.clone();
                at[v] = half;
                let Some(rank) = self.rank(way, &at, goal) else {
                    continue;
                };
                let is_single = way.iter().zip(&at).all(|(v, n)| v.nodes[*n].count == 1);
                if is_single && met.as_ref().is_none_or(|(best, _)| rank < *best) {
                    met = Some((rank.clone(), at.clone()));
                }
                open.push(Reverse((rank, at)));
            }
        }
        (None, false)
    }

    fn chosen(&self, way: &[Variable], rank: Rank, at: &[usize]) -> Chosen {
        let mut parts = vec![None; self.lines.len()];
        for (v, n) in way.iter().zip(at) {
            let entry = v.nodes[*n].of.err().and_then(|e| v.entries.get(e));
            for (i, m) in v.members.iter().enumerate() {
                parts[*m] = entry.map(|e| Part {
                    candidate: e.candidates[i],
                    mpn: e.mpn.clone(),
                });
            }
        }
        Chosen {
            rank,
            parts: parts.into_iter().flatten().collect(),
        }
    }

    /// The values `relation` reads with the parts of `chosen`, where the member `m` has the candidate `c` instead.
    fn sets(&self, relation: &dyn Relation, chosen: &Chosen, instead: Option<(usize, usize)>) -> Vec<Limits> {
        let of = |(item, field): &(String, String)| {
            let m = self.lines.iter().position(|l| l.path == *item)?;
            let c = match instead {
                Some((of, c)) if of == m => c,
                _ => chosen.parts.get(m)?.candidate,
            };
            self.lines[m].candidates.get(c)?.fields.get(field)?.hull()
        };
        let reads = relation.reads().iter();
        reads.map(|r| of(r).unwrap_or(Limits::ENTIRE)).collect()
    }

    fn holds(&self, chosen: &Chosen) -> bool {
        let mut each = self.relations.iter();
        each.all(|r| r.judge(&self.sets(*r, chosen, None), false).holds == Some(true))
    }
    /// The candidates of the member `m` that do not hold the relations beside the parts chosen for the others.
    fn unfit(&self, m: usize, chosen: &Chosen) -> Vec<usize> {
        let own = chosen.parts.get(m).map(|p| p.candidate);
        let mut known: BTreeMap<String, bool> = BTreeMap::new();
        let others = self.lines[m].open().filter(|c| Some(*c) != own);
        let fits = |c: usize, known: &mut BTreeMap<String, bool>| {
            let sets: Vec<Vec<Limits>> = self
                .relations
                .iter()
                .map(|r| self.sets(*r, chosen, Some((m, c))))
                .collect();
            let judge = || {
                let mut each = self.relations.iter().zip(&sets);
                each.all(|(r, sets)| r.judge(sets, false).holds == Some(true))
            };
            *known.entry(format!("{sets:?}")).or_insert_with(judge)
        };
        others.filter(|c| !fits(*c, &mut known)).collect()
    }

    fn missed(&self, chosen: &Chosen, paths: &[String], is_cut: bool) -> Diagnostic {
        let judged = self.relations.iter().map(|r| {
            let sets = self.sets(*r, chosen, None);
            (r.judge(&sets, false), *r, sets)
        });
        let worst = judged
            .filter(|(j, ..)| j.holds != Some(true))
            .max_by(|a, b| a.0.miss.total_cmp(&b.0.miss));
        let parts = paths.iter().zip(&chosen.parts);
        let parts: Vec<String> = parts.map(|(path, p)| format!("{} for `{path}`", p.mpn)).collect();
        let none = match is_cut {
            true => format!("no parts that hold this together were found in {MAX_STEPS} steps"),
            false => "no parts that can be had hold this together".to_owned(),
        };
        let start = format!("{none}; the nearest are {}", parts.join(" and "));
        match worst {
            Some((judged, relation, sets)) => {
                let by = judged.miss * 100.0;
                let by = if by < 1.0 {
                    format!("{by:.2}")
                } else {
                    format!("{by:.1}")
                };
                relation.fault(format!("{start}: {}, {by} % off", relation.told(&sets)))
            }
            None => match self.relations.first() {
                Some(relation) => relation.fault(start),
                None => Diagnostic::error(crate::supply::VIOLATED, zap_base::diag::Span::DETACHED, start),
            },
        }
    }
}
