//! Relations between symbols: rows, columns, grids, orders, distances and mirror images. The sheet is arranged without
//! them first; what they name then moves from there, as little as they ask for, and is held while the rest is arranged
//! around it. Symbols with a stated position do not move. No relation puts a symbol on another one: the one on top goes
//! to the nearest free place where its relations still hold.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::math::{hypot, sqrt};
use zap_base::num::{Nm, Point2};
use zap_geom::schematic::symbol::{self, Sym};
use zap_geom::schematic::{Arranged, Laid, Metrics, Sheet, Xf, Xy, add, length, round_down, round_up};
use zap_model::schematic::Options;
use zap_model::{Path, PlaceAxis, SchRule, grid_cell};

/// Relations that hold after this many rounds hold; others contradict each other.
const ROUNDS: usize = 16;
/// The room between two neighbours that a relation puts beside each other, in squares.
const GAP: i64 = 4;

/// The nearest free place is looked for this many squares around a symbol at most.
const FAR: i64 = 96;

type Rect = (Xy, Xy);
/// The symbols of a sheet while relations move them.
struct Moving<'a> {
    at: Vec<Xy>,
    /// The box of each symbol about its origin.
    boxes: Vec<(Xy, Xy)>,
    /// What each symbol draws itself, without the room for its labels, about its origin.
    bodies: Vec<Rect>,
    stays: Vec<bool>,
    /// A relation may move it.
    moves: Vec<bool>,
    /// It has its place before the rest is arranged.
    solid: Vec<bool>,
    index: BTreeMap<&'a Path, usize>,
    raster: i64,
    gap: i64,
}

fn whole(v: f64) -> i64 {
    zap_base::num::round::round_f64_to_i64(v).unwrap_or(i64::MAX)
}

fn get(p: Xy, axis: PlaceAxis) -> i64 {
    match axis {
        PlaceAxis::X => p.0,
        PlaceAxis::Y => p.1,
    }
}

impl Moving<'_> {
    fn set(&mut self, s: usize, axis: PlaceAxis, v: i64) {
        if self.stays[s] {
            return;
        }
        let v = round_down(v + self.raster / 2, self.raster);
        match axis {
            PlaceAxis::X => self.at[s].0 = v,
            PlaceAxis::Y => self.at[s].1 = v,
        }
    }

    fn on_sheet(&self, parts: &[Path]) -> Vec<usize> {
        parts.iter().filter_map(|p| self.index.get(p).copied()).collect()
    }

    /// How far the origin of `b` is from that of `a` in the direction `sign` when they lie next to each other.
    fn beside(&self, a: usize, b: usize, axis: PlaceAxis, sign: i64) -> i64 {
        let (lo, hi) = if sign > 0 { (b, a) } else { (a, b) };
        get(self.boxes[hi].1, axis) - get(self.boxes[lo].0, axis) + self.gap
    }

    /// Pushes neighbours apart along `axis` until they lie in the order of `list`, ascending for `sign` 1.
    fn separate(&mut self, list: &[usize], axis: PlaceAxis, sign: i64) {
        for w in list.windows(2) {
            let (a, b) = (w[0], w[1]);
            let least = self.beside(a, b, axis, sign);
            let here = get(self.at[a], axis);
            if (get(self.at[b], axis) - here) * sign < least {
                self.set(b, axis, here + sign * least);
            }
        }
        // What lies before a symbol that stays gives way to it.
        for w in list.windows(2).rev() {
            let (a, b) = (w[0], w[1]);
            let least = self.beside(a, b, axis, sign);
            let there = get(self.at[b], axis);
            if (there - get(self.at[a], axis)) * sign < least {
                self.set(a, axis, there - sign * least);
            }
        }
    }

    fn apply(&mut self, rule: &SchRule) {
        match rule {
            SchRule::Align {
                parts,
                along,
                listed,
                pitch,
            } => {
                let mut list = self.on_sheet(parts);
                // The first that stays leads, else the first.
                let lead = list.iter().position(|s| self.stays[*s]).unwrap_or(0);
                let Some(&leader) = list.get(lead) else { return };
                let across = along.other();
                let line = get(self.at[leader], across);
                for &s in &list {
                    self.set(s, across, line);
                }
                // A column runs down.
                let sign = if *listed && *along == PlaceAxis::Y { -1 } else { 1 };
                if let Some(pitch) = pitch {
                    let start = get(self.at[leader], *along);
                    for (i, &s) in list.iter().enumerate() {
                        let steps = i as i64 - lead as i64;
                        self.set(s, *along, start + sign * steps * pitch.0);
                    }
                    return;
                }
                if !listed {
                    list.sort_by_key(|s| (get(self.at[*s], *along), *s));
                }
                self.separate(&list, *along, sign);
            }
            SchRule::Order { parts, along } => {
                let list = self.on_sheet(parts);
                self.separate(&list, *along, 1);
            }
            SchRule::Distribute { parts, along } => self.distribute(parts, *along),
            SchRule::Offset { a, b, axis, min, max } => {
                let (Some(&a), Some(&b)) = (self.index.get(a), self.index.get(b)) else {
                    return;
                };
                let (from, to) = (get(self.at[a], *axis), get(self.at[b], *axis));
                let mut want = to - from;
                want = max.map_or(want, |m| want.min(m.0));
                want = min.map_or(want, |m| want.max(m.0));
                if want == to - from {
                    return;
                }
                if self.stays[b] {
                    self.set(a, *axis, to - want);
                } else {
                    self.set(b, *axis, from + want);
                }
            }
            SchRule::Dist { a, b, min, max } => self.dist((a, b), (*min, *max)),
            SchRule::Gap { a, b, min, max } => self.keep_gap((a, b), (*min, *max)),
            SchRule::Mirror { a, b, along, at } => {
                let (Some(&a), Some(&b)) = (self.index.get(a), self.index.get(b)) else {
                    return;
                };
                let (from, to) = if self.stays[b] { (b, a) } else { (a, b) };
                let across = along.other();
                self.set(to, *along, get(self.at[from], *along));
                self.set(to, across, 2 * at.0 - get(self.at[from], across));
            }
            SchRule::Grid { parts, pitch } => {
                let list = self.on_sheet(parts);
                let lead = list.iter().position(|s| self.stays[*s]).unwrap_or(0);
                let Some(&leader) = list.get(lead) else { return };
                let size = |s: &usize| {
                    let (lo, hi) = self.boxes[*s];
                    (hi.0 - lo.0).max(hi.1 - lo.1)
                };
                let room = list.iter().map(size).max().unwrap_or(0) + self.gap;
                let step = pitch.map_or(round_up(room, self.raster), |p| p.0);
                let cell = |i: usize| {
                    let (column, row) = grid_cell(i, list.len());
                    (column as i64 * step, -(row as i64) * step)
                };
                let (own, start) = (cell(lead), self.at[leader]);
                for (i, &s) in list.iter().enumerate() {
                    let to = cell(i);
                    self.set(s, PlaceAxis::X, start.0 + to.0 - own.0);
                    self.set(s, PlaceAxis::Y, start.1 + to.1 - own.1);
                }
            }
        }
    }

    /// Lets the relations move their symbols until all hold or [`ROUNDS`] are over.
    fn relax(&mut self, rules: &[&SchRule]) {
        for _ in 0..ROUNDS {
            let before = self.at.clone();
            rules.iter().for_each(|r| self.apply(r));
            if self.at == before {
                break;
            }
        }
    }

    /// Whether the symbols meet `rule`, up to a step of the raster they lie on.
    fn holds(&self, rule: &SchRule) -> bool {
        let at = |p: &Path| {
            let (x, y) = self.at[*self.index.get(p)?];
            Some(Point2::new(Nm(x), Nm(y)))
        };
        match rule {
            SchRule::Gap { a, b, min, max } => {
                let ends = self.index.get(a).zip(self.index.get(b));
                ends.is_none_or(|(a, b)| {
                    let gap = self.gap(*a, *b);
                    min.is_none_or(|m| m.0 <= gap + self.raster)
                        && max.is_none_or(|m| gap - self.raster <= m.0)
                })
            }
            rule => rule.admits(at, Nm(self.raster)),
        }
    }

    fn overlap(&self, of: &[Rect], a: usize, b: usize) -> bool {
        let place = |s: usize| (add(of[s].0, self.at[s]), add(of[s].1, self.at[s]));
        let (a, b) = (place(a), place(b));
        a.0.0 < b.1.0 && b.0.0 < a.1.0 && a.0.1 < b.1.1 && b.0.1 < a.1.1
    }

    /// The symbols that lie on each other, one of which a relation may move.
    fn stacked(&self) -> Vec<(usize, usize)> {
        let solid: Vec<usize> = (0..self.at.len()).filter(|s| self.solid[*s]).collect();
        let mut out = Vec::new();
        for (i, &a) in solid.iter().enumerate() {
            let others = solid[i + 1..].iter().filter(|b| self.moves[a] || self.moves[**b]);
            out.extend(
                others
                    .filter(|b| self.overlap(&self.bodies, a, **b))
                    .map(|b| (a, *b)),
            );
        }
        out
    }

    /// Takes symbols that lie on each other apart, as far as `rules` allow it.
    fn unstack(&mut self, rules: &[&SchRule]) {
        let mut stuck: BTreeSet<(usize, usize)> = BTreeSet::new();
        // Each round leaves fewer pairs or one more that is stuck.
        while let Some(pair) = self.stacked().into_iter().find(|p| !stuck.contains(p)) {
            if !self.move_free(pair, rules) && !self.around(pair, rules) {
                stuck.insert(pair);
            }
        }
    }

    /// Moves one of `pair` to the nearest place clear of every symbol where the relations it met still hold: with room
    /// for its labels if there is such a place. Whether there is one.
    fn move_free(&mut self, (a, b): (usize, usize), rules: &[&SchRule]) -> bool {
        let extent = |s: usize| {
            let (lo, hi) = self.boxes[s];
            (hi.0 - lo.0).max(hi.1 - lo.1)
        };
        let square = self.gap / GAP;
        let reach = (2 * (extent(a) + extent(b))).min(FAR * square) / self.raster;
        let mut steps: Vec<Xy> = (-reach..=reach)
            .flat_map(|x| (-reach..=reach).map(move |y| (x, y)))
            .collect();
        steps.sort_unstable_by_key(|(x, y)| (x * x + y * y, *y, *x));
        for labels in [true, false] {
            let mut best: Option<(i64, usize, Xy)> = None;
            for s in [b, a] {
                if !self.moves[s] {
                    continue;
                }
                let from = self.at[s];
                let own: Vec<&SchRule> = rules
                    .iter()
                    .copied()
                    .filter(|r| r.parts().iter().any(|p| self.index.get(p) == Some(&s)) && self.holds(r))
                    .collect();
                let found = steps.iter().find(|(x, y)| {
                    self.at[s] = add(from, (x * self.raster, y * self.raster));
                    let of = if labels { &self.boxes } else { &self.bodies };
                    (0..self.at.len()).all(|o| o == s || !self.solid[o] || !self.overlap(of, s, o))
                        && own.iter().all(|r| self.holds(r))
                });
                let to = self.at[s];
                self.at[s] = from;
                if let Some((x, y)) = found
                    && best.is_none_or(|b| x * x + y * y < b.0)
                {
                    best = Some((x * x + y * y, s, to));
                }
            }
            if let Some((_, s, to)) = best {
                self.at[s] = to;
                return true;
            }
        }
        false
    }

    /// Moves one of `pair` past the other and lets what is related follow, the way that moves least. Whether that leaves
    /// fewer symbols on each other and every relation met that was.
    fn around(&mut self, (a, b): (usize, usize), rules: &[&SchRule]) -> bool {
        let stacked = self.stacked().len();
        let met: Vec<&SchRule> = rules.iter().copied().filter(|r| self.holds(r)).collect();
        let start = self.at.clone();
        let mut best: Option<(i64, Vec<Xy>)> = None;
        for (s, other) in [(b, a), (a, b)] {
            if !self.moves[s] {
                continue;
            }
            for axis in [PlaceAxis::X, PlaceAxis::Y] {
                for sign in [1, -1] {
                    let to = get(start[other], axis) + sign * self.beside(other, s, axis, sign);
                    self.set(s, axis, to);
                    self.relax(rules);
                    let way: i64 = start.iter().zip(&self.at).map(|(p, q)| length(*p, *q)).sum();
                    if self.stacked().len() < stacked
                        && met.iter().all(|r| self.holds(r))
                        && best.as_ref().is_none_or(|b| way < b.0)
                    {
                        best = Some((way, self.at.clone()));
                    }
                    self.at.clone_from(&start);
                }
            }
        }
        let found = best.is_some();
        if let Some((_, at)) = best {
            self.at = at;
        }
        found
    }
    /// The room between two symbols along both axes; below zero where they overlap along one.
    fn room(&self, a: usize, b: usize) -> Xy {
        let along = |axis| {
            let low = |s: usize| get(self.at[s], axis) + get(self.boxes[s].0, axis);
            let high = |s: usize| get(self.at[s], axis) + get(self.boxes[s].1, axis);
            (low(b) - high(a)).max(low(a) - high(b))
        };
        (along(PlaceAxis::X), along(PlaceAxis::Y))
    }

    /// How far two symbols are apart, edge to edge.
    fn gap(&self, a: usize, b: usize) -> i64 {
        let (x, y) = self.room(a, b);
        whole(hypot(x.max(0) as f64, y.max(0) as f64))
    }

    /// Moves `s` by whole steps of the raster along `axis`: by `by` or a little more.
    fn shift(&mut self, s: usize, axis: PlaceAxis, by: i64) {
        let by = by.signum() * round_up(by.abs(), self.raster);
        self.set(s, axis, get(self.at[s], axis) + by);
    }

    fn keep_gap(&mut self, (a, b): (&Path, &Path), (min, max): (Option<Nm>, Option<Nm>)) {
        let (Some(&a), Some(&b)) = (self.index.get(a), self.index.get(b)) else {
            return;
        };
        let (s, other) = if self.stays[a] { (b, a) } else { (a, b) };
        let middle = |m: &Self, s: usize, axis| {
            2 * get(m.at[s], axis) + get(m.boxes[s].0, axis) + get(m.boxes[s].1, axis)
        };
        // The way from the other symbol to the one that moves.
        let away = |m: &Self, axis| {
            if middle(m, s, axis) < middle(m, other, axis) {
                -1
            } else {
                1
            }
        };
        let far = self.gap(a, b);
        let (x, y) = self.room(a, b);
        // The axis along which more is between them.
        let (axis, most, least) = if x >= y {
            (PlaceAxis::X, x, y)
        } else {
            (PlaceAxis::Y, y, x)
        };
        let least = least.max(0);
        let leg = |to: i64| {
            whole(sqrt(
                (to as f64 * to as f64 - least as f64 * least as f64).max(0.0),
            ))
        };
        if let Some(max) = max.map(|m| m.0).filter(|m| far > *m) {
            if least > max {
                let across = axis.other();
                self.shift(s, across, -away(self, across) * (least - max));
                self.shift(s, axis, -away(self, axis) * most);
            } else {
                self.shift(s, axis, -away(self, axis) * (most - leg(max)));
            }
        } else if let Some(min) = min.map(|m| m.0).filter(|m| far < *m) {
            self.shift(s, axis, away(self, axis) * (leg(min) - most));
        }
    }

    fn dist(&mut self, (a, b): (&Path, &Path), (min, max): (Option<Nm>, Option<Nm>)) {
        let (Some(&a), Some(&b)) = (self.index.get(a), self.index.get(b)) else {
            return;
        };
        let (s, other) = if self.stays[b] { (a, b) } else { (b, a) };
        let (x, y) = (self.at[s].0 - self.at[other].0, self.at[s].1 - self.at[other].1);
        let far = whole(hypot(x as f64, y as f64));
        let mut want = max.map_or(far, |m| far.min(m.0));
        want = min.map_or(want, |m| want.max(m.0));
        if (want - far).abs() <= self.raster / 2 {
            return;
        }
        // One axis keeps what it has where the distance leaves room for it.
        let (axis, most, least) = if x.abs() >= y.abs() {
            (PlaceAxis::X, x, y)
        } else {
            (PlaceAxis::Y, y, x)
        };
        let least = if least.abs() < want { least } else { 0 };
        let leg = whole(sqrt(want as f64 * want as f64 - least as f64 * least as f64));
        let sign = if most < 0 { -1 } else { 1 };
        self.set(s, axis, get(self.at[other], axis) + sign * leg);
        self.set(s, axis.other(), get(self.at[other], axis.other()) + least);
    }
    /// Equal gaps between the symbols, in the order they lie in, between the first and the last.
    fn distribute(&mut self, parts: &[Path], axis: PlaceAxis) {
        let mut list = self.on_sheet(parts);
        list.sort_by_key(|s| (get(self.at[*s], axis), *s));
        self.separate(&list, axis, 1);
        let (Some(&first), Some(&last), count) = (list.first(), list.last(), list.len() as i64) else {
            return;
        };
        if count < 3 {
            return;
        }
        let low = |m: &Self, s: usize| get(m.at[s], axis) + get(m.boxes[s].0, axis);
        let high = |m: &Self, s: usize| get(m.at[s], axis) + get(m.boxes[s].1, axis);
        let size = |m: &Self, s: usize| get(m.boxes[s].1, axis) - get(m.boxes[s].0, axis);
        let inner: i64 = list[1..list.len() - 1].iter().map(|s| size(self, *s)).sum();
        let room = low(self, last) - high(self, first) - inner;
        let mut before = high(self, first);
        for (i, &s) in list.iter().enumerate().take(list.len() - 1).skip(1) {
            let start = before + room * i as i64 / (count - 1);
            before += size(self, s);
            self.set(s, axis, start - get(self.boxes[s].0, axis));
        }
    }
}

/// The symbols of a sheet as they lie; `local` has them in their own frames.
fn lying<'a>(local: &[Sym], arranged: &'a Arranged<'_>, options: &Options, m: Metrics) -> Moving<'a> {
    let named: BTreeSet<&Path> = options.relations.iter().flat_map(SchRule::parts).collect();
    let stated = |sym: &Sym| options.placements.contains_key(&sym.instance);
    let solid = |s: usize, sym: &Sym| {
        Some(s) != arranged.tab
            && (stated(sym) || named.contains(&sym.instance) || options.held.contains_key(&sym.instance))
    };
    let body = |(sym, xf): (&Sym, &Xf)| {
        let about = Xf { off: (0, 0), ..*xf };
        let areas = symbol::keep_outs(sym, m)
            .into_iter()
            .map(|(a, b)| about.area(a, b));
        let around = areas.reduce(|a, b| {
            (
                (a.0.0.min(b.0.0), a.0.1.min(b.0.1)),
                (a.1.0.max(b.1.0), a.1.1.max(b.1.1)),
            )
        });
        around.unwrap_or_default()
    };
    let index: BTreeMap<&Path, usize> = arranged
        .syms
        .iter()
        .enumerate()
        .filter(|(s, _)| Some(*s) != arranged.tab)
        .map(|(s, sym)| (&sym.instance, s))
        .collect();
    Moving {
        at: arranged.offset.clone(),
        boxes: arranged.syms.iter().map(|s| (s.min, s.max)).collect(),
        bodies: local.iter().zip(&arranged.frames).map(body).collect(),
        moves: arranged
            .syms
            .iter()
            .map(|s| named.contains(&s.instance) && !stated(s))
            .collect(),
        solid: arranged
            .syms
            .iter()
            .enumerate()
            .map(|(s, sym)| solid(s, sym))
            .collect(),
        stays: arranged.syms.iter().map(stated).collect(),
        index,
        raster: m.raster(),
        gap: GAP * m.g,
    }
}

/// Which relations of `options` the symbols of a finished sheet do not meet, by their index. Symbols lie on a raster, so
/// a step of it is nothing.
pub fn unmet(laid: &Laid<'_>, options: &Options) -> Vec<usize> {
    let m = Metrics::of(options);
    let sheet = lying(&laid.sheet.local, &laid.arranged, options, m);
    let rules = options.relations.iter().enumerate();
    rules.filter(|(_, r)| !sheet.holds(r)).map(|(i, _)| i).collect()
}

/// The symbols of a finished sheet that relations of `options` leave on each other, with the index of the relation in the
/// way: without it one of the two had a free place; else the last that names one of them.
pub fn stacked(laid: &Laid<'_>, options: &Options) -> Vec<(usize, Path, Path)> {
    if options.relations.is_empty() {
        return Vec::new();
    }
    let m = Metrics::of(options);
    let mut sheet = lying(&laid.sheet.local, &laid.arranged, options, m);
    let rules: Vec<&SchRule> = options.relations.iter().collect();
    let mut out = Vec::new();
    for (a, b) in sheet.stacked() {
        let moved = |p: &&Path| {
            sheet
                .index
                .get(p)
                .is_some_and(|s| (*s == a || *s == b) && sheet.moves[*s])
        };
        let naming: Vec<usize> = (0..rules.len())
            .rev()
            .filter(|i| rules[*i].parts().iter().any(moved))
            .collect();
        let start = sheet.at.clone();
        let in_the_way = naming.iter().copied().find(|i| {
            let mut others = rules.clone();
            others.remove(*i);
            let free = sheet.move_free((a, b), &others);
            sheet.at.clone_from(&start);
            free
        });
        let path = |s: usize| laid.arranged.syms[s].instance.clone();
        if let Some(i) = in_the_way.or(naming.first().copied()) {
            out.push((i, path(a), path(b)));
        }
    }
    out
}

/// Where the symbols that the relations of `options` name are held, by instance.
pub(super) fn hold(
    sheet: &Sheet<'_>,
    arranged: &Arranged<'_>,
    options: &Options,
    m: Metrics,
) -> BTreeMap<Path, Xf> {
    if options.relations.is_empty() {
        return BTreeMap::new();
    }
    let mut moving = lying(&sheet.local, arranged, options, m);
    let rules: Vec<&SchRule> = options.relations.iter().collect();
    moving.relax(&rules);
    moving.unstack(&rules);
    let named = options.relations.iter().flat_map(SchRule::parts);
    named
        .filter_map(|p| {
            let s = *moving.index.get(p)?;
            let off = moving.at[s];
            Some((
                p.clone(),
                Xf {
                    off,
                    ..arranged.frames[s]
                },
            ))
        })
        .collect()
}
