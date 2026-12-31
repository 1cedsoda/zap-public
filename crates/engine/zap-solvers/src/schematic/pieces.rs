//! The rule that nets do not teleport: every piece of a net that no wire joins to the others has a label.

use std::collections::{BTreeMap, BTreeSet};

use super::taps::flag_kind;
use super::{label_area, label_box};
use crate::schematic::maze;
use crate::schematic::rules::FALLBACK_PINS;
use zap_geom::schematic::symbol;
use zap_geom::schematic::{
    Arranged, Flag, Metrics, Sheet, Term, Wired, Xy, add, scale, text_width, upright_name_box,
};
use zap_model::schematic::Side;

/// Writes the name of a rail symbol along its pin where it would run into another one across. Decided before the wires
/// are routed, which keep clear of the names as they are drawn.
pub(super) fn settle_names(sheet: &Sheet<'_>, arranged: &mut Arranged<'_>, m: Metrics) {
    let mut names = Taken::new(m);
    for (i, net) in sheet.nets.iter().enumerate().filter(|(_, n)| n.rail.is_some()) {
        let mut terms = net.terms.clone();
        terms.sort_by_key(|t| sheet.raws[t.sym].pins[t.pin]);
        for t in terms {
            let offset = arranged.offset[t.sym];
            let pin = &mut arranged.syms[t.sym].pins[t.pin];
            if !pin.across() {
                continue;
            }
            let (at, d, kind) = (
                add(offset, pin.at),
                pin.side.outward(),
                sheet.kind_of(t.sym, t.pin),
            );
            let Some(name) = upright_name_box(at, d, kind, &sheet.nets[i].text, m) else {
                continue;
            };
            if names.count(name) > 0 {
                pin.upright = false;
            } else {
                names.take(name.0, name.1);
            }
        }
    }
}
/// Joins the pins of one rail that stand side by side on a symbol (`en` and `vin` of a regulator, the address pins
/// of a sensor on ground) by a wire, with one rail symbol for all of them.
pub(super) fn join_rails(sheet: &Sheet<'_>, arranged: &mut Arranged<'_>, wired: &mut Wired, m: Metrics) {
    let g = m.g;
    wired.labelled.sort_unstable();
    wired.labelled.dedup();
    // Along the side, per rail, symbol and side.
    let along = |side: Side, p: Xy| match side {
        Side::Left | Side::Right => -p.1,
        Side::Top | Side::Bottom => p.0,
    };
    let mut rows: BTreeMap<(usize, usize, Side), Vec<(i64, Term)>> = BTreeMap::new();
    for &(net, t) in &wired.labelled {
        let pin = &arranged.syms[t.sym].pins[t.pin];
        if sheet.nets[net].rail.is_some() && !sheet.pin_style.contains_key(&pin.path) {
            let row = rows.entry((net, t.sym, pin.side)).or_default();
            row.push((along(pin.side, pin.at), t));
        }
    }
    // The pins whose symbol another one of their chain stands for.
    let mut shared: BTreeSet<(usize, Term)> = BTreeSet::new();
    for ((net, s, side), mut row) in rows {
        row.sort_unstable();
        for chain in row.chunk_by(|a, b| b.0 - a.0 == g) {
            let (Some(first), Some(last), true) = (chain.first(), chain.last(), chain.len() > 1) else {
                continue;
            };
            let at = |t: Term| add(arranged.offset[s], arranged.syms[s].pins[t.pin].at);
            let wires = wired.segs.entry(net).or_default();
            wires.extend(chain.windows(2).map(|w| (at(w[0].1), at(w[1].1))));
            let middle = chain[(chain.len() - 1) / 2];
            let others = chain.iter().filter(|c| c.1 != middle.1);
            shared.extend(others.map(|c| (net, c.1)));
            // Its name is written across the pin where no neighbour on the side comes close.
            let half = text_width(&sheet.nets[net].text, m.text()) / 2 + g;
            let room = arranged.syms[s].pins.iter().all(|pin| {
                let place = along(pin.side, pin.at);
                pin.side != side
                    || (first.0..=last.0).contains(&place)
                    || (place - middle.0).abs() >= half.max(2 * g)
            });
            let pin = &mut arranged.syms[s].pins[middle.1.pin];
            (pin.upright, pin.wide) = (room, room);
        }
    }
    wired.labelled.retain(|l| !shared.contains(l));
}

/// How far, in squares, the pieces without a label look around for what is in the way of one.
const CELL: i64 = 8;

type Rect = (Xy, Xy);

/// Rectangles by the cells they lie in.
pub(super) struct Taken {
    cell: i64,
    cells: BTreeMap<Xy, Vec<Rect>>,
}

impl Taken {
    fn new(m: Metrics) -> Taken {
        Taken {
            cell: CELL * m.g,
            cells: BTreeMap::new(),
        }
    }
    fn cells(&self, r: Rect) -> impl Iterator<Item = Xy> + use<> {
        let c = self.cell;
        let (x, y) = (
            r.0.0.div_euclid(c)..=r.1.0.div_euclid(c),
            r.0.1.div_euclid(c)..=r.1.1.div_euclid(c),
        );
        x.flat_map(move |x| y.clone().map(move |y| (x, y)))
    }

    fn take(&mut self, a: Xy, b: Xy) {
        let r = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
        for cell in self.cells(r) {
            self.cells.entry(cell).or_default().push(r);
        }
    }

    /// How many things lie in `r`; one that lies in several cells of it counts in each.
    pub(super) fn count(&self, r: Rect) -> usize {
        let hit = |o: &&Rect| o.0.0 < r.1.0 && r.0.0 < o.1.0 && o.0.1 < r.1.1 && r.0.1 < o.1.1;
        self.cells(r)
            .filter_map(|cell| self.cells.get(&cell))
            .map(|list| list.iter().filter(hit).count())
            .sum()
    }
}

/// The nets the column router left to the grid router without room for labels ([`FALLBACK_PINS`]) that got labels all
/// the same, one of them on a symbol.
pub(super) fn cramped(
    sheet: &Sheet<'_>,
    arranged: &Arranged<'_>,
    wired: &Wired,
    m: Metrics,
) -> BTreeSet<usize> {
    let mut symbols = Taken::new(m);
    for (sym, xf) in sheet.local.iter().zip(&arranged.frames) {
        for (a, b) in symbol::keep_outs(sym, m) {
            symbols.take(xf.apply(a), xf.apply(b));
        }
    }
    let near = |i: usize| {
        let net = &sheet.nets[i];
        net.rail.is_none() && net.bus.is_none() && (2..=FALLBACK_PINS).contains(&net.terms.len())
    };
    let on_symbol = |t: Term, i: usize| {
        let pin = &arranged.syms[t.sym].pins[t.pin];
        let at = add(arranged.offset[t.sym], pin.at);
        let (a, b) = label_box(sheet.kind_of(t.sym, t.pin), &sheet.nets[i].text, pin, at, m);
        // The label itself, without the room around it.
        let half = m.g / 2;
        symbols.count((add(a, (half, half)), add(b, (-half, -half)))) > 0
    };
    let labelled = wired
        .labelled
        .iter()
        .filter(|(i, t)| near(*i) && on_symbol(*t, *i));
    labelled.map(|(i, _)| *i).collect()
}
/// Everything drawn that a label must not cover.
pub(super) fn taken(sheet: &Sheet<'_>, arranged: &Arranged<'_>, wired: &Wired, m: Metrics) -> Taken {
    let mut out = Taken::new(m);
    for (sym, xf) in sheet.local.iter().zip(&arranged.frames) {
        for (a, b) in symbol::keep_outs(sym, m) {
            out.take(xf.apply(a), xf.apply(b));
        }
    }
    for &(a, b) in wired.segs.values().flatten() {
        out.take(a, b);
    }
    for &(i, t) in &wired.labelled {
        let pin = &arranged.syms[t.sym].pins[t.pin];
        let at = add(arranged.offset[t.sym], pin.at);
        let (a, b) = label_box(sheet.kind_of(t.sym, t.pin), &sheet.nets[i].text, pin, at, m);
        out.take(a, b);
    }
    for flag in &wired.flags {
        let kind = flag_kind(sheet, flag.net);
        let text = &sheet.nets[flag.net].text;
        let (a, b) = label_area((kind, text, false), flag.at, flag.out, m);
        out.take(a, b);
    }
    for tap in &wired.taps {
        out.take(tap.on, tap.at);
    }
    out
}

fn root(parent: &[usize], mut i: usize) -> usize {
    while parent[i] != i {
        i = parent[i];
    }
    i
}

/// A piece of a net: its wires and the pins on them, or one pin alone.
#[derive(Default)]
pub(super) struct Piece {
    pub wires: Vec<(Xy, Xy)>,
    pub pins: Vec<Term>,
}

/// The pieces of a net; `taps` are the points at which it enters buses, with the bus: one bus joins its own.
pub(super) fn pieces(wires: &[(Xy, Xy)], pins: &[(Xy, Term)], taps: &[(usize, Xy)]) -> Vec<Piece> {
    let wires = maze::normalize(wires);
    let mut points: Vec<Xy> = wires.iter().flat_map(|(a, b)| [*a, *b]).collect();
    points.extend(pins.iter().map(|p| p.0));
    points.sort_unstable();
    points.dedup();
    let index = |p: &Xy| points.binary_search(p).unwrap_or(0);
    let mut parent: Vec<usize> = (0..points.len()).collect();
    for (a, b) in &wires {
        let (a, b) = (root(&parent, index(a)), root(&parent, index(b)));
        parent[a.max(b)] = a.min(b);
    }
    let mut entered: BTreeMap<usize, usize> = BTreeMap::new();
    for (bus, at) in taps {
        let Ok(at) = points.binary_search(at) else {
            continue;
        };
        let first = *entered.entry(*bus).or_insert(at);
        let (a, b) = (root(&parent, first), root(&parent, at));
        parent[a.max(b)] = a.min(b);
    }
    let mut out: BTreeMap<usize, Piece> = BTreeMap::new();
    for wire in wires {
        let piece = out.entry(root(&parent, index(&wire.0))).or_default();
        piece.wires.push(wire);
    }
    for (at, t) in pins {
        out.entry(root(&parent, index(at))).or_default().pins.push(*t);
    }
    out.into_values().collect()
}

/// Puts a label on every piece without one of a net that is drawn in several: at its pin, or for wired pins on the
/// wire, where it covers the least.
pub(super) fn label_pieces(sheet: &Sheet<'_>, arranged: &Arranged<'_>, wired: &mut Wired, m: Metrics) {
    let g = m.g;
    let mut labelled: BTreeMap<usize, Vec<Term>> = BTreeMap::new();
    for &(i, t) in &wired.labelled {
        labelled.entry(i).or_default().push(t);
    }
    let mut taps: BTreeMap<usize, Vec<(usize, Xy)>> = BTreeMap::new();
    for tap in &wired.taps {
        taps.entry(tap.net).or_default().push((tap.bus, tap.at));
    }
    let flagged: BTreeSet<usize> = wired.flags.iter().map(|f| f.net).collect();
    let mut bare: Vec<(usize, Piece)> = Vec::new();
    for (i, net) in sheet.nets.iter().enumerate() {
        let at = |t: &Term| {
            let pin = &arranged.syms[t.sym].pins[t.pin];
            (add(arranged.offset[t.sym], pin.at), *t)
        };
        let pins: Vec<(Xy, Term)> = net.terms.iter().map(at).collect();
        let wires = wired.segs.get(&i).map_or(&[][..], Vec::as_slice);
        // Labels at every pin, or one tree of wires.
        let named = labelled.get(&i).map_or(&[][..], Vec::as_slice);
        if named.len() == pins.len() {
            continue;
        }
        let taps = taps.get(&i).map_or(&[][..], Vec::as_slice);
        let pieces = pieces(wires, &pins, taps);
        // An entry with a label is a piece of its own: the bus.
        if pieces.len() > 1 || flagged.contains(&i) {
            let without = |p: &Piece| !p.pins.iter().any(|t| named.contains(t));
            bare.extend(pieces.into_iter().filter(without).map(|p| (i, p)));
        }
    }
    if bare.is_empty() {
        return;
    }
    let mut taken = taken(sheet, arranged, wired, m);
    for (i, piece) in bare {
        let net = &sheet.nets[i];
        if piece.wires.is_empty() {
            wired.labelled.extend(piece.pins.iter().map(|t| (i, *t)));
            continue;
        }
        let kind = flag_kind(sheet, i);
        let spots = piece.wires.iter().flat_map(|&(a, b)| {
            let d = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
            let squares = ((b.0 - a.0).abs() + (b.1 - a.1).abs()) / g;
            (1..squares.max(2)).flat_map(move |k| {
                let at = if squares > 1 { add(a, scale(d, k * g)) } else { a };
                [(-d.1, d.0), (d.1, -d.0)].map(|out| (at, out))
            })
        });
        let best = spots.min_by_key(|&(at, out)| {
            let (a, b) = label_area((kind, &net.text, false), at, out, m);
            // Lying rather than standing, all else being equal.
            (taken.count((a, b)), out.0 == 0, at, out)
        });
        if let Some((at, out)) = best {
            let (a, b) = label_area((kind, &net.text, false), at, out, m);
            taken.take(a, b);
            wired.flags.push(Flag { net: i, at, out });
        }
    }
}
