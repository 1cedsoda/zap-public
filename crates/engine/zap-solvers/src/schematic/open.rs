//! Blocks drawn open on the sheet of their parent (`expand`): room for them in the view of a sheet that is arranged
//! with the blocks closed.
//!
//! Opening a block changes no arrangement. The block grows around its ports, which stay where the wires of the
//! parent meet them, and the sheet is cut along its edges and pulled apart only as far as something is in the way
//! ([`Cut`]). Every symbol then stands where the view has it, and the wires are routed anew around them. So a block
//! that is closed again leaves the sheet as it was, and no pinned arrangement is out of date.

use std::collections::BTreeMap;

use zap_geom::schematic::symbol::{self, Interior, Sym};
use zap_geom::schematic::{Cut, DesignNets, Laid, Metrics, Sheet, Xf, Xy, add, point, round_down, round_up};
use zap_model::Path;
use zap_model::schematic::{Options, SymbolKind};

use super::pinned::{held, read};
use super::{Layouts, lay_out_with};

/// The lower left and upper right corners of a box.
type Area = (Xy, Xy);
/// The insides of the blocks that are drawn open on a sheet, by instance path.
pub type Interiors = BTreeMap<Path, Interior>;

/// The view of a sheet with room for its open blocks.
#[derive(Clone, Debug)]
pub struct Spread {
    /// Every symbol held where the view has it.
    pub options: Options,
    /// From the sheet to the view, in this order.
    pub cuts: Vec<Cut>,
    /// How far the view draws a symbol from where the sheet has it, by symbol path. Of an open block it is the origin of
    /// its own sheet that lies there.
    pub aside: BTreeMap<Path, Xy>,
    /// The symbols with a stated position that are not drawn there, in path order.
    pub moved: Vec<Path>,
}

/// Lays out the view `spread` of `sheet` with the blocks of `inside` open.
pub fn lay_out_open<'a>(
    nets: &'a DesignNets<'_>,
    sheet: &'a Path,
    spread: &'a Spread,
    inside: &Interiors,
    layouts: Option<&Layouts>,
) -> Laid<'a> {
    lay_out_with(nets, sheet, &spread.options, inside, layouts)
}

/// Puts the blocks of `inside` open into `sheet`.
pub(super) fn open(sheet: &mut Sheet<'_>, inside: &Interiors, m: Metrics) {
    for s in 0..sheet.raws.len() {
        if let Some(sym) = opened(sheet, s, inside, m) {
            sheet.local[s] = sym;
            // Its ports have the order of the tab.
            sheet.rebuild[s] = None;
        }
    }
}

/// The block `s` drawn open, when `inside` has its inside.
fn opened(sheet: &Sheet<'_>, s: usize, inside: &Interiors, m: Metrics) -> Option<Sym> {
    let raw = sheet.raws.get(s).filter(|raw| !raw.port)?;
    let interior = inside.get(&raw.sym_path)?;
    let recipe = sheet.rebuild.get(s)?.as_ref()?;
    let sym = symbol::expanded(
        raw.sym_path.clone(),
        recipe.name.clone(),
        recipe.fields.clone(),
        recipe.pins.clone(),
        interior,
        m,
    );
    Some(sym)
}

/// Makes room in `laid`, the sheet with its blocks closed as `options` state it, for the blocks of `inside`.
pub fn spread(laid: &Laid<'_>, options: &Options, inside: &Interiors) -> Spread {
    let m = Metrics::of(options);
    let (sheet, arranged) = (&laid.sheet, &laid.arranged);
    let mut frames = arranged.frames.clone();
    // What each symbol covers, and with room for its labels.
    let mut bodies: Vec<(Xy, Xy)> = Vec::new();
    let mut rooms: Vec<(Xy, Xy)> = Vec::new();
    for ((local, frame), (sym, off)) in sheet
        .local
        .iter()
        .zip(&frames)
        .zip(arranged.syms.iter().zip(&arranged.offset))
    {
        let (a, b) = symbol::keep_out(local, m);
        bodies.push(frame.area(a, b));
        rooms.push((add(*off, sym.min), add(*off, sym.max)));
    }
    let mut cuts = Vec::new();
    for s in 0..sheet.raws.len() {
        let Some(sym) = opened(sheet, s, inside, m) else {
            continue;
        };
        let frame = in_place(&sheet.local[s], frames[s], &sym, m);
        let grown = frame.area(sym.min, sym.max);
        let others: Vec<usize> = (0..sheet.raws.len())
            .filter(|&i| i != s && Some(i) != arranged.tab)
            .collect();
        let cut = cut(
            edges(bodies[s], &others, &bodies),
            grown,
            &others,
            (&bodies, &rooms),
            m,
        );
        for i in others {
            let by = cut.shift(point(bodies[i].0), point(bodies[i].1));
            let by = (by.0.0, by.1.0);
            for area in [&mut bodies[i], &mut rooms[i]] {
                *area = (add(area.0, by), add(area.1, by));
            }
            frames[i].off = add(frames[i].off, by);
        }
        (frames[s], bodies[s], rooms[s]) = (frame, grown, grown);
        cuts.push(cut);
    }

    let mut out = options.clone();
    // They hold already, or cannot; the symbols stand where they came to stand.
    out.relations.clear();
    let mut aside = BTreeMap::new();
    let mut moved = Vec::new();
    let seats = read(laid);
    for (s, raw) in sheet.raws.iter().enumerate().filter(|(_, raw)| !raw.port) {
        let (path, was, is) = (&raw.sym_path, arranged.frames[s], frames[s]);
        aside.insert(path.clone(), (is.off.0 - was.off.0, is.off.1 - was.off.1));
        out.near.remove(path);
        let is_open = inside.contains_key(path);
        if !is_open && is.off != was.off && options.placements.contains_key(path) {
            moved.push(path.clone());
        }
        if let Some(stated) = out.placements.get_mut(path) {
            stated.at = point(is.off);
            if is_open {
                (stated.quarter_turns, stated.mirror) = (Some(is.quarter), is.mirror);
            }
        } else if let Some(seat) = seats.get(path) {
            let mut held = held(raw, seat);
            held.pose.at = point(is.off);
            held.pose.quarter_turns = Some(is.quarter % 4);
            out.held.insert(path.clone(), held);
        }
    }
    let on_sheet: Vec<&zap_model::schematic::FixedWire> = arranged.wire_nets.iter().map(|w| w.1).collect();
    for wire in out.wires.iter_mut().filter(|w| on_sheet.contains(&&**w)) {
        for at in &mut wire.via {
            *at = cuts.iter().fold(*at, |at, cut| cut.apply(at));
        }
    }
    Spread {
        options: out,
        cuts,
        aside,
        moved,
    }
}

/// Where `open` stands so that its uppermost port stays where `closed` has it in `frame`; a block without ports keeps
/// its upper left corner. It is never turned: its sheet reads as when it is opened alone.
fn in_place(closed: &Sym, frame: Xf, open: &Sym, m: Metrics) -> Xf {
    debug_assert_eq!(closed.kind, SymbolKind::Block);
    let standing = Xf {
        quarter: 0,
        off: (0, 0),
        ..frame
    };
    let port = open
        .pins
        .iter()
        .enumerate()
        .max_by_key(|(k, pin)| (pin.at.1, std::cmp::Reverse(*k)));
    let ends = port.and_then(|(k, pin)| Some((frame.apply(closed.pins.get(k)?.at), standing.apply(pin.at))));
    let (was, is) = ends.unwrap_or_else(|| {
        let corner = |(lo, hi): (Xy, Xy)| (lo.0, hi.1);
        let of = |frame: Xf, sym: &Sym| corner(frame.area(sym.min, sym.max));
        (of(frame, closed), of(standing, open))
    });
    let h = m.raster();
    let near = |v: i64| round_down(v + h / 2, h);
    Xf {
        off: (near(was.0 - is.0), near(was.1 - is.1)),
        ..standing
    }
}

/// The edges a sheet is cut along around the block that covers `block`. Where a stated position has a symbol reach a
/// little over an edge, the edge gives way, not beyond the middle, so that the symbol moves with what lies beyond it.
fn edges(block: (Xy, Xy), others: &[usize], bodies: &[(Xy, Xy)]) -> (Xy, Xy) {
    let (lo, hi) = block;
    let middle = ((lo.0 + hi.0) / 2, (lo.1 + hi.1) / 2);
    let mut out = block;
    for &(a, b) in others.iter().filter_map(|i| bodies.get(*i)) {
        let over = [b.0 - lo.0, hi.0 - a.0, b.1 - lo.1, hi.1 - a.1];
        let least = over.into_iter().min().unwrap_or(0);
        match over.iter().position(|v| *v == least) {
            _ if least <= 0 => {}
            Some(0) => out.0.0 = out.0.0.max(b.0.min(middle.0)),
            Some(1) => out.1.0 = out.1.0.min(a.0.max(middle.0)),
            Some(2) => out.0.1 = out.0.1.max(b.1.min(middle.1)),
            _ => out.1.1 = out.1.1.min(a.1.max(middle.1)),
        }
    }
    out
}
/// The cut that makes room for `grown` around the block that covered `block`: as much of it on each side as keeps
/// the others two squares away.
fn cut(
    block: (Xy, Xy),
    grown: (Xy, Xy),
    others: &[usize],
    (bodies, rooms): (&[Area], &[Area]),
    m: Metrics,
) -> Cut {
    let g = m.g;
    let mut cut = Cut {
        min: point(block.0),
        max: point(block.1),
        left: Default::default(),
        right: Default::default(),
        down: Default::default(),
        up: Default::default(),
    };
    let lo = (grown.0.0 - 2 * g, grown.0.1 - 2 * g);
    let hi = (grown.1.0 + 2 * g, grown.1.1 + 2 * g);
    let most = |of: &mut dyn Iterator<Item = i64>| round_up(of.max().unwrap_or(0).max(0), g);
    let beside = |i: &&usize| bodies[**i].1.0 <= block.0.0 || bodies[**i].0.0 >= block.1.0;
    // What stands above or below has only that way to go; the rest goes to its side, unless this took it far enough.
    let mut column = others.iter().filter(|i| !beside(i));
    let above = &mut column
        .clone()
        .filter(|i| bodies[**i].0.1 >= block.1.1)
        .map(|i| hi.1 - rooms[*i].0.1);
    let below = &mut column
        .by_ref()
        .filter(|i| bodies[**i].1.1 <= block.0.1)
        .map(|i| rooms[*i].1.1 - lo.1);
    cut.up.0 = most(above);
    cut.down.0 = most(below);
    let in_the_way = |i: &&usize| {
        let by = cut.shift(point(bodies[**i].0), point(bodies[**i].1)).1.0;
        rooms[**i].0.1 + by < hi.1 && lo.1 < rooms[**i].1.1 + by
    };
    let row: Vec<usize> = others.iter().filter(beside).filter(in_the_way).copied().collect();
    let left = &mut row
        .iter()
        .filter(|i| bodies[**i].1.0 <= block.0.0)
        .map(|i| rooms[*i].1.0 - lo.0);
    let right = &mut row
        .iter()
        .filter(|i| bodies[**i].0.0 >= block.1.0)
        .map(|i| hi.0 - rooms[*i].0.0);
    (cut.left.0, cut.right.0) = (most(left), most(right));
    cut
}
