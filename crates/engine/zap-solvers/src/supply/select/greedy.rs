//! The default selector: a greedy start in order of the most constrained instance, then local improvement
//! by moving one instance or every instance of a part to another part, until no move lowers the
//! objective (`docs/05-parts.typ`, risk "A hard optimization problem": good and explainable, not optimal).

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::Decimal;

use super::{
    Adding, Assigned, Assignment, Breakdown, Choice, Placing, Purchase, Ranked, SelectInput, Selector,
};
use crate::supply::layers::{Draw, OfferId, Orderable, Taken, Tier, draw};
use crate::supply::snapshot::{Offer, mpn_matches};

/// The default selector.
#[derive(Clone, Copy, Debug)]
pub struct Greedy {
    /// Improvement passes at most; each pass tries every single and group move once.
    pub passes: usize,
}

impl Default for Greedy {
    fn default() -> Greedy {
        Greedy { passes: 50 }
    }
}

impl Selector for Greedy {
    fn name(&self) -> &'static str {
        "greedy"
    }
    fn select(&self, input: &SelectInput<'_>) -> Assignment {
        let problem = Problem::new(input);
        problem.result(&self.solved(&problem))
    }

    fn adding(&self, input: &SelectInput<'_>, left_out: &[usize], sets: &[Vec<usize>]) -> Vec<Vec<Adding>> {
        let mut problem = Problem::new(input);
        let mut options = Vec::new();
        for &l in left_out {
            problem.fixed[l] = None;
            options.push((l, std::mem::take(&mut problem.options[l])));
        }
        let state = self.solved(&problem);
        for (l, of) in options {
            problem.options[l] = of;
        }
        let base = problem.total(&state);
        let of_set = |set: &Vec<usize>| {
            let first = set.first().map_or(&[][..], |&l| &problem.options[l]);
            let adding = first.iter().filter_map(|opt| {
                let mut trial = state.clone();
                let mut candidates = Vec::new();
                for &l in set {
                    let o = problem.options[l].iter().position(|o| match set.len() {
                        1 => o == opt,
                        _ => o.unit == opt.unit,
                    })?;
                    trial[l] = Some(o);
                    candidates.push(problem.options[l][o].candidate);
                }
                Some(Adding {
                    candidates,
                    mpn: problem.units[opt.unit].mpn.clone(),
                    cost: problem.total(&trial) - base,
                })
            });
            adding.collect()
        };
        sets.iter().map(of_set).collect()
    }
}

impl Greedy {
    fn solved(&self, problem: &Problem<'_>) -> State {
        let mut state = problem.start();
        for _ in 0..self.passes {
            let single = problem.single_moves(&mut state);
            let group = problem.group_moves(&mut state);
            if !single && !group {
                break;
            }
        }
        state
    }
}
/// A part as bought: one manufacturer number with its offers.
#[derive(Clone, Debug)]
struct Unit {
    manufacturer: String,
    mpn: String,
    /// The units of the same part, which draw on the same pieces: one per provider.
    group: usize,
    /// What each layer has of it, in the order they are asked.
    tiers: Vec<Tier>,
    /// The offer a lock holds.
    pinned_offer: Option<OfferId>,
    /// The pieces its locked lines keep, by layer.
    kept: BTreeMap<String, u64>,
}

/// One way to build an instance: a candidate bought as a unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Opt {
    candidate: usize,
    unit: usize,
}

#[derive(Clone, Debug, Default)]
struct UnitCost {
    cost: Breakdown,
    /// The tier and the offer in it.
    offer: Option<(usize, usize)>,
    taken: Vec<Taken>,
    ordered: u64,
    /// Whether the offer has too few pieces, without those other providers buy.
    is_short: bool,
    /// What other providers take from the shelves this one would have taken more from.
    held: Vec<Taken>,
}

impl UnitCost {
    fn stocked(&self) -> u64 {
        self.taken.iter().map(|t| t.quantity).fold(0, u64::saturating_add)
    }
}

impl Unit {
    fn offers(&self, tier: usize) -> &[Offer] {
        match self.tiers.get(tier) {
            Some(Tier::Offers(offers)) => offers,
            _ => &[],
        }
    }

    fn offer(&self, cost: &UnitCost) -> Option<Offer> {
        let (tier, i) = cost.offer?;
        self.offers(tier).get(i).cloned()
    }

    fn stock(&self, layer: &str) -> u64 {
        let mut stocks = self.tiers.iter().filter_map(|tier| match tier {
            Tier::Stock(stock) if stock.layer == layer => Some(stock.quantity),
            _ => None,
        });
        stocks.next().unwrap_or_default()
    }
}

/// What is spoken for of a part: the pieces locked lines keep, and what the providers served before took.
#[derive(Clone, Debug, Default)]
struct Used {
    stock: BTreeMap<String, u64>,
    offers: Vec<(OfferId, u64)>,
}

impl Used {
    fn take(&mut self, layer: &str, quantity: u64) {
        let all = self.stock.entry(layer.to_owned()).or_default();
        *all = all.saturating_add(quantity);
    }

    fn of(&self, layer: &str) -> u64 {
        self.stock.get(layer).copied().unwrap_or_default()
    }

    /// What is left of `tiers`, each at its place.
    fn left(&self, tiers: &[Tier]) -> Vec<Tier> {
        let mut left = tiers.to_vec();
        for tier in &mut left {
            match tier {
                Tier::Stock(stock) => stock.quantity = stock.quantity.saturating_sub(self.of(&stock.layer)),
                Tier::Offers(offers) => {
                    for offer in offers {
                        let bought = self.offers.iter().filter(|(id, _)| id.is(offer));
                        let bought = bought.map(|(_, n)| *n).fold(0, u64::saturating_add);
                        offer.stock = offer.stock.saturating_sub(bought);
                    }
                }
            }
        }
        left
    }
}

struct Problem<'a> {
    input: &'a SelectInput<'a>,
    units: Vec<Unit>,
    /// The units of each group, in the order the lines name them.
    groups: Vec<Vec<usize>>,
    /// Per line, the options it may take.
    options: Vec<Vec<Opt>>,
    /// Per line, the option a lock fixes.
    fixed: Vec<Option<usize>>,
    /// Per line, the pieces a lock gave it that are still there, by layer.
    kept: Vec<BTreeMap<String, u64>>,
    /// Per line and option, the preference term.
    prefer: Vec<Vec<f64>>,
    costs: RefCell<BTreeMap<GroupNeeds, Vec<UnitCost>>>,
}

/// A group and the pieces each of its units needs.
type GroupNeeds = (usize, Vec<u64>);

/// Per line, the index of the option taken.
type State = Vec<Option<usize>>;

fn money(d: Decimal) -> f64 {
    let i = d.to_interval();
    (i.lo() + i.hi()) / 2.0
}

fn better(candidate: f64, incumbent: f64) -> bool {
    candidate < incumbent - 1e-9 * incumbent.abs().max(1.0)
}

fn sum<'c>(costs: impl IntoIterator<Item = &'c UnitCost>) -> f64 {
    costs.into_iter().map(|c| c.cost.total()).sum()
}

/// Moves up to `quantity` pieces of `layer` from `left` to `to`; returns how many.
fn hand_out(left: &mut [Taken], to: &mut Vec<Taken>, layer: &str, quantity: u64) -> u64 {
    let Some(from) = left.iter_mut().find(|t| t.layer == layer) else {
        return 0;
    };
    let quantity = from.quantity.min(quantity);
    from.quantity -= quantity;
    add(to, layer, quantity);
    quantity
}

fn add(to: &mut Vec<Taken>, layer: &str, quantity: u64) {
    if quantity == 0 {
        return;
    }
    match to.iter_mut().find(|t| t.layer == layer) {
        Some(there) => there.quantity = there.quantity.saturating_add(quantity),
        None => to.push(Taken {
            layer: layer.to_owned(),
            quantity,
        }),
    }
}

impl<'a> Problem<'a> {
    fn new(input: &'a SelectInput<'a>) -> Problem<'a> {
        let mut units: Vec<Unit> = Vec::new();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut group_of: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut index: BTreeMap<(Option<Draw>, String, String), usize> = BTreeMap::new();
        let mut unit_of = |units: &mut Vec<Unit>, draw: &Option<Draw>, manufacturer: &str, of: Orderable| {
            let part = (manufacturer.to_ascii_lowercase(), of.mpn.to_ascii_uppercase());
            let key = (draw.clone(), part.0.clone(), part.1.clone());
            *index.entry(key).or_insert_with(|| {
                let group = *group_of.entry(part).or_insert_with(|| {
                    groups.push(Vec::new());
                    groups.len() - 1
                });
                groups[group].push(units.len());
                units.push(Unit {
                    manufacturer: manufacturer.to_owned(),
                    mpn: of.mpn,
                    group,
                    tiers: of.tiers,
                    pinned_offer: None,
                    kept: BTreeMap::new(),
                });
                units.len() - 1
            })
        };
        let mut options = Vec::new();
        let mut fixed = Vec::new();
        let mut kept = Vec::new();
        let mut spoken: BTreeMap<(usize, &str), u64> = BTreeMap::new();
        let mut prefer = Vec::new();
        for line in &input.demand.lines {
            let mut opts = Vec::new();
            let mut terms = Vec::new();
            let mut fixed_at = None;
            let mut keeps = BTreeMap::new();
            for (c, candidate) in line.candidates.iter().enumerate() {
                if line.excluded.contains(&c) {
                    continue;
                }
                let pin = line.pinned.as_ref().filter(|p| p.candidate == c);
                let part = &candidate.part;
                let supply = input.supply;
                // One unit per orderable number the offers name.
                let mut numbers = supply.orderable(line.draw.as_ref(), &part.manufacturer, &part.mpn);
                if let Some(pin) = pin {
                    if !numbers.iter().any(|n| n.mpn.eq_ignore_ascii_case(&pin.mpn)) {
                        numbers.push(Orderable::unoffered(&pin.mpn));
                    }
                } else if numbers.is_empty() {
                    numbers.push(Orderable::unoffered(&part.mpn));
                }
                for of in numbers {
                    let pinned_here = pin.filter(|p| of.mpn.eq_ignore_ascii_case(&p.mpn));
                    let of_mpn = of.mpn.clone();
                    let unit = unit_of(&mut units, &line.draw, &part.manufacturer, of);
                    if let Some(offer) = pinned_here.and_then(|p| p.offer.clone()) {
                        units[unit].pinned_offer = Some(offer);
                    }
                    let placed = line.placed.as_ref().filter(|p| p.candidate == c);
                    if pinned_here.is_some() || placed.is_some_and(|p| of_mpn.eq_ignore_ascii_case(&p.mpn)) {
                        fixed_at = Some(opts.len());
                    }
                    let mut open = line.boards.max(1);
                    for (layer, &pieces) in pinned_here.iter().flat_map(|p| &p.own) {
                        // A shelf may have fewer by now, or a merge may have given its pieces away twice.
                        let gone = spoken.entry((units[unit].group, layer.as_str())).or_default();
                        let there = units[unit].stock(layer).saturating_sub(*gone);
                        let keep = pieces.min(open).min(there);
                        if keep > 0 {
                            *gone += keep;
                            open -= keep;
                            *units[unit].kept.entry(layer.clone()).or_default() += keep;
                            keeps.insert(layer.clone(), keep);
                        }
                    }
                    opts.push(Opt { candidate: c, unit });
                    terms.push(input.profile.prefer * line.boards.max(1) as f64 * candidate.lost());
                }
            }
            fixed.push(fixed_at);
            kept.push(keeps);
            options.push(opts);
            prefer.push(terms);
        }
        Problem {
            input,
            units,
            groups,
            options,
            fixed,
            kept,
            prefer,
            costs: RefCell::new(BTreeMap::new()),
        }
    }

    /// How many pieces `lines` need together.
    fn pieces(&self, lines: &[usize]) -> u64 {
        let boards = lines.iter().map(|&l| self.input.demand.lines[l].boards.max(1));
        boards.fold(0, u64::saturating_add)
    }

    /// What every unit in use costs. Units of one part share what the layers have of it.
    fn costs(&self, users: &BTreeMap<usize, Vec<usize>>) -> BTreeMap<usize, UnitCost> {
        let groups: BTreeSet<usize> = users.keys().map(|&unit| self.units[unit].group).collect();
        let mut out = BTreeMap::new();
        for group in groups {
            let units = &self.groups[group];
            let needs = units
                .iter()
                .map(|u| users.get(u).map_or(0, |lines| self.pieces(lines)));
            let costs = self.group_costs(group, needs.collect());
            out.extend(
                units
                    .iter()
                    .copied()
                    .zip(costs)
                    .filter(|(u, _)| users.contains_key(u)),
            );
        }
        out
    }

    /// Serves the units of a group one after the other, in the order that costs the whole build least: whoever has no
    /// other source, or a dear one, goes before the others. What locked lines have is not up for this.
    fn group_costs(&self, group: usize, needs: Vec<u64>) -> Vec<UnitCost> {
        let key = (group, needs);
        if let Some(known) = self.costs.borrow().get(&key) {
            return known.clone();
        }
        let needs = &key.1;
        let mut order: Vec<usize> = (0..needs.len()).filter(|&i| needs[i] > 0).collect();
        let mut best = self.served(group, needs, &order);
        let mut at = 1;
        while at < order.len() {
            let mut trial = order.clone();
            trial[..=at].rotate_right(1);
            let costs = self.served(group, needs, &trial);
            if better(sum(&costs), sum(&best)) {
                (order, best, at) = (trial, costs, 1);
            } else {
                at += 1;
            }
        }
        self.costs.borrow_mut().insert(key, best.clone());
        best
    }

    fn served(&self, group: usize, needs: &[u64], order: &[usize]) -> Vec<UnitCost> {
        let units = &self.groups[group];
        let mut out = vec![UnitCost::default(); needs.len()];
        let mut used = Used::default();
        for (layer, &pieces) in units.iter().flat_map(|&u| &self.units[u].kept) {
            used.take(layer, pieces);
        }
        for &i in order {
            let unit = &self.units[units[i]];
            let cost = self.unit_cost(unit, needs[i], &used);
            for taken in &cost.taken {
                let kept = unit.kept.get(&taken.layer).copied().unwrap_or_default();
                used.take(&taken.layer, taken.quantity.saturating_sub(kept));
            }
            if let Some(offer) = unit.offer(&cost) {
                used.offers.push((OfferId::from(&offer), cost.ordered));
            }
            out[i] = cost;
        }
        out
    }

    /// The cost of `needed` pieces of `u`: those its locked lines keep, and the rest from what is not `used`.
    fn unit_cost(&self, u: &Unit, needed: u64, used: &Used) -> UnitCost {
        let profile = self.input.profile;
        let tiers = used.left(&u.tiers);
        let mut open = needed;
        let mut taken = Vec::new();
        for (layer, &pieces) in &u.kept {
            let pieces = pieces.min(open);
            open -= pieces;
            add(&mut taken, layer, pieces);
        }
        let drawn = draw(&tiers, open, u.pinned_offer.as_ref());
        for more in &drawn.taken {
            add(&mut taken, &more.layer, more.quantity);
        }
        let buy = drawn.buy;
        let mut base = Breakdown {
            parts: profile.distinct_part,
            ..Breakdown::default()
        };
        if !profile.preferred_manufacturer(&u.manufacturer) {
            base.policy += profile.non_preferred;
        }
        if buy == 0 {
            return UnitCost {
                cost: base,
                taken,
                ..UnitCost::default()
            };
        }
        let held = u.tiers.iter().filter_map(|tier| match tier {
            Tier::Stock(stock) => {
                let own = u.kept.get(&stock.layer).copied().unwrap_or_default();
                let others = used.of(&stock.layer).saturating_sub(own);
                Some(Taken {
                    layer: stock.layer.clone(),
                    quantity: others.min(stock.quantity),
                })
            }
            Tier::Offers(_) => None,
        });
        let held: Vec<Taken> = held.filter(|t| t.quantity > 0).collect();
        let tier = drawn.tier.unwrap_or(usize::MAX);
        let offers = match tiers.get(tier) {
            Some(Tier::Offers(offers)) => &offers[..],
            _ => &[],
        };
        let pinned = u
            .pinned_offer
            .as_ref()
            .and_then(|p| offers.iter().position(|o| p.is(o)));
        let mut best: Option<(usize, Breakdown)> = None;
        for (i, offer) in offers.iter().enumerate() {
            if pinned.is_some_and(|p| p != i) {
                continue;
            }
            let Some(ext) = offer.extended_price(buy) else {
                continue;
            };
            let mut cost = base;
            cost.price = profile.price * money(ext);
            if offer.in_stock(buy) {
                let ratio = offer.stock as f64 / buy as f64;
                let span = (profile.stock_target - 1.0).max(f64::MIN_POSITIVE);
                let comfort = ((ratio - 1.0) / span).clamp(0.0, 1.0);
                cost.stock = profile.stock * (1.0 - comfort);
            } else {
                cost.unavailable = profile.unavailable;
            }
            if !profile.preferred_distributor(&offer.distributor) {
                cost.policy += profile.non_preferred;
            }
            for (attribute, fee) in &profile.fees {
                let hit = attribute
                    .split_once('=')
                    .is_some_and(|(k, v)| offer.attributes.get(k).is_some_and(|a| a.eq_ignore_ascii_case(v)));
                if hit {
                    cost.parts += fee;
                }
            }
            let wins = match &best {
                None => true,
                Some((b, bc)) => match cost.total().total_cmp(&bc.total()) {
                    Ordering::Less => true,
                    Ordering::Greater => false,
                    Ordering::Equal => {
                        let o = &offers[*b];
                        (&offer.distributor, &offer.sku) < (&o.distributor, &o.sku)
                    }
                },
            };
            if wins {
                best = Some((i, cost));
            }
        }
        match best {
            Some((i, cost)) => UnitCost {
                cost,
                offer: Some((tier, i)),
                taken,
                ordered: offers[i].order_quantity(buy),
                is_short: !offers[i].in_stock(buy),
                held,
            },
            None => {
                // No offer at all is worse than an offer out of stock, which can at least be ordered.
                base.unavailable = 2.0 * profile.unavailable;
                UnitCost {
                    cost: base,
                    taken,
                    held,
                    ..UnitCost::default()
                }
            }
        }
    }

    /// Lines per unit, in line order.
    fn users(&self, state: &State) -> BTreeMap<usize, Vec<usize>> {
        let mut users: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (line, opt) in state.iter().enumerate() {
            if let Some(o) = opt {
                users.entry(self.options[line][*o].unit).or_default().push(line);
            }
        }
        users
    }

    fn total(&self, state: &State) -> f64 {
        self.total_with(state, &self.costs(&self.users(state)))
    }

    fn total_with(&self, state: &State, costs: &BTreeMap<usize, UnitCost>) -> f64 {
        let mut total = sum(costs.values());
        for (line, opt) in state.iter().enumerate() {
            if let Some(o) = opt {
                total += self.prefer[line][*o];
            }
        }
        total
    }

    /// Each line in turn, locked and most constrained first, takes the option that adds least to what is
    /// assigned; a locked line takes its lock.
    fn start(&self) -> State {
        let n = self.options.len();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&l| (self.fixed[l].is_none(), self.options[l].len()));
        let mut state: State = vec![None; n];
        for line in order {
            if let Some(o) = self.fixed[line] {
                state[line] = Some(o);
                continue;
            }
            let mut best: Option<(f64, usize)> = None;
            for o in 0..self.options[line].len() {
                state[line] = Some(o);
                let t = self.total(&state);
                if best.is_none_or(|(b, _)| better(t, b)) {
                    best = Some((t, o));
                }
            }
            state[line] = best.map(|(_, o)| o);
        }
        state
    }

    /// Moves single lines to their best option; whether any moved.
    fn single_moves(&self, state: &mut State) -> bool {
        let mut moved = false;
        for line in 0..state.len() {
            if self.fixed[line].is_some() || self.options[line].len() < 2 {
                continue;
            }
            let current = state[line];
            let mut best = (self.total(state), current);
            for o in 0..self.options[line].len() {
                if Some(o) == current {
                    continue;
                }
                state[line] = Some(o);
                let t = self.total(state);
                if better(t, best.0) {
                    best = (t, Some(o));
                }
            }
            state[line] = best.1;
            moved |= best.1 != current;
        }
        moved
    }

    /// Moves every line of a part to another part all of them can take, when that is better; whether
    /// any moved. This is how instances come to share a part when one alone would not move.
    fn group_moves(&self, state: &mut State) -> bool {
        let mut moved = false;
        let units: Vec<usize> = self.users(state).into_keys().collect();
        for unit in units {
            let lines = self.users(state).remove(&unit).unwrap_or_default();
            if lines.len() < 2 || lines.iter().any(|&l| self.fixed[l].is_some()) {
                continue;
            }
            let current_total = self.total(state);
            let mut best: Option<(f64, Vec<usize>)> = None;
            let targets: Vec<usize> = self.options[lines[0]].iter().map(|o| o.unit).collect();
            for target in targets {
                if target == unit {
                    continue;
                }
                let picks: Option<Vec<usize>> = lines
                    .iter()
                    .map(|&l| self.options[l].iter().position(|o| o.unit == target))
                    .collect();
                let Some(picks) = picks else { continue };
                let mut trial = state.clone();
                for (&l, &o) in lines.iter().zip(&picks) {
                    trial[l] = Some(o);
                }
                let t = self.total(&trial);
                if better(t, best.as_ref().map_or(current_total, |(b, _)| *b)) {
                    best = Some((t, picks));
                }
            }
            if let Some((_, picks)) = best {
                for (&l, &o) in lines.iter().zip(&picks) {
                    state[l] = Some(o);
                }
                moved = true;
            }
        }
        moved
    }

    /// The pieces of `taken` that each of `members` gets: first what a lock gave it, then the rest in line order.
    fn shares(&self, taken: &[Taken], members: &[usize]) -> Vec<Vec<Taken>> {
        let mut left = taken.to_vec();
        let mut own = vec![Vec::new(); members.len()];
        for (own, &l) in own.iter_mut().zip(members) {
            for (layer, &pieces) in &self.kept[l] {
                hand_out(&mut left, own, layer, pieces);
            }
        }
        for (own, &l) in own.iter_mut().zip(members) {
            let had = own
                .iter()
                .map(|t: &Taken| t.quantity)
                .fold(0, u64::saturating_add);
            let mut open = self.pieces(&[l]).saturating_sub(had);
            for from in taken {
                open -= hand_out(&mut left, own, &from.layer, open);
            }
        }
        own
    }

    fn result(&self, state: &State) -> Assignment {
        let lines = &self.input.demand.lines;
        let users = self.users(state);
        let costs = self.costs(&users);
        let current = self.total_with(state, &costs);
        let mut total = Breakdown::default();
        let mut purchases = Vec::new();
        let mut shares: BTreeMap<usize, Vec<Taken>> = BTreeMap::new();
        for (&unit, members) in &users {
            let needed = self.pieces(members);
            let c = costs.get(&unit).cloned().unwrap_or_default();
            shares.extend(members.iter().copied().zip(self.shares(&c.taken, members)));
            total.add(&c.cost);
            let u = &self.units[unit];
            let mut references: Vec<String> = members.iter().map(|&l| lines[l].path.clone()).collect();
            references.sort();
            purchases.push(Purchase {
                manufacturer: u.manufacturer.clone(),
                mpn: u.mpn.clone(),
                references,
                needed,
                from_stock: c.stocked(),
                taken: c.taken.clone(),
                offer: u.offer(&c),
                ordered: c.ordered,
                cost: c.cost,
            });
        }
        purchases.sort_by(|a, b| (&a.manufacturer, &a.mpn).cmp(&(&b.manufacturer, &b.mpn)));
        let mut assigned = Vec::new();
        for (l, line) in lines.iter().enumerate() {
            let Some(o) = state[l] else {
                total.add(&Breakdown::default());
                let reason = if line.note.is_empty() {
                    "every part that satisfies the instance breaks a check".to_owned()
                } else {
                    line.note.clone()
                };
                assigned.push(Assigned {
                    path: line.path.clone(),
                    choice: None,
                    reason,
                    breakdown: Breakdown::default(),
                    others: Vec::new(),
                    alternates: Vec::new(),
                });
                continue;
            };
            let opt = self.options[l][o];
            let members = users.get(&opt.unit).cloned().unwrap_or_default();
            let needed = self.pieces(&members);
            let c = costs.get(&opt.unit).cloned().unwrap_or_default();
            let share = c.cost.scaled(1.0 / members.len().max(1) as f64);
            let mut breakdown = share;
            breakdown.prefer += self.prefer[l][o];
            total.prefer += self.prefer[l][o];
            let u = &self.units[opt.unit];
            let mut shared_with: Vec<String> = members.iter().map(|&m| lines[m].path.clone()).collect();
            shared_with.sort();
            let choice = Choice {
                candidate: opt.candidate,
                manufacturer: u.manufacturer.clone(),
                mpn: u.mpn.clone(),
                offer: u.offer(&c),
                from_stock: c.stocked(),
                taken: c.taken.clone(),
                own: shares.remove(&l).unwrap_or_default(),
                needed,
                shared_with,
            };
            let mut others = Vec::new();
            let mut trial = state.clone();
            for (k, other) in self.options[l].iter().enumerate() {
                if k == o || other.unit == opt.unit {
                    continue;
                }
                trial[l] = Some(k);
                let theirs = self.costs(&self.users(&trial));
                let delta = (self.total_with(&trial, &theirs) - current).max(0.0);
                let ou = &self.units[other.unit];
                others.push(Ranked {
                    candidate: other.candidate,
                    manufacturer: ou.manufacturer.clone(),
                    mpn: ou.mpn.clone(),
                    offer: theirs.get(&other.unit).and_then(|c| ou.offer(c)),
                    delta,
                });
            }
            others.sort_by(|a, b| a.delta.total_cmp(&b.delta).then_with(|| a.mpn.cmp(&b.mpn)));
            let chosen_package = &line.candidates[opt.candidate].package;
            let mut alternates: Vec<Ranked> = others
                .iter()
                .filter(|r| {
                    !chosen_package.is_empty() && line.candidates[r.candidate].package == *chosen_package
                })
                // Two makers may use one number.
                .filter(|r| {
                    !mpn_matches(&r.mpn, &choice.mpn)
                        || line.candidates[r.candidate].component != line.candidates[opt.candidate].component
                })
                // With supply data, a part nobody offers is no alternate to buy.
                .filter(|r| r.offer.is_some() || !self.input.supply.is_known())
                .cloned()
                .collect();
            // Another maker helps when this one cannot deliver, and the same value asks for no second thought. The sort
            // is stable: among equals the cheaper one stays first.
            let chosen = &line.candidates[opt.candidate];
            alternates.sort_by_key(|r| {
                let is_same_maker = r.manufacturer.eq_ignore_ascii_case(&choice.manufacturer);
                (is_same_maker, !line.candidates[r.candidate].has_value_of(chosen))
            });
            alternates.truncate(self.input.profile.alternates);
            let reason = self.reason(l, &choice, &c, others.first());
            assigned.push(Assigned {
                path: line.path.clone(),
                choice: Some(choice),
                reason,
                breakdown,
                others,
                alternates,
            });
        }
        Assignment {
            lines: assigned,
            purchases,
            total,
        }
    }

    fn reason(&self, l: usize, choice: &Choice, cost: &UnitCost, runner_up: Option<&Ranked>) -> String {
        let line = &self.input.demand.lines[l];
        let mut parts = Vec::new();
        if let Some(placed) = &line.placed {
            let with: Vec<String> = placed.with.iter().map(|p| format!("`{p}`")).collect();
            let with = with.join(" and ");
            parts.push(match placed.how {
                Placing::Cheapest => format!("lowest cost of the parts that fit together with {with}"),
                Placing::CheapestFound => {
                    format!("lowest cost found of the parts that fit together with {with}, the search was cut short")
                }
                Placing::Nearest => format!("nothing fits together with {with}, this is the nearest"),
            });
        } else if self.fixed[l].is_some() {
            parts.push("kept from zap.lock".to_owned());
        } else if line.candidates.len() == 1 && line.candidates[0].family.is_empty() {
            parts.push("curated part".to_owned());
        } else {
            parts.push(format!(
                "lowest cost of {} part{} that satisfy the instance",
                line.candidates.len(),
                if line.candidates.len() == 1 { "" } else { "s" }
            ));
        }
        let others: Vec<&String> = choice.shared_with.iter().filter(|p| **p != line.path).collect();
        if !others.is_empty() {
            let names: Vec<&str> = others.iter().map(|s| s.as_str()).collect();
            parts.push(format!("shared with {}", names.join(", ")));
        }
        let needed = choice.needed;
        for taken in &choice.taken {
            parts.push(format!("{} of {needed} from {}", taken.quantity, taken.layer));
        }
        for held in &cost.held {
            parts.push(format!(
                "{} in {} are for other stages",
                held.quantity, held.layer
            ));
        }
        match &choice.offer {
            Some(offer) => {
                let buy = needed - choice.from_stock;
                let price = offer.unit_price(buy).map(|p| p.to_string()).unwrap_or_default();
                let stock = if cost.is_short {
                    "not in stock for the build"
                } else {
                    "in stock"
                };
                let at = match offer.layer.as_str() {
                    layer if layer.is_empty() || layer.eq_ignore_ascii_case(&offer.distributor) => {
                        offer.distributor.clone()
                    }
                    layer => format!("{} ({layer})", offer.distributor),
                };
                parts.push(format!(
                    "{price} {} each for {} at {at}, {stock}",
                    offer.currency, cost.ordered
                ));
            }
            None if choice.from_stock < needed => parts.push(match &line.draw {
                Some(draw) => {
                    let layers: Vec<String> = draw.layers.iter().map(ToString::to_string).collect();
                    format!("no offer in {}", layers.join(", "))
                }
                None => "no offer in the supply snapshot".to_owned(),
            }),
            None => {}
        }
        if let Some(r) = runner_up.filter(|_| self.fixed[l].is_none()) {
            let is_same_number = mpn_matches(&r.mpn, &choice.mpn);
            let maker = if is_same_number {
                format!("{} ", r.manufacturer)
            } else {
                String::new()
            };
            parts.push(format!("next {maker}{} +{:.4}", r.mpn, r.delta));
        }
        parts.join("; ")
    }
}
