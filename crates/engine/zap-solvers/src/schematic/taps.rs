//! Members leaving the buses: a pin on the net of a member joins the bus by a wire of its own that ends in a 45°
//! entry beside it, or far from the bus has a label. Where a net goes on elsewhere without a wire, the bus gets an entry
//! with its label.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::pieces::{self, Piece, Taken};
use super::{label_area, label_box};
use crate::schematic::maze::{Ahead, Maze};
use crate::schematic::rules::{ROUNDS, TAB_AREA, TAP_SPAN, TAP_WAYS};
use zap_geom::schematic::symbol;
use zap_geom::schematic::{
    Arranged, Flag, Metrics, Sheet, Tap, Term, Wired, Xy, add, length, rail_label, round_down, round_up,
    scale,
};
use zap_model::schematic::LabelKind;

/// The pins of one piece a way to the bus is looked for from.
const PINS: usize = 4;

/// The ports of the buses that did not come out as one line, or have no room for an entry they need.
pub(super) fn broken(sheet: &Sheet<'_>, wired: &Wired) -> BTreeSet<usize> {
    let unwired = wired
        .labelled
        .iter()
        .map(|l| l.0)
        .filter(|i| sheet.nets[*i].bus.is_some());
    unwired.collect()
}

/// Joins the pins on the nets of members to their buses. Returns the buses without room for an entry.
pub(super) fn tap(
    sheet: &Sheet<'_>,
    arranged: &Arranged<'_>,
    wired: &mut Wired,
    m: Metrics,
) -> BTreeSet<usize> {
    let mut full = BTreeSet::new();
    let buses: Vec<usize> = wired
        .segs
        .keys()
        .copied()
        .filter(|i| sheet.nets[*i].bus.is_some())
        .collect();
    let mut on: BTreeMap<usize, usize> = BTreeMap::new();
    for &bus in &buses {
        for net in members(sheet, bus) {
            *on.entry(net).or_default() += 1;
        }
    }
    for &bus in &buses {
        wire_members(sheet, arranged, wired, bus, m);
    }
    for &bus in &buses {
        for net in members(sheet, bus) {
            let tapped = wired.taps.iter().any(|t| (t.bus, t.net) == (bus, net));
            let elsewhere = !sheet.nets[net].terms.is_empty() || on.get(&net).is_some_and(|n| *n > 1);
            if !tapped && elsewhere && !label_member(sheet, arranged, wired, (bus, net), m) {
                full.insert(bus);
            }
        }
    }
    full
}

/// The nets in the bus `bus`, by index.
fn members(sheet: &Sheet<'_>, bus: usize) -> Vec<usize> {
    let cable = sheet.nets[bus].bus.iter();
    cable
        .flat_map(|cable| &cable.members)
        .filter_map(|(net, _)| sheet.net_index.get(net.as_str()).copied())
        .collect()
}

/// The entries there is room for along the wires of a bus: the point beside it, the point on it and the way on.
fn places(wires: &[(Xy, Xy)], g: i64) -> Vec<(Xy, Xy, Xy)> {
    let mut out = Vec::new();
    for &(a, b) in wires {
        let d = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
        for k in 1..length(a, b) / g {
            let on = add(a, scale(d, k * g));
            for n in [(-d.1, d.0), (d.1, -d.0)] {
                for along in [d, (-d.0, -d.1)] {
                    out.push((add(on, scale(add(n, along), g)), on, n));
                }
            }
        }
    }
    out
}

/// The part of the sheet the members of `bus` are wired in.
fn window(arranged: &Arranged<'_>, wires: &[(Xy, Xy)], pins: &[Xy], m: Metrics) -> (Xy, Xy) {
    let g = m.g;
    let (mut lo, mut hi) = ((i64::MAX, i64::MAX), (i64::MIN, i64::MIN));
    for p in wires.iter().flat_map(|(a, b)| [a, b]).chain(pins) {
        lo = (lo.0.min(p.0), lo.1.min(p.1));
        hi = (hi.0.max(p.0), hi.1.max(p.1));
    }
    let margin = 6 * g;
    let mut min = (round_down(lo.0, g) - margin, round_down(lo.1, g) - margin);
    let mut max = (round_up(hi.0, g) + margin, round_up(hi.1, g) + margin);
    // No wire runs past the port tab.
    if let Some(t) = arranged.tab {
        match arranged.frames[t].mirror {
            false => max.0 = max.0.min(arranged.offset[t].0),
            true => min.0 = min.0.max(arranged.offset[t].0),
        }
    }
    (min, max)
}

/// Whether every pin and wire lies on whole squares.
fn step(arranged: &Arranged<'_>, wired: &Wired, m: Metrics) -> i64 {
    let whole = |p: &Xy| p.0 % m.g == 0 && p.1 % m.g == 0;
    let wires = wired.segs.values().flatten();
    if arranged.offset.iter().all(whole) && wires.flat_map(|(a, b)| [a, b]).all(whole) {
        m.g
    } else {
        m.raster()
    }
}

/// The pieces of nets close enough to the `wires` of a bus to be joined to it ([`TAP_SPAN`], [`TAP_WAYS`]). All pieces
/// nearest at one symbol are, or none, and so are symbols equally far, a column beside the bus: neighbours drawn in two
/// ways would read as a difference.
fn near(
    all: Vec<(usize, Piece)>,
    wires: &[(Xy, Xy)],
    pin_at: impl Fn(&Term) -> Xy,
    g: i64,
) -> Vec<(usize, Piece)> {
    let beyond = |lo: i64, hi: i64, p: i64| (lo.min(hi) - p).max(p - lo.max(hi)).max(0);
    let far = |p: Xy| {
        let ways = wires
            .iter()
            .map(|(a, b)| beyond(a.0, b.0, p.0) + beyond(a.1, b.1, p.1));
        ways.min().unwrap_or(i64::MAX)
    };
    // The pins a way is looked for from, no others.
    let nearest = |piece: &Piece| {
        let pins = piece.pins.iter().take(PINS);
        pins.map(|t| (far(pin_at(t)), t.sym)).min()
    };
    let mut at: BTreeMap<usize, (i64, usize)> = BTreeMap::new();
    let of: Vec<Option<(i64, usize)>> = all.iter().map(|(_, piece)| nearest(piece)).collect();
    for &(far, sym) in of.iter().flatten() {
        let (least, ways) = at.entry(sym).or_insert((far, 0));
        *least = far.min(*least);
        *ways += 1;
    }
    let mut order: Vec<(i64, usize, usize)> = at.into_iter().map(|(s, (far, n))| (far, s, n)).collect();
    order.sort_unstable();
    let mut ways = 0;
    let joined: BTreeSet<usize> = order
        .chunk_by(|a, b| a.0 == b.0)
        .take_while(|column| {
            ways += column.iter().map(|(.., n)| n).sum::<usize>();
            column.iter().all(|(far, ..)| *far <= TAP_SPAN * g) && ways <= TAP_WAYS
        })
        .flatten()
        .map(|(_, sym, _)| *sym)
        .collect();
    let joins = |of: &Option<(i64, usize)>| of.is_some_and(|(_, sym)| joined.contains(&sym));
    all.into_iter()
        .zip(of)
        .filter(|(_, of)| joins(of))
        .map(|(piece, _)| piece)
        .collect()
}

/// The path up to the first of its points that `joined` holds for. A net that enters a bus once needs no second entry
/// beside the first.
fn first_met(grid: &Maze, path: &[Xy], joined: impl Fn(Xy) -> bool) -> Option<Vec<Xy>> {
    let mut out: Vec<Xy> = path.first().copied().into_iter().collect();
    for w in path.windows(2) {
        if let Some(p) = grid.points(w[0], w[1]).find(|p| joined(*p)) {
            if out.last() != Some(&p) {
                out.push(p);
            }
            return Some(out);
        }
        out.push(w[1]);
    }
    None
}

fn wire_members(sheet: &Sheet<'_>, arranged: &Arranged<'_>, wired: &mut Wired, bus: usize, m: Metrics) {
    let g = m.g;
    let pin_at = |t: &Term| add(arranged.offset[t.sym], arranged.syms[t.sym].pins[t.pin].at);
    let nets: Vec<usize> = members(sheet, bus)
        .into_iter()
        // Rails are drawn as symbols, and what is stated as a label stays one.
        .filter(|&i| {
            let net = &sheet.nets[i];
            net.rail.is_none() && !net.terms.is_empty() && !sheet.net_style.contains_key(&net.name)
        })
        .collect();
    let wires = wired.segs.get(&bus).cloned().unwrap_or_default();
    let mut todo: Vec<(usize, Piece)> = Vec::new();
    for &i in &nets {
        let pins: Vec<(Xy, Term)> = sheet.nets[i].terms.iter().map(|t| (pin_at(t), *t)).collect();
        let own = wired.segs.get(&i).map_or(&[][..], Vec::as_slice);
        todo.extend(pieces::pieces(own, &pins, &[]).into_iter().map(|p| (i, p)));
    }
    let todo = near(todo, &wires, pin_at, g);
    let pins: Vec<Xy> = todo.iter().flat_map(|(_, p)| p.pins.iter().map(pin_at)).collect();
    if pins.is_empty() {
        return;
    }
    let (min, max) = window(arranged, &wires, &pins, m);
    let step = step(arranged, wired, m);
    if ((max.0 - min.0) / step + 1) * ((max.1 - min.1) / step + 1) > TAB_AREA {
        return;
    }
    let places = places(&wires, g);
    let mut by_point: BTreeMap<Xy, Vec<Xy>> = BTreeMap::new();
    let mut by_at: BTreeMap<Xy, Vec<(Xy, Xy)>> = BTreeMap::new();
    for &(at, point, n) in &places {
        by_at.entry(at).or_default().push((point, n));
        by_point.entry(point).or_default().push(at);
    }
    // The first entry there is room for at a point beside the bus.
    let open_at = |grid: &Maze, at: Xy| {
        let entries = by_at.get(&at).filter(|_| grid.free(at))?;
        entries.iter().find(|(point, _)| grid.only(*point, bus)).copied()
    };
    // The pieces that found no way keep their labels, which are in the way of the others the next time.
    let mut failed: BTreeSet<usize> = BTreeSet::new();
    let before = (wired.segs.clone(), wired.labelled.clone(), wired.taps.len());
    for _ in 0..ROUNDS {
        (wired.segs, wired.labelled) = (before.0.clone(), before.1.clone());
        wired.taps.truncate(before.2);
        let tried: BTreeSet<Term> = todo
            .iter()
            .enumerate()
            .filter(|(k, _)| !failed.contains(k))
            .flat_map(|(_, (_, piece))| piece.pins.iter().copied())
            .collect();
        let mut grid = obstacles(sheet, arranged, wired, &tried, (step, min, max), m);
        let mut new_failure = false;
        let mut ahead: BTreeMap<usize, Rc<Ahead>> = BTreeMap::new();
        // The goals are those of the piece before without the ones its wire took: a bus as long as the sheet has
        // entries for every piece on it, and looking at all of them for each would be quadratic.
        let mut goals = grid.no_goals();
        let mut on: BTreeMap<Xy, Xy> = BTreeMap::new();
        // The points of the wires of each net that lead into the bus already.
        let mut entered: BTreeMap<usize, BTreeSet<Xy>> = BTreeMap::new();
        for &at in by_at.keys() {
            if let Some((point, n)) = open_at(&grid, at) {
                grid.aim(&mut goals, at, Some((-n.0, -n.1)));
                on.insert(at, point);
            }
        }
        for (k, (net, piece)) in todo.iter().enumerate() {
            if failed.contains(&k) {
                continue;
            }
            if ahead.get(net).is_none_or(|a| a.is_spent()) {
                let open = places.iter();
                let open = open.filter(|(at, point, _)| grid.free(*at) && grid.only(*point, bus));
                let open = open.map(|(at, _, n)| (*at, Some((-n.0, -n.1))));
                ahead.insert(*net, Rc::new(grid.ahead(*net, open)));
            }
            goals.lead(&ahead[net]);
            let ways = piece.pins.iter().take(PINS).filter_map(|t| {
                let out = arranged.syms[t.sym].pins[t.pin].side.outward();
                let path = grid.route_to(*net, pin_at(t), out, &goals)?;
                let len: i64 = path.windows(2).map(|w| length(w[0], w[1])).sum();
                Some((len, path))
            });
            let best = ways.min();
            let end = best.as_ref().and_then(|(_, path)| path.last().copied());
            let (Some((_, path)), Some(at)) = (best, end) else {
                failed.insert(k);
                new_failure = true;
                continue;
            };
            let own = entered.entry(*net).or_default();
            let met = first_met(&grid, &path, |p| own.contains(&p) && grid.joins(p, *net));
            let (path, entry) = match (met, on.get(&at)) {
                (Some(path), _) => (path, None),
                (None, Some(&point)) => (path, Some(point)),
                (None, None) => continue,
            };
            for w in path.windows(2) {
                grid.occupy(*net, w[0], w[1]);
            }
            let drawn = path.windows(2).map(|w| (w[0], w[1]));
            own.extend(
                drawn
                    .chain(piece.wires.iter().copied())
                    .flat_map(|(a, b)| grid.points(a, b)),
            );
            if let Some(point) = entry {
                grid.close(point);
            }
            let touched = path.windows(2).flat_map(|w| grid.points(w[0], w[1]));
            let touched: BTreeSet<Xy> = touched
                .chain(entry)
                .flat_map(|p| by_point.get(&p).into_iter().flatten().copied().chain([p]))
                .filter(|at| on.contains_key(at))
                .collect();
            for at in touched {
                match open_at(&grid, at) {
                    Some((point, n)) => {
                        grid.aim(&mut goals, at, Some((-n.0, -n.1)));
                        on.insert(at, point);
                    }
                    None => {
                        grid.aim(&mut goals, at, None);
                        on.remove(&at);
                    }
                }
            }
            let list = wired.segs.entry(*net).or_default();
            list.extend(path.windows(2).map(|w| (w[0], w[1])));
            wired
                .labelled
                .retain(|(i, t)| i != net || !piece.pins.contains(t));
            wired.taps.extend(entry.map(|on| Tap {
                bus,
                net: *net,
                on,
                at,
            }));
        }
        if !new_failure {
            break;
        }
    }
    for list in wired.segs.values_mut() {
        *list = crate::schematic::maze::normalize(list);
    }
}

/// What is in the way in the window: symbols, the labels of pins other than those `tried`, pins and wires.
fn obstacles(
    sheet: &Sheet<'_>,
    arranged: &Arranged<'_>,
    wired: &Wired,
    tried: &BTreeSet<Term>,
    (step, min, max): (i64, Xy, Xy),
    m: Metrics,
) -> Maze {
    let mut grid = Maze::new(step, min, max).stepping(m.g / step);
    for (sym, xf) in sheet.local.iter().zip(&arranged.frames) {
        for (k, (a, b)) in symbol::keep_outs(sym, m).into_iter().enumerate() {
            let (a, b) = xf.area(a, b);
            grid.block(a, b);
            if let Some((a, b)) = symbol::fields_beside(sym, (a, b), m).filter(|_| k == 0) {
                grid.mind(a, b);
            }
        }
    }
    for (&i, list) in &wired.segs {
        for &(a, b) in list {
            grid.occupy(i, a, b);
        }
    }
    for &(i, t) in wired.labelled.iter().filter(|(_, t)| !tried.contains(t)) {
        let pin = &arranged.syms[t.sym].pins[t.pin];
        let at = add(arranged.offset[t.sym], pin.at);
        let (a, b) = label_box(sheet.kind_of(t.sym, t.pin), &sheet.nets[i].text, pin, at, m);
        grid.block(a, b);
    }
    for (sym, off) in arranged.syms.iter().zip(&arranged.offset) {
        for pin in &sym.pins {
            let net = sheet.net_at(&pin.path).unwrap_or(usize::MAX);
            grid.pin(net, add(*off, pin.at), pin.side.outward());
        }
    }
    for tap in &wired.taps {
        grid.close(tap.on);
    }
    grid
}

/// Gives the bus an entry with the label of the member net `net`, where it covers the least.
fn label_member(
    sheet: &Sheet<'_>,
    arranged: &Arranged<'_>,
    wired: &mut Wired,
    (bus, net): (usize, usize),
    m: Metrics,
) -> bool {
    let info = &sheet.nets[net];
    let kind = flag_kind(sheet, net);
    let taken: Taken = pieces::taken(sheet, arranged, wired, m);
    let wires = wired.segs.get(&bus).map_or(&[][..], Vec::as_slice);
    let rail = matches!(kind, LabelKind::Supply | LabelKind::Ground);
    let used: BTreeSet<Xy> = wired.taps.iter().map(|t| t.on).collect();
    let best = places(wires, m.g)
        .into_iter()
        .filter(|(_, on, _)| !used.contains(on))
        .min_by_key(|&(at, on, out)| {
            let (a, b) = label_area((kind, &info.text, rail && out.0 == 0), at, out, m);
            // Its stub, too, away from the bus itself.
            let near = (add(at, (-m.g / 4, -m.g / 4)), add(at, (m.g / 4, m.g / 4)));
            // A supply stands up, a ground hangs down, any other label lies.
            let odd = match kind {
                LabelKind::Supply => out != (0, 1),
                LabelKind::Ground => out != (0, -1),
                _ => out.0 == 0,
            };
            (taken.count((a, b)) + 2 * taken.count(near), odd, at, on, out)
        });
    let Some((at, on, out)) = best else {
        return false;
    };
    wired.flags.push(Flag { net, at, out });
    wired.taps.push(Tap { bus, net, on, at });
    true
}

/// How a label of the net on a wire or beside a bus is drawn.
pub(super) fn flag_kind(sheet: &Sheet<'_>, net: usize) -> LabelKind {
    let net = &sheet.nets[net];
    let stated = sheet.net_style.get(&net.name).copied();
    stated.or(net.rail.map(rail_label)).unwrap_or(LabelKind::Net)
}
