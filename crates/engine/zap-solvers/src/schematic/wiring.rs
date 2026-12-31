//! The wires of a sheet: the column router's, the stated ones, and the grid router's for nets the column
//! router could not take (stated parts) or labelled for want of a channel; every other net keeps labels.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::Point2;

use super::{grow, label_box};
use crate::schematic::maze;
use crate::schematic::maze::Maze;
use crate::schematic::rules::{FALLBACK_NETS, FALLBACK_PINS, FALLBACK_SPAN, LOOK, ROUNDS, TAB_AREA};
use zap_geom::schematic::Term;
use zap_geom::schematic::symbol;
use zap_geom::schematic::{Arranged, Metrics, Sheet, Wired, Xy, add, length, round_down, round_up};
use zap_model::schematic::LabelKind;

use super::work;

/// What a crossing is worth in squares of wire when two ways to wire a sheet are compared.
const CROSSED: i64 = 8;
/// How far around its pins, in squares, a small net looks for a way, and then again when it found none: around a box with
/// the names of its rails.
const AROUND: [i64; 2] = [4, 12];
/// How often wires of different nets cross, each given as its net and its ends.
pub(super) fn crossings(all: impl Iterator<Item = (usize, (Xy, Xy))> + Clone) -> usize {
    let mut verticals: Vec<(i64, i64, i64, usize)> = all
        .clone()
        .filter(|(_, (a, b))| a.0 == b.0)
        .map(|(i, (a, b))| (a.0, a.1.min(b.1), a.1.max(b.1), i))
        .collect();
    verticals.sort_unstable();
    all.filter(|(_, (a, b))| a.1 == b.1)
        .map(|(i, (a, b))| {
            let (lo, hi) = (a.0.min(b.0), a.0.max(b.0));
            let from = verticals.partition_point(|v| v.0 <= lo);
            let to = verticals.partition_point(|v| v.0 < hi).max(from);
            work::did(1 + to - from);
            verticals[from..to]
                .iter()
                .filter(|v| v.3 != i && v.1 < a.1 && a.1 < v.2)
                .count()
        })
        .sum()
}
/// The corners of the way through `points`, each leg horizontal first. Where a pin moved past a stated point, the way
/// would run there and back again: it turns where it leaves instead.
fn legs(points: &[Xy]) -> Vec<Xy> {
    let corners = points.windows(2).flat_map(|w| [w[0], (w[1].0, w[0].1)]);
    let mut out: Vec<Xy> = Vec::new();
    for next in corners.chain(points.last().copied()) {
        while let [.., a, b] = out[..] {
            let back = |f: fn(&Xy) -> i64, line: fn(&Xy) -> i64| {
                line(&a) == line(&b)
                    && line(&b) == line(&next)
                    && (f(&b) - f(&a)).signum() == (f(&b) - f(&next)).signum()
            };
            if b == next || !(back(|p| p.0, |p| p.1) || back(|p| p.1, |p| p.0)) {
                break;
            }
            out.pop();
        }
        if out.last() != Some(&next) {
            out.push(next);
        }
    }
    out
}
/// Wires the arranged sheet.
pub(super) fn wire(sheet: &Sheet<'_>, arranged: &Arranged<'_>, m: Metrics) -> Wired {
    let g = m.g;
    let Sheet {
        nets,
        net_of_pin,
        net_index,
        local,
        ..
    } = sheet;
    let Arranged {
        fixed,
        syms,
        offset,
        frames,
        pin_term,
        free,
        wire_nets,
        auto,
        layout,
        shift,
        tab,
        ..
    } = arranged;
    let shift = *shift;
    let kind_of = |s: usize, k: usize| sheet.kind_of(s, k);
    let pin_at = |t: Term, off: Xy| add(off, syms[t.sym].pins[t.pin].at);
    let mut stated: BTreeMap<usize, Vec<(Xy, Xy)>> = BTreeMap::new();

    // Wires: the column router's, the stated ones, then the grid router for the free nets.
    let mut segs: BTreeMap<usize, Vec<(Xy, Xy)>> = BTreeMap::new();
    for &(i, a, b) in &layout.wires {
        segs.entry(i).or_default().push((add(a, shift), add(b, shift)));
    }
    let h = m.raster();
    let snap = |p: Point2| (round_down(p.x.0 + h / 2, h), round_down(p.y.0 + h / 2, h));
    for &(i, w) in wire_nets {
        let (a, b) = (pin_term[&w.from], pin_term[&w.to]);
        let mut points = vec![pin_at(a, offset[a.sym])];
        points.extend(w.via.iter().map(|p| snap(*p)));
        points.push(pin_at(b, offset[b.sym]));
        let path = legs(&points);
        let list = stated.entry(i).or_default();
        list.extend(path.windows(2).map(|w| (w[0], w[1])));
    }
    // The grid router steps by whole squares, unless something was stated between them: then every pin and
    // wire still lies on a point it knows.
    let on_squares = |p: Xy| p.0 % g == 0 && p.1 % g == 0;
    let whole = offset.iter().all(|o| on_squares(*o))
        && stated
            .values()
            .flatten()
            .all(|(a, b)| on_squares(*a) && on_squares(*b));
    let step = if whole { g } else { h };
    let mut labelled: Vec<(usize, Term)> = layout
        .labels
        .iter()
        .chain(&layout.rails)
        .map(|&(i, t)| {
            (
                i,
                Term {
                    sym: auto[t.sym],
                    pin: t.pin,
                },
            )
        })
        .collect();
    // Rail symbols at stated symbols, which the column router never saw.
    for (i, net) in nets.iter().enumerate().filter(|(_, n)| n.rail.is_some()) {
        labelled.extend(
            net.terms
                .iter()
                .filter(|t| fixed[t.sym].is_some())
                .map(|t| (i, *t)),
        );
    }
    // A net whose label style is stated (`label vout as out`, in the sheet's own schematic block or the
    // root's) is drawn with that label at every pin instead of a wire (spec 15.2), unless a `wire` of it is
    // stated too; rails already are.
    let forced: BTreeSet<usize> = nets
        .iter()
        .enumerate()
        .filter(|(i, n)| n.rail.is_none() && sheet.net_style.contains_key(&n.name) && !stated.contains_key(i))
        .map(|(i, _)| i)
        .collect();
    // Signal nets with a port on the tab the column router saw without it: their wires grow on to the tab, or
    // the grid router wires them whole.
    let tab_nets: Vec<usize> = (0..nets.len())
        .filter(|i| nets[*i].rail.is_none() && !free.contains(i))
        .filter(|&i| nets[i].terms.iter().any(|t| Some(t.sym) == *tab))
        .collect();
    // The port tab ends the sheet: no wire runs past its connection points.
    let tab_x = tab.map(|t| (offset[t].0, frames[t].mirror));
    // The nets the grid router takes over here, or whose labels are settled.
    let mut settled: BTreeSet<usize> = free.clone();
    if !free.is_empty() || !tab_nets.is_empty() {
        let mut lo = (i64::MAX, i64::MAX);
        let mut hi = (i64::MIN, i64::MIN);
        for (sym, off) in syms.iter().zip(offset.iter()) {
            let (a, b) = (add(*off, sym.min), add(*off, sym.max));
            lo = (lo.0.min(a.0), lo.1.min(a.1));
            hi = (hi.0.max(b.0), hi.1.max(b.1));
        }
        for list in stated.values() {
            for (a, b) in list {
                for p in [a, b] {
                    lo = (lo.0.min(p.0), lo.1.min(p.1));
                    hi = (hi.0.max(p.0), hi.1.max(p.1));
                }
            }
        }
        let margin = 6 * g;
        let mut min = (round_down(lo.0, g) - margin, round_down(lo.1, g) - margin);
        let mut max = (round_up(hi.0, g) + margin, round_up(hi.1, g) + margin);
        match tab_x {
            Some((x, false)) => max.0 = x,
            Some((x, true)) => min.0 = x,
            None => {}
        }
        // On a sheet too big to search whole, only stated symbols are worth it: ports get labels.
        let small = ((max.0 - min.0) / step + 1) * ((max.1 - min.1) / step + 1) <= TAB_AREA;
        let mut routed: BTreeSet<usize> = free.clone();
        for &i in &tab_nets {
            let terms = &nets[i].terms;
            if segs.contains_key(&i) {
                settled.insert(i);
                if small {
                    routed.insert(i);
                } else {
                    labelled.extend(terms.iter().filter(|t| Some(t.sym) == *tab).map(|t| (i, *t)));
                }
                continue;
            }
            labelled.retain(|(j, _)| *j != i);
            if small && terms.len() <= FALLBACK_PINS {
                settled.insert(i);
                routed.insert(i);
            } else {
                labelled.extend(terms.iter().map(|t| (i, *t)));
            }
        }
        if routed.is_empty() {
            (min, max) = ((0, 0), (0, 0));
        }
        let mut grid = Maze::new(step, min, max).stepping(g / step);
        for (s, sym) in local.iter().enumerate() {
            for (k, (a, b)) in symbol::keep_outs(sym, m).into_iter().enumerate() {
                let around = frames[s].area(a, b);
                grid.block(around.0, around.1);
                if let Some((a, b)) = symbol::fields_beside(sym, around, m).filter(|_| k == 0) {
                    grid.mind(a, b);
                }
            }
        }
        for (&i, list) in segs.iter().chain(&stated) {
            for &(a, b) in list {
                grid.occupy(i, a, b);
            }
        }
        // Labels at pins, rail symbols above all, are no place for another net's trace.
        let at_forced = forced
            .iter()
            .flat_map(|&i| nets[i].terms.iter().map(move |t| (i, *t)));
        for (i, t) in labelled.iter().copied().chain(at_forced) {
            let pin = &syms[t.sym].pins[t.pin];
            let at = add(offset[t.sym], pin.at);
            let (p, q) = label_box(kind_of(t.sym, t.pin), &nets[i].text, pin, at, m);
            grid.block(p, q);
        }
        // Every pin's connection point belongs to its net (pins on no net to none of the routed ones).
        for (s, sym) in syms.iter().enumerate() {
            for pin in &sym.pins {
                let net = net_of_pin
                    .get(&pin.path)
                    .and_then(|n| net_index.get(n.as_str()).copied())
                    .unwrap_or(usize::MAX);
                grid.pin(net, add(offset[s], pin.at), pin.side.outward());
            }
        }
        // The stated ones first, then by the way to the tab.
        let way = |i: usize| -> i64 {
            let port = |t: &&Term| Some(t.sym) == *tab;
            let others = || nets[i].terms.iter().filter(|t| !port(t)).take(LOOK);
            nets[i]
                .terms
                .iter()
                .filter(port)
                .flat_map(|p| others().map(move |o| (p, o)))
                .map(|(p, o)| length(pin_at(*p, offset[p.sym]), pin_at(*o, offset[o.sym])))
                .min()
                .unwrap_or(0)
        };
        let mut order: Vec<usize> = routed.into_iter().filter(|i| !forced.contains(i)).collect();
        // Of each kind the buses first: they need the most room.
        let single = |i: &usize| nets[*i].bus.is_none();
        order.sort_by_cached_key(|i| {
            let far = if free.contains(i) { 0 } else { way(*i) };
            (!free.contains(i), single(i), far, *i)
        });
        let ports_from = order.partition_point(|i| free.contains(i));
        // The order decides who goes around whom: near ports first, then far ones first, then the nets that
        // found no way. The round with the fewest such nets counts, then the one with the shortest wires and
        // fewest crossings.
        let (base, before) = (grid, (segs, labelled));
        let mut best: Option<((usize, i64), _)> = None;
        for round in 0..ROUNDS {
            let mut grid = base.clone();
            let (mut segs, mut labelled) = before.clone();
            let mut failed: Vec<usize> = Vec::new();
            for &i in &order {
                let net = &nets[i];
                // What the column router wired only grows on to the tab.
                let wired = segs.get(&i).cloned();
                let terms: Vec<Term> = net
                    .terms
                    .iter()
                    .copied()
                    .filter(|t| wired.is_none() || Some(t.sym) == *tab)
                    .collect();
                let ends = |terms: &[Term]| -> Vec<(Xy, Xy)> {
                    let end = |t: &Term| (pin_at(*t, offset[t.sym]), syms[t.sym].pins[t.pin].side.outward());
                    terms.iter().map(end).collect()
                };
                // All pins of the net: a branch leaves its wire beside a pin rather than at it.
                let pins = ends(&net.terms);
                let tree: Vec<(Xy, Xy)> = wired.or_else(|| stated.get(&i).cloned()).unwrap_or_default();
                if tree.is_empty() && pins.len() < 2 {
                    if net.named {
                        labelled.extend(net.terms.iter().map(|t| (i, *t)));
                    }
                    continue;
                }
                let grown = grow(&mut grid, i, &pins, tree.clone(), step);
                let at_pins = || (terms.len() < pins.len()).then(|| ends(&terms));
                match grown.or_else(|| grow(&mut grid, i, &at_pins()?, tree, step)) {
                    Some(tree) => {
                        if net.bus.is_some() {
                            for (a, b) in &tree {
                                let clear = g + 1;
                                grid.mind(
                                    (a.0.min(b.0) - clear, a.1.min(b.1) - clear),
                                    (a.0.max(b.0) + clear, a.1.max(b.1) + clear),
                                );
                            }
                        }
                        segs.insert(i, tree);
                    }
                    None => {
                        failed.push(i);
                        for &t in &terms {
                            let pin = &syms[t.sym].pins[t.pin];
                            let at = pin_at(t, offset[t.sym]);
                            let (p, q) = label_box(kind_of(t.sym, t.pin), &net.text, pin, at, m);
                            grid.block(p, q);
                            labelled.push((i, t));
                        }
                    }
                }
            }
            let wires = segs
                .iter()
                .flat_map(|(i, list)| list.iter().map(move |s| (*i, *s)));
            let crossed = crossings(wires);
            let squares: i64 = segs.values().flatten().map(|(a, b)| length(*a, *b) / g).sum();
            let score = (
                failed.len(),
                squares.saturating_add(CROSSED * i64::try_from(crossed).unwrap_or(i64::MAX / 16)),
            );
            if best.as_ref().is_none_or(|b| score < b.0) {
                best = Some((score, (segs, labelled)));
            }
            if failed.is_empty() && (crossed == 0 || round > 0 || ports_from == order.len()) {
                break;
            }
            if round == 0 {
                order[ports_from..].reverse();
            }
            order.sort_by_key(|i| !failed.contains(i));
        }
        (segs, labelled) = best.map_or(before, |b| b.1);
    }
    // Stated wires of nets the grid router did not take over (rails).
    for (i, list) in stated {
        if !free.contains(&i) {
            segs.entry(i).or_default().extend(list);
        }
    }
    // Nets the column router labelled for want of a channel (a top pin of a box, pins in two channels)
    // are wired by the grid router where their pins lie close together and they carry plain net labels:
    // a short wire reads better than two flags. Each is routed in a window around its pins, so the work
    // is bounded per net, and at most `FALLBACK_NETS` are tried.
    let mut tries: Vec<(bool, usize, usize)> = Vec::new();
    {
        let mut by_net: BTreeMap<usize, Vec<Term>> = BTreeMap::new();
        for &(i, t) in &labelled {
            by_net.entry(i).or_default().push(t);
        }
        for (&i, terms) in &by_net {
            let net = &nets[i];
            let pins = net.terms.len();
            if net.rail.is_some()
                || settled.contains(&i)
                || pins < 2
                || (pins > FALLBACK_PINS && net.bus.is_none())
                || terms.len() != pins
                || net.terms.iter().any(|t| kind_of(t.sym, t.pin) != LabelKind::Net)
            {
                continue;
            }
            let (mut lo, mut hi) = ((i64::MAX, i64::MAX), (i64::MIN, i64::MIN));
            for t in &net.terms {
                let at = pin_at(*t, offset[t.sym]);
                lo = (lo.0.min(at.0), lo.1.min(at.1));
                hi = (hi.0.max(at.0), hi.1.max(at.1));
            }
            // A bus is worth a longer way than two flags.
            let near = (hi.0 - lo.0) + (hi.1 - lo.1) <= FALLBACK_SPAN * g;
            let cells = ((hi.0 - lo.0) / step + 9).saturating_mul((hi.1 - lo.1) / step + 9);
            if near || (net.bus.is_some() && cells <= TAB_AREA) {
                tries.push((net.bus.is_none(), pins, i));
            }
        }
        tries.sort_unstable();
        tries.truncate(FALLBACK_NETS);
    }
    // Labels of nets still to be tried do not block: those nets are likely wired too (pull-ups hang over
    // each other's lines). A net that fails keeps its labels, which then block: all nets are tried again
    // with them in the way, a few rounds, until no new net fails. What still runs through such a label
    // afterwards goes back to labels below.
    let pending: BTreeSet<usize> = tries.iter().map(|&(.., i)| i).collect();
    let (segs_before, labelled_before) = (segs.clone(), labelled.clone());
    let mut failed: BTreeSet<usize> = BTreeSet::new();
    let mut routed: Vec<usize> = Vec::new();
    for _round in 0..3 {
        segs = segs_before.clone();
        labelled = labelled_before.clone();
        routed.clear();
        let mut new_failure = false;
        for &(.., i) in &tries {
            let net = &nets[i];
            let pins: Vec<(Xy, Xy)> = net
                .terms
                .iter()
                .map(|t| (pin_at(*t, offset[t.sym]), syms[t.sym].pins[t.pin].side.outward()))
                .collect();
            let (mut lo, mut hi) = ((i64::MAX, i64::MAX), (i64::MIN, i64::MIN));
            for &(at, _) in &pins {
                lo = (lo.0.min(at.0), lo.1.min(at.1));
                hi = (hi.0.max(at.0), hi.1.max(at.1));
            }
            let tree = AROUND.into_iter().find_map(|squares| {
                let margin = squares * g;
                let mut window = (
                    (round_down(lo.0, g) - margin, round_down(lo.1, g) - margin),
                    (round_up(hi.0, g) + margin, round_up(hi.1, g) + margin),
                );
                match tab_x {
                    Some((x, false)) => window.1.0 = window.1.0.min(x),
                    Some((x, true)) => window.0.0 = window.0.0.max(x),
                    None => {}
                }
                let clip = |a: Xy, b: Xy| -> Option<(Xy, Xy)> {
                    let a2 = (a.0.max(window.0.0), a.1.max(window.0.1));
                    let b2 = (b.0.min(window.1.0), b.1.min(window.1.1));
                    (a2.0 <= b2.0 && a2.1 <= b2.1).then_some((a2, b2))
                };
                // Blocking keeps out the points strictly inside a box; clamped one square beyond the window, a
                // box still blocks every point of it inside the window.
                let block = |grid: &mut Maze, a: Xy, b: Xy| {
                    let near = a.0 <= window.1.0 + g
                        && b.0 >= window.0.0 - g
                        && a.1 <= window.1.1 + g
                        && b.1 >= window.0.1 - g;
                    if near {
                        grid.block(
                            (a.0.max(window.0.0 - g), a.1.max(window.0.1 - g)),
                            (b.0.min(window.1.0 + g), b.1.min(window.1.1 + g)),
                        );
                    }
                };
                let mut grid = Maze::new(step, window.0, window.1).stepping(g / step);
                for (s, sym) in local.iter().enumerate() {
                    for (a, b) in symbol::keep_outs(sym, m) {
                        let (a, b) = frames[s].area(a, b);
                        block(&mut grid, a, b);
                    }
                    for pin in &syms[s].pins {
                        let at = add(offset[s], pin.at);
                        if clip(at, at).is_some() {
                            let on = net_of_pin
                                .get(&pin.path)
                                .and_then(|n| net_index.get(n.as_str()).copied())
                                .unwrap_or(usize::MAX);
                            grid.pin(on, at, pin.side.outward());
                        }
                    }
                }
                for (&j, list) in &segs {
                    for &(a, b) in list {
                        let (p, q) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
                        if let Some((p, q)) = clip(p, q) {
                            grid.occupy(j, p, q);
                        }
                    }
                }
                // The labels and rail symbols of other nets stay clear.
                for &(j, t) in labelled
                    .iter()
                    .filter(|(j, _)| *j != i && (!pending.contains(j) || failed.contains(j)))
                {
                    let pin = &syms[t.sym].pins[t.pin];
                    let at = pin_at(t, offset[t.sym]);
                    let (p, q) = label_box(kind_of(t.sym, t.pin), &nets[j].text, pin, at, m);
                    block(&mut grid, p, q);
                }
                grow(&mut grid, i, &pins, Vec::new(), step)
            });
            if let Some(tree) = tree {
                segs.entry(i).or_default().extend(tree);
                labelled.retain(|(j, _)| *j != i);
                routed.push(i);
            } else if failed.insert(i) {
                new_failure = true;
            }
        }
        if !new_failure {
            break;
        }
    }
    for &i in &forced {
        segs.remove(&i);
        routed.retain(|&r| r != i);
        labelled.retain(|(j, _)| *j != i);
        labelled.extend(nets[i].terms.iter().map(|t| (i, *t)));
    }
    // A wired net that runs through the label of a net that stayed labelled goes back to labels, until
    // no such clash is left (each round unwires at least one net).
    loop {
        let boxes: Vec<(Xy, Xy)> = labelled
            .iter()
            .filter(|(j, _)| pending.contains(j) || forced.contains(j))
            .map(|&(j, t)| {
                let pin = &syms[t.sym].pins[t.pin];
                label_box(
                    kind_of(t.sym, t.pin),
                    &nets[j].text,
                    pin,
                    pin_at(t, offset[t.sym]),
                    m,
                )
            })
            .collect();
        let clash = routed.iter().copied().find(|r| {
            segs.get(r).is_some_and(|list| {
                list.iter().any(|&(a, b)| {
                    let (lo, hi) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
                    boxes
                        .iter()
                        .any(|(p, q)| lo.0 < q.0 && hi.0 > p.0 && lo.1 < q.1 && hi.1 > p.1)
                })
            })
        });
        let Some(r) = clash else { break };
        segs.remove(&r);
        routed.retain(|&x| x != r);
        labelled.extend(nets[r].terms.iter().map(|t| (r, *t)));
    }
    let segs: BTreeMap<usize, Vec<(Xy, Xy)>> = segs
        .into_iter()
        .map(|(i, list)| (i, maze::normalize(&list)))
        .collect();
    Wired {
        segs,
        labelled,
        flags: Vec::new(),
        taps: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::legs;

    #[test]
    fn a_stated_way_has_no_dead_end() {
        // Horizontal first, as stated.
        assert_eq!(
            legs(&[(0, 0), (4, 6), (9, 0)]),
            [(0, 0), (4, 0), (4, 6), (9, 6), (9, 0)]
        );
        // The pin stands before the last point: the way turns above the pin.
        assert_eq!(
            legs(&[(0, 0), (0, 6), (9, 6), (5, 0)]),
            [(0, 0), (0, 6), (5, 6), (5, 0)]
        );
        // Straight there and back.
        assert_eq!(legs(&[(0, 0), (9, 0), (5, 0)]), [(0, 0), (5, 0)]);
        assert_eq!(legs(&[(3, 3), (3, 3)]), [(3, 3)]);
    }
}
