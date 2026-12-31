//! Coordinates and wiring of one unit (steps 4 and 5 of the design in `rules.rs`). Columns are separated
//! by channels; within a column the symbols keep their order and settle at the heights that line their
//! pins up with their neighbours'. A net whose pins all leave into one channel is wired there (a horizontal
//! stub per pin to its own vertical track), every other net gets a label at each pin. Rails get a supply or
//! ground symbol at each pin instead of wires.
//!
//! Two nets never share a track over overlapping heights, and a stub never runs along another net's stub;
//! a net that would do either is labelled instead, so every drawn crossing is a plain crossing and every
//! touch is a connection.

use std::collections::{BTreeMap, BTreeSet};

use crate::schematic::place::Placement;
use crate::schematic::rules::{FALLBACK_PINS, LOOK, NEAR_COLUMNS, NEAR_HEIGHT, ORDER_CAP};
use crate::schematic::work;
use zap_geom::schematic::symbol::{Shape, Sym};
use zap_geom::schematic::{Layout, NetInfo, Term};
use zap_geom::schematic::{Metrics, Xy, label_reach, round_down, round_up};
use zap_model::schematic::LabelKind;
use zap_model::schematic::Side;

/// `kind` is the label each pin gets where it is not wired (rail symbols for rails).
pub(crate) fn layout(
    syms: &[Sym],
    placement: &Placement,
    nets: &[NetInfo],
    kind: &dyn Fn(Term) -> LabelKind,
    m: Metrics,
) -> Layout {
    let g = m.g;
    let column = &placement.column;
    let count = placement.columns.len();

    // Heights: each symbol wants the height that lines its pins up with the pins it is wired to in other
    // columns (the median over its connections), so wires run straight instead of bending between the
    // columns; each column keeps its order and a free square between symbols (see `stack`). The first
    // sweep from the left looks only at columns already placed; the two after it at both sides.
    let mut pins_on: Vec<Vec<(usize, usize)>> = vec![Vec::new(); syms.len()];
    for (ni, net) in nets.iter().enumerate().filter(|(_, n)| n.rail.is_none()) {
        for t in &net.terms {
            pins_on[t.sym].push((t.pin, ni));
        }
    }
    let mut oy = vec![0i64; syms.len()];
    for (from_left, both) in [(true, false), (false, true), (true, true)] {
        let order: Vec<usize> = if from_left {
            (0..count).collect()
        } else {
            (0..count).rev().collect()
        };
        for c in order {
            let col = &placement.columns[c];
            let desires: Vec<Option<(i64, i64)>> = col
                .iter()
                .map(|&s| {
                    let mut wants: Vec<i64> = Vec::new();
                    for &(k, ni) in &pins_on[s] {
                        let own = syms[s].pins[k].at.1;
                        // A symbol in a lane hangs two squares above or below its line, so the line
                        // runs on beneath it and its wire drops onto the line; lines never follow it.
                        // Only the pin it hangs by counts (a crystal's other end is wired to it).
                        let lift = match (placement.lane[s], syms[s].pins[k].side) {
                            (None, _) => 0,
                            (Some(true), Side::Bottom) => 2 * g,
                            (Some(false), Side::Top) => -2 * g,
                            (Some(_), _) => continue,
                        };
                        wants.extend(
                            nets[ni]
                                .terms
                                .iter()
                                .inspect(|_| work::did(1))
                                .filter(|t| {
                                    column[t.sym] != c
                                        && (both || column[t.sym] < c)
                                        && placement.lane[t.sym].is_none()
                                })
                                .take(LOOK)
                                .map(|t| oy[t.sym] + syms[t.sym].pins[t.pin].at.1 - own + lift),
                        );
                    }
                    if wants.is_empty() {
                        return None;
                    }
                    wants.sort_unstable();
                    let median = round_down(wants[wants.len() / 2], g);
                    Some((median, i64::try_from(wants.len()).unwrap_or(1)))
                })
                .collect();
            for (&s, y) in col.iter().zip(stack(col, syms, &desires, g)) {
                oy[s] = y;
            }
        }
    }
    let pin_y = |t: &Term| oy[t.sym] + syms[t.sym].pins[t.pin].at.1;

    // The channel each pin leaves into; `None` for top and bottom pins of boxes, which only get labels.
    // `columns` are the columns of the net's pins, sorted.
    let escape = |t: &Term, columns: &[usize]| -> Option<usize> {
        let sym = &syms[t.sym];
        let col = column[t.sym];
        match sym.pins[t.pin].side {
            Side::Left => Some(col),
            Side::Right => Some(col + 1),
            Side::Top | Side::Bottom => match sym.shape {
                Shape::Two { vertical: true, .. } => {
                    // Pins of the same symbol share its column, so they count on neither side.
                    let left = columns.partition_point(|&c| c < col);
                    let right = columns.len() - columns.partition_point(|&c| c <= col);
                    Some(if left > right { col } else { col + 1 })
                }
                _ => None,
            },
        }
    };

    let mut out = Layout::default();
    let mut candidates: Vec<Vec<usize>> = vec![Vec::new(); count + 1];
    let mut likely: BTreeSet<usize> = BTreeSet::new();
    for (i, net) in nets.iter().enumerate() {
        if net.rail.is_some() {
            out.rails.extend(net.terms.iter().map(|t| (i, *t)));
            continue;
        }
        match net.terms.len() {
            0 => {}
            1 => {
                if net.named {
                    out.labels.push((i, net.terms[0]));
                }
            }
            _ => {
                let mut columns: Vec<usize> = net.terms.iter().map(|t| column[t.sym]).collect();
                columns.sort_unstable();
                let channels: Vec<Option<usize>> = net.terms.iter().map(|t| escape(t, &columns)).collect();
                match channels[0] {
                    Some(ch) if channels.iter().all(|c| *c == Some(ch)) => candidates[ch].push(i),
                    _ => {
                        // A small net within a few neighbouring columns is wired by the grid router later
                        // (see `FALLBACK_SPAN`); its labels keep no room in the channels.
                        let (lo, hi) = net
                            .terms
                            .iter()
                            .map(&pin_y)
                            .fold((i64::MAX, i64::MIN), |(lo, hi), y| (lo.min(y), hi.max(y)));
                        let near = !net.roomy
                            && net.terms.len() <= FALLBACK_PINS
                            && columns.last().copied().unwrap_or(0) - columns.first().copied().unwrap_or(0)
                                <= NEAR_COLUMNS
                            && hi - lo <= NEAR_HEIGHT * g
                            && net.terms.iter().all(|t| kind(*t) == LabelKind::Net);
                        if near {
                            likely.insert(i);
                        }
                        out.labels.extend(net.terms.iter().map(|t| (i, *t)));
                    }
                }
            }
        }
    }

    // Tracks per channel, ordered to save crossings where the channel is small enough to compare every
    // pair of its nets; a net that cannot get a track with clear stubs is labelled instead.
    let mut tracks: Vec<usize> = vec![0; count + 1];
    let mut track_of: BTreeMap<usize, usize> = BTreeMap::new();
    for (ch, list) in candidates.iter_mut().enumerate() {
        let from_left = |t: &Term| column[t.sym] + 1 == ch;
        let (assigned, used, demoted) = if list.len() <= ORDER_CAP {
            order_tracks(list, nets, &pin_y, &from_left, g)
        } else {
            assign_tracks(list, nets, &pin_y, &from_left, g)
        };
        if !demoted.is_empty() {
            let demoted: BTreeSet<usize> = demoted.into_iter().collect();
            list.retain(|i| !demoted.contains(i));
            for &net in &demoted {
                out.labels.extend(nets[net].terms.iter().map(|t| (net, *t)));
            }
        }
        tracks[ch] = used;
        track_of.extend(assigned);
    }

    // Channel widths: labels and rail symbols at side pins reach into the channel from either side.
    let mut reach_left = vec![0i64; count + 1];
    let mut reach_right = vec![0i64; count + 1];
    for &(i, t) in out.labels.iter().chain(&out.rails) {
        if likely.contains(&i) {
            continue;
        }
        let reach = label_reach(kind(t), &nets[i].text, false, m);
        let col = column[t.sym];
        match syms[t.sym].pins[t.pin].side {
            Side::Right => reach_left[col + 1] = reach_left[col + 1].max(reach),
            Side::Left => reach_right[col] = reach_right[col].max(reach),
            Side::Top | Side::Bottom => {}
        }
    }
    // The tracks of buses, which keep a free one on either side.
    let thick: Vec<BTreeSet<usize>> = candidates
        .iter()
        .map(|list| {
            let buses = list.iter().filter(|i| nets[**i].bus.is_some());
            buses.filter_map(|i| track_of.get(i).copied()).collect()
        })
        .collect();
    let width: Vec<i64> = (0..=count)
        .map(|ch| {
            let n = i64::try_from(tracks[ch] + 2 * thick[ch].len()).unwrap_or(0);
            (reach_left[ch] + reach_right[ch] + g * (n + 1)).max(2 * g)
        })
        .collect();
    let col_width: Vec<i64> = placement
        .columns
        .iter()
        .map(|col| col.iter().map(|&s| syms[s].width()).max().unwrap_or(0))
        .collect();
    let mut channel_x = vec![0i64; count + 1];
    let mut column_x = vec![0i64; count];
    let mut x = 0;
    for c in 0..count {
        channel_x[c] = x;
        x += width[c];
        column_x[c] = x;
        x += col_width[c];
    }
    channel_x[count] = x;
    out.offset = (0..syms.len())
        .map(|s| (round_up(column_x[column[s]] - syms[s].min.0, g), oy[s]))
        .collect();

    // Wires and junctions.
    for (ch, list) in candidates.iter().enumerate() {
        for &i in list {
            let Some(&track) = track_of.get(&i) else { continue };
            let room = 2 * thick[ch].range(..track).count() + usize::from(thick[ch].contains(&track));
            let n = i64::try_from(track + room).unwrap_or(0);
            let tx = channel_x[ch] + reach_left[ch] + g * (n + 1);
            let mut degree: BTreeMap<Xy, u32> = BTreeMap::new();
            let mut segment = |a: Xy, b: Xy, out: &mut Layout| {
                if a != b {
                    *degree.entry(a).or_default() += 1;
                    *degree.entry(b).or_default() += 1;
                    out.wires.push((i, a, b));
                }
            };
            let mut ys: Vec<i64> = Vec::new();
            for t in &nets[i].terms {
                let (dx, dy) = out.offset[t.sym];
                let at = syms[t.sym].pins[t.pin].at;
                let pin = (dx + at.0, dy + at.1);
                segment(pin, (tx, pin.1), &mut out);
                ys.push(pin.1);
            }
            ys.sort_unstable_by(|a, b| b.cmp(a));
            ys.dedup();
            for pair in ys.windows(2) {
                segment((tx, pair[0]), (tx, pair[1]), &mut out);
            }
            out.junctions
                .extend(degree.into_iter().filter(|(_, d)| *d >= 3).map(|(at, _)| (i, at)));
        }
    }
    // The box: the channels across, the symbols (with the room for their labels) up and down.
    let (mut lo, mut hi) = ((0, i64::MAX), (channel_x[count] + width[count], i64::MIN));
    for (s, sym) in syms.iter().enumerate() {
        let (dx, dy) = out.offset[s];
        lo = (lo.0.min(dx + sym.min.0), lo.1.min(dy + sym.min.1));
        hi = (hi.0.max(dx + sym.max.0), hi.1.max(dy + sym.max.1));
    }
    if syms.is_empty() {
        (lo.1, hi.1) = (0, 0);
    }
    (out.min, out.max) = (lo, hi);
    out
}

/// Heights of one column's symbols, top to bottom: as close to what each wants (`desires`: a height and a
/// weight, the number of connections behind it) as the order of the column and a free square between
/// neighbours allow.
///
/// With `q = y + d`, where `d` is the room the symbols above need, the column holds exactly when `q` does
/// not increase downwards, so this is isotonic regression, solved by pooling adjacent violators in linear
/// time: neighbours that want to cross share one `q` at their weighted mean. A symbol that wants nothing
/// stays close to the one before it (to the next one at the top of a column) with a small weight.
fn stack(col: &[usize], syms: &[Sym], desires: &[Option<(i64, i64)>], g: i64) -> Vec<i64> {
    // The weight of one connection against a symbol that wants nothing.
    const PULL: i64 = 8;
    let k = col.len();
    let mut d = vec![0i64; k];
    for i in 1..k {
        let (above, here) = (&syms[col[i - 1]], &syms[col[i]]);
        // On the grid, so every symbol's origin and with it every pin stays on the grid.
        d[i] = d[i - 1] + round_up(here.max.1 - above.min.1 + g, g);
    }
    let first = desires
        .iter()
        .zip(&d)
        .find_map(|(want, d)| want.map(|(y, _)| y + d))
        .unwrap_or(0);
    let mut wants: Vec<(i64, i64)> = Vec::with_capacity(k);
    let mut last = first;
    for (want, d) in desires.iter().zip(&d) {
        match want {
            Some((y, n)) => {
                last = y + d;
                wants.push((last, PULL * (*n).clamp(1, 32)));
            }
            None => wants.push((last, 1)),
        }
    }
    // Blocks of symbols sharing one q: (sum of weight · q, sum of weights, symbols).
    let mut blocks: Vec<(i128, i128, usize)> = Vec::with_capacity(k);
    for (q, w) in wants {
        blocks.push((i128::from(q) * i128::from(w), i128::from(w), 1));
        while blocks.len() >= 2 {
            let (a, b) = (blocks[blocks.len() - 2], blocks[blocks.len() - 1]);
            // The lower block wants to lie above the one before: they meet.
            if a.0 * b.1 >= b.0 * a.1 {
                break;
            }
            blocks.pop();
            let len = blocks.len();
            blocks[len - 1] = (a.0 + b.0, a.1 + b.1, a.2 + b.2);
        }
    }
    let mut out = Vec::with_capacity(k);
    for (wq, w, len) in blocks {
        let q = i64::try_from(wq.div_euclid(w.max(1))).unwrap_or(0);
        let q = round_down(q + g / 2, g);
        for _ in 0..len {
            out.push(q - d[out.len()]);
        }
    }
    out
}

/// Crossing-aware track assignment for one channel, after the hyperedge ordering of Sander and of ELK's
/// orthogonal router. Every pair of nets whose spans meet (they cannot share a track) is compared: a stub
/// from the right of the left net crosses the right net's track where it lies within that track's span,
/// and a stub from the left of the right net crosses the left net's track likewise. The cheaper order of
/// each pair becomes an edge, an order where a left stub and a right stub share a height a hard edge (the
/// left one's net must lie left, else the stubs would overlap). A greedy cycle breaking (Eades, Lin and
/// Smyth) turns the edges into one order, ties by first fit (top down, then net), and each net takes the
/// track after the highest track of the nets before it it meets, so nets that do not meet share tracks.
/// A net that would break a hard edge, or that has a stub at the height of another net's stub from the
/// same side, gives way and is returned in the third list.
///
/// Same results as [`assign_tracks`]; quadratic in the nets of the channel, so only for small channels.
fn order_tracks(
    list: &[usize],
    nets: &[NetInfo],
    pin_y: &dyn Fn(&Term) -> i64,
    from_left: &dyn Fn(&Term) -> bool,
    g: i64,
) -> (BTreeMap<usize, usize>, usize, Vec<usize>) {
    // (top, bottom, stubs from the left, stubs from the right, net), stubs sorted.
    type Span = (i64, i64, Vec<i64>, Vec<i64>, usize);
    let mut spans: Vec<Span> = list
        .iter()
        .map(|&i| {
            let (mut left, mut right) = (Vec::new(), Vec::new());
            for t in &nets[i].terms {
                if from_left(t) {
                    left.push(pin_y(t));
                } else {
                    right.push(pin_y(t));
                }
            }
            left.sort_unstable();
            right.sort_unstable();
            let ys = left.iter().chain(&right);
            let top = ys.clone().copied().max().unwrap_or(0);
            let bottom = ys.copied().min().unwrap_or(0);
            (top, bottom, left, right, i)
        })
        .collect();
    spans.sort_by(|a, b| b.0.cmp(&a.0).then(a.4.cmp(&b.4)));
    let k = spans.len();
    work::did(k * k);
    let meets = |a: &Span, b: &Span| a.0 + g > b.1 && b.0 + g > a.1;
    let shares = |a: &[i64], b: &[i64]| a.iter().any(|y| b.binary_search(y).is_ok());
    let within = |ys: &[i64], s: &Span| {
        i64::try_from(ys.iter().filter(|&&y| s.1 < y && y < s.0).count()).unwrap_or(i64::MAX / 4)
    };
    // Nets whose stubs would overlap another's from the same side, whatever the order.
    let mut out_of = vec![false; k];
    for b in 0..k {
        out_of[b] = (0..b).any(|a| {
            !out_of[a]
                && meets(&spans[a], &spans[b])
                && (shares(&spans[a].2, &spans[b].2)
                    || shares(&spans[a].3, &spans[b].3)
                    || (shares(&spans[a].2, &spans[b].3) && shares(&spans[b].2, &spans[a].3)))
        });
    }
    // weight[a·k + b] > 0: a should lie left of b, by that many crossings (HARD: must).
    const HARD: i64 = 1 << 40;
    let mut weight = vec![0i64; k * k];
    let mut meet = vec![false; k * k];
    for a in 0..k {
        for b in a + 1..k {
            if out_of[a] || out_of[b] || !meets(&spans[a], &spans[b]) {
                continue;
            }
            meet[a * k + b] = true;
            meet[b * k + a] = true;
            let (sa, sb) = (&spans[a], &spans[b]);
            if shares(&sa.2, &sb.3) {
                weight[a * k + b] = HARD;
            } else if shares(&sb.2, &sa.3) {
                weight[b * k + a] = HARD;
            } else {
                let a_left = within(&sa.3, sb) + within(&sb.2, sa);
                let b_left = within(&sb.3, sa) + within(&sa.2, sb);
                if a_left < b_left {
                    weight[a * k + b] = b_left - a_left;
                } else if b_left < a_left {
                    weight[b * k + a] = a_left - b_left;
                }
            }
        }
    }
    // Greedy cycle breaking: sources to the front, sinks to the back, else the net with the most weight
    // out over in to the front.
    let mut gone = out_of.clone();
    let (mut ins, mut outs) = (vec![0usize; k], vec![0usize; k]);
    let mut balance = vec![0i64; k];
    for a in 0..k {
        for b in 0..k {
            let w = weight[a * k + b];
            if w > 0 && !gone[a] && !gone[b] {
                outs[a] += 1;
                ins[b] += 1;
                balance[a] = balance[a].saturating_add(w);
                balance[b] = balance[b].saturating_sub(w);
            }
        }
    }
    let (mut front, mut back): (Vec<usize>, Vec<usize>) = (Vec::with_capacity(k), Vec::new());
    while let Some(v) = (0..k)
        .find(|&v| !gone[v] && ins[v] == 0)
        .map(|v| (v, true))
        .or_else(|| (0..k).find(|&v| !gone[v] && outs[v] == 0).map(|v| (v, false)))
        .or_else(|| {
            (0..k)
                .filter(|&v| !gone[v])
                .max_by_key(|&v| (balance[v], std::cmp::Reverse(v)))
                .map(|v| (v, true))
        })
    {
        let (v, to_front) = v;
        if to_front {
            front.push(v);
        } else {
            back.push(v);
        }
        gone[v] = true;
        for u in (0..k).filter(|&u| !gone[u]) {
            let (out_w, in_w) = (weight[v * k + u], weight[u * k + v]);
            if out_w > 0 {
                ins[u] -= 1;
                balance[u] = balance[u].saturating_add(out_w);
            }
            if in_w > 0 {
                outs[u] -= 1;
                balance[u] = balance[u].saturating_sub(in_w);
            }
        }
    }
    front.extend(back.into_iter().rev());
    let order = front;
    let mut rank = vec![0usize; k];
    for (r, &v) in order.iter().enumerate() {
        rank[v] = r;
    }
    // A hard edge against the order: the later net of the pair gives way.
    let mut demoted_at = out_of;
    for a in 0..k {
        for b in 0..k {
            if weight[a * k + b] == HARD && rank[b] < rank[a] && !demoted_at[a] && !demoted_at[b] {
                demoted_at[a.max(b)] = true;
            }
        }
    }
    let mut track = vec![0usize; k];
    let mut used = 0;
    for (r, &v) in order.iter().enumerate() {
        if demoted_at[v] {
            continue;
        }
        let t = order[..r]
            .iter()
            .filter(|&&u| !demoted_at[u] && meet[u * k + v])
            .map(|&u| track[u] + 1)
            .max()
            .unwrap_or(0);
        track[v] = t;
        used = used.max(t + 1);
    }
    let mut assigned = BTreeMap::new();
    let mut demoted = Vec::new();
    for (v, span) in spans.iter().enumerate() {
        if demoted_at[v] {
            demoted.push(span.4);
        } else {
            assigned.insert(span.4, track[v]);
        }
    }
    (assigned, used, demoted)
}
/// Greedy interval colouring, top to bottom (by the net's top pin, then net index): a net takes the first
/// track whose lowest use lies at least one grid step above its top and on which its stubs stay clear of
/// the stubs of nets placed before: at one height a stub from the left must end on a track left of every
/// stub from the right, and two stubs from the same side never share a height. A net without such a
/// track gives way and is returned in the third list. Without such clashes this is plain first fit.
///
/// Returns the track of each placed net and the number of tracks. `O(n log n)` in the nets and pins.
fn assign_tracks(
    list: &[usize],
    nets: &[NetInfo],
    pin_y: &dyn Fn(&Term) -> i64,
    from_left: &dyn Fn(&Term) -> bool,
    g: i64,
) -> (BTreeMap<usize, usize>, usize, Vec<usize>) {
    let mut spans: Vec<(i64, i64, usize)> = list
        .iter()
        .map(|&i| {
            let ys = nets[i].terms.iter().map(pin_y);
            let top = ys.clone().max().unwrap_or(0);
            let bottom = ys.min().unwrap_or(0);
            (top, bottom, i)
        })
        .collect();
    spans.sort_by(|a, b| b.0.cmp(&a.0).then(a.2.cmp(&b.2)));
    let mut lows = Lows::default();
    // At each height with stubs: the rightmost track reached from the left, the leftmost from the right.
    let mut left_at: BTreeMap<i64, usize> = BTreeMap::new();
    let mut right_at: BTreeMap<i64, usize> = BTreeMap::new();
    let mut assigned = BTreeMap::new();
    let mut demoted = Vec::new();
    for (top, bottom, i) in spans {
        let stubs: Vec<(i64, bool)> = nets[i].terms.iter().map(|t| (pin_y(t), from_left(t))).collect();
        work::did(stubs.len());
        // The track must lie strictly between `lo` and `hi`.
        let (mut lo, mut hi, mut blocked) = (None::<usize>, None::<usize>, false);
        for &(y, left) in &stubs {
            let (same, other) = if left {
                (&left_at, &right_at)
            } else {
                (&right_at, &left_at)
            };
            if same.contains_key(&y) {
                blocked = true;
                break;
            }
            if let Some(&t) = other.get(&y) {
                if left {
                    hi = Some(hi.map_or(t, |h| h.min(t)));
                } else {
                    lo = Some(lo.map_or(t, |l| l.max(t)));
                }
            }
        }
        let from = lo.map_or(0, |l| l + 1);
        let below_hi = |t: usize| hi.is_none_or(|h| t < h);
        let track = if blocked {
            None
        } else {
            match lows.first_fit(from, top + g) {
                Some(t) => below_hi(t).then_some(t),
                None => below_hi(lows.len()).then_some(lows.len()),
            }
        };
        let Some(track) = track else {
            demoted.push(i);
            continue;
        };
        lows.set(track, bottom);
        for (y, left) in stubs {
            if left {
                let t = left_at.entry(y).or_insert(track);
                *t = (*t).max(track);
            } else {
                let t = right_at.entry(y).or_insert(track);
                *t = (*t).min(track);
            }
        }
        assigned.insert(i, track);
    }
    (assigned, lows.len(), demoted)
}

/// The lowest use of each track, in a max segment tree so the first track free above a height is found in
/// logarithmic time. Leaves past the last track hold `i64::MIN` and never fit.
#[derive(Debug, Default)]
struct Lows {
    /// Leaves; a power of two (or zero).
    cap: usize,
    len: usize,
    tree: Vec<i64>,
}

impl Lows {
    fn len(&self) -> usize {
        self.len
    }

    /// Sets the lowest use of track `t`, which is an existing track or the next new one.
    fn set(&mut self, t: usize, low: i64) {
        if t >= self.cap {
            let cap = (t + 1).next_power_of_two().max(1);
            let mut tree = vec![i64::MIN; 2 * cap];
            tree[cap..cap + self.len].copy_from_slice(&self.tree[self.cap..self.cap + self.len]);
            for node in (1..cap).rev() {
                tree[node] = tree[2 * node].max(tree[2 * node + 1]);
            }
            self.cap = cap;
            self.tree = tree;
        }
        self.len = self.len.max(t + 1);
        let mut node = self.cap + t;
        self.tree[node] = low;
        while node > 1 {
            node /= 2;
            self.tree[node] = self.tree[2 * node].max(self.tree[2 * node + 1]);
        }
    }

    /// The first track at or after `from` whose lowest use is at least `need`.
    fn first_fit(&self, from: usize, need: i64) -> Option<usize> {
        if from >= self.len {
            return None;
        }
        self.descend(1, 0, self.cap, from, need)
    }

    fn descend(&self, node: usize, lo: usize, hi: usize, from: usize, need: i64) -> Option<usize> {
        work::did(1);
        if hi <= from || self.tree[node] < need {
            return None;
        }
        if hi - lo == 1 {
            return Some(lo);
        }
        let mid = lo + (hi - lo) / 2;
        self.descend(2 * node, lo, mid, from, need)
            .or_else(|| self.descend(2 * node + 1, mid, hi, from, need))
    }
}

#[cfg(test)]
mod tests;
