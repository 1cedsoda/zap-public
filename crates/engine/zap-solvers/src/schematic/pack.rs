//! Laying out the units of the automatic arrangement one by one and packing them (step 6 of the design in
//! `rules.rs`): a sheet of separate circuits reads as a page of blocks, close to [`ASPECT`], instead of one tall
//! stack.

use crate::schematic::order;
use crate::schematic::place::{Arrangement, Placement};
use crate::schematic::route;
use crate::schematic::rules::{ASPECT, TAB_ROWS, UNIT_GAP};

use zap_geom::schematic::Layout;
use zap_geom::schematic::symbol::Sym;
use zap_geom::schematic::{Metrics, Xy, add, round_down, round_up};
use zap_geom::schematic::{NetInfo, Term};
use zap_model::schematic::LabelKind;

/// About how wide the port tab is, in squares.
const TAB_WIDTH: i64 = 6;
/// The heights of columns and widths of rows that are tried, in tenths of those of a sheet without a gap.
const TRIED: [i64; 7] = [0, 8, 10, 11, 12, 14, 17];

/// The layout of every unit, translated into one sheet; indices as in `syms` and `nets`. The units go in their
/// order into columns or rows ([`arrange_blocks`]). Up to [`TAB_ROWS`] units with a symbol `ported` (on a net with a
/// port of the sheet) go one above the other at the side of the port tab, the left one when `tab_left`. Linear in
/// the sheet.
pub(crate) fn pack(
    syms: &[Sym],
    arrangement: &Arrangement,
    nets: &[NetInfo],
    kind: &dyn Fn(Term) -> LabelKind,
    (ported, tab_left): (&[bool], bool),
    m: Metrics,
) -> Layout {
    let g = m.g;
    let units = &arrangement.units;
    // Each symbol's unit and index within it.
    let mut unit_of = vec![(0usize, 0usize); syms.len()];
    for (u, unit) in units.iter().enumerate() {
        for (i, &s) in unit.members.iter().enumerate() {
            unit_of[s] = (u, i);
        }
    }
    // Each unit's share of every net, in the unit's indices; a signal net lies in one unit, a rail is
    // split among all of them.
    let mut parts: Vec<(usize, usize, Term)> = Vec::new();
    for (ni, net) in nets.iter().enumerate() {
        for t in &net.terms {
            let (u, i) = unit_of[t.sym];
            parts.push((u, ni, Term { sym: i, pin: t.pin }));
        }
    }
    parts.sort_unstable();
    let mut unit_nets: Vec<Vec<NetInfo>> = vec![Vec::new(); units.len()];
    let mut net_ids: Vec<Vec<usize>> = vec![Vec::new(); units.len()];
    for (u, ni, t) in parts {
        if net_ids[u].last() != Some(&ni) {
            net_ids[u].push(ni);
            unit_nets[u].push(NetInfo {
                name: nets[ni].name.clone(),
                text: nets[ni].text.clone(),
                named: nets[ni].named,
                rail: nets[ni].rail,
                bus: nets[ni].bus.clone(),
                roomy: nets[ni].roomy,
                terms: Vec::new(),
            });
        }
        if let Some(net) = unit_nets[u].last_mut() {
            net.terms.push(t);
        }
    }
    let laid: Vec<Layout> = units
        .iter()
        .zip(&unit_nets)
        .map(|(unit, unit_nets)| {
            let sub: Vec<Sym> = unit.members.iter().map(|&s| syms[s].clone()).collect();
            let members = &unit.members;
            let sub_kind = |t: Term| {
                kind(Term {
                    sym: members[t.sym],
                    pin: t.pin,
                })
            };
            let lay = |p: &Placement| route::layout(&sub, p, unit_nets, &sub_kind, m);
            order::settle(unit.local(&arrangement.lane), &sub, m, &lay)
        })
        .collect();

    let gap = UNIT_GAP * g;
    let sizes: Vec<Xy> = laid
        .iter()
        .map(|l| {
            (
                round_up(l.max.0 - l.min.0, g) + g,
                round_up(l.max.1 - l.min.1, g) + g,
            )
        })
        .collect();
    let (by_tab, others): (Vec<usize>, Vec<usize>) =
        (0..units.len()).partition(|&u| units[u].members.iter().any(|&s| ported.get(s) == Some(&true)));
    let corners = if by_tab.len() > TAB_ROWS || others.is_empty() && by_tab.len() < 2 {
        let all: Vec<usize> = (0..units.len()).collect();
        // The tab, and two signals of each circuit on their way down to it.
        let tab = i64::try_from(by_tab.len()).map_or(0, |n| if n > 0 { (TAB_WIDTH + 2 * n) * g } else { 0 });
        arrange_blocks(&all, &sizes, (tab, 0), gap).0
    } else {
        let mut stack = (0, 0);
        for &u in &by_tab {
            stack = (stack.0.max(sizes[u].0), stack.1 + sizes[u].1 + gap);
        }
        let (mut corners, (width, _)) = arrange_blocks(&others, &sizes, stack, gap);
        let left = if tab_left { -(stack.0 + gap) } else { width };
        let mut y = 0;
        for &u in &by_tab {
            corners[u] = (left, y);
            y -= sizes[u].1 + gap;
        }
        corners
    };

    let mut out = Layout {
        offset: vec![(0, 0); syms.len()],
        ..Layout::default()
    };
    let (mut lo, mut hi) = ((i64::MAX, i64::MAX), (i64::MIN, i64::MIN));
    for (u, (unit, l)) in units.iter().zip(&laid).enumerate() {
        let (x, y) = corners[u];
        let d: Xy = (round_up(x - l.min.0, g), round_down(y - l.max.1, g));
        lo = (lo.0.min(d.0 + l.min.0), lo.1.min(d.1 + l.min.1));
        hi = (hi.0.max(d.0 + l.max.0), hi.1.max(d.1 + l.max.1));
        let global = |ni: usize| net_ids[u][ni];
        let term = |t: Term| Term {
            sym: unit.members[t.sym],
            pin: t.pin,
        };
        for (i, &s) in unit.members.iter().enumerate() {
            out.offset[s] = add(l.offset[i], d);
        }
        out.wires.extend(
            l.wires
                .iter()
                .map(|&(ni, a, b)| (global(ni), add(a, d), add(b, d))),
        );
        out.junctions
            .extend(l.junctions.iter().map(|&(ni, at)| (global(ni), add(at, d))));
        out.labels
            .extend(l.labels.iter().map(|&(ni, t)| (global(ni), term(t))));
        out.rails
            .extend(l.rails.iter().map(|&(ni, t)| (global(ni), term(t))));
    }
    if laid.is_empty() {
        (lo, hi) = ((0, 0), (0, 0));
    }
    (out.min, out.max) = (lo, hi);
    out
}

/// Where the blocks `list` go, as their top left corners by block, and the width and height of all with a gap at the
/// end. They run down in columns, a new one where a block would pass the height tried, or along rows, whichever makes
/// the smallest sheet of the shape [`ASPECT`] with `beside`, the size of what stands next to them. A few heights and
/// widths are tried, whatever the number of blocks.
fn arrange_blocks(list: &[usize], sizes: &[Xy], beside: Xy, gap: i64) -> (Vec<Xy>, Xy) {
    let area: i128 = list
        .iter()
        .map(|&u| i128::from(sizes[u].0 + gap) * i128::from(sizes[u].1 + gap))
        .sum::<i128>()
        + i128::from(beside.0) * i128::from(beside.1);
    let side = |a: i64, b: i64| {
        let square = area * i128::from(a) / i128::from(b.max(1));
        i64::try_from(u128::try_from(square).unwrap_or(0).isqrt()).unwrap_or(i64::MAX)
    };
    let tallest = list.iter().map(|&u| sizes[u].1).max().unwrap_or(0);
    let widest = list.iter().map(|&u| sizes[u].0).max().unwrap_or(0);
    let mut best: Option<((i128, i128), Vec<Xy>, Xy)> = None;
    for down in [true, false] {
        let (least, wanted) = match down {
            true => (tallest, side(ASPECT.1, ASPECT.0)),
            false => (widest, side(ASPECT.0, ASPECT.1)),
        };
        for tenths in TRIED {
            let limit = least.max(wanted / 10 * tenths);
            let mut corners = vec![(0, 0); sizes.len()];
            // Along the column or row, across to the next one, and the extent of this one.
            let (mut along, mut across, mut extent, mut far) = (0i64, 0i64, 0i64, 0i64);
            for &u in list {
                let (a, b) = if down { (sizes[u].1, sizes[u].0) } else { sizes[u] };
                if along > 0 && along + a > limit {
                    across += extent + gap;
                    (along, extent) = (0, 0);
                }
                corners[u] = if down { (across, -along) } else { (along, -across) };
                along += a + gap;
                extent = extent.max(b);
                far = far.max(along);
            }
            across += extent + gap;
            let size = if down { (across, far) } else { (far, across) };
            let whole = (i128::from(size.0 + beside.0), i128::from(size.1.max(beside.1)));
            let sheet = (whole.0 * i128::from(ASPECT.1)).max(whole.1 * i128::from(ASPECT.0));
            let cost = (sheet, whole.0 * whole.1);
            if best.as_ref().is_none_or(|b| cost < b.0) {
                best = Some((cost, corners, size));
            }
        }
    }
    best.map_or_else(
        || (vec![(0, 0); sizes.len()], (0, 0)),
        |(_, corners, size)| (corners, size),
    )
}
