//! Generated symbols: a box with the ports as pins for any instance, a small dedicated symbol for
//! two-terminal passives, a puzzle piece for a block and its counterpart, the port tab, for the ports of the
//! sheet's own component (see `piece.rs`). Geometry is local (connection points on the grid, y up) and drawn
//! later at the offset placement gives it.

use std::collections::BTreeMap;

use zap_model::Path;
use zap_model::schematic::{Glyph, LabelKind, PassiveKind, PinRole, RailKind, Side, SymbolKind, classify};

use crate::schematic::{
    Metrics, Xy, add, label_reach, mirror_x, round_down, round_up, scale, text_width, turn,
};

mod comb;
mod glyph;
mod own;
mod piece;

pub use comb::{Comb, Entry, Member};
pub use glyph::unit_of;
pub use own::{Art, Form, Mark, dress, has_places, own};
pub use piece::{Interior, expanded, mating_edge, outline, tab};

/// A pin as the symbol generator needs it.
#[derive(Clone, Debug)]
pub struct PinIn {
    pub path: Path,
    /// Relative to the instance (`vin`, `pwr.vcc`, `d[2]`).
    pub name: String,
    pub role: Option<PinRole>,
    pub rail: Option<RailKind>,
    /// The net the pin is on.
    pub net: Option<String>,
    /// The label the pin gets where it is not wired; room is kept for it at top and bottom pins.
    pub label: Option<LabelKind>,
    /// Shown next to the pin's name, in a lighter color.
    pub number: Option<u32>,
    /// Pins of one group (an interface, a bus, a function) sit together on their side, a square apart
    /// from other groups of more than one pin.
    pub group: Option<String>,
    /// A stated side and place in the order along it (symbol editing); `None`: automatic.
    pub slot: Option<(Side, Option<u32>)>,
    /// The pin is a whole interface port, drawn as one bus: the members a part shows as pins, gathered into it. A
    /// block shows none.
    pub bus: Option<Vec<Member>>,
    /// The interface port of a block this pin is a member of, which leaves the block as one bus and is taken apart
    /// beside it: the port and its name.
    pub member_of: Option<(Path, String)>,
}

#[derive(Clone, Debug)]
pub struct SymPin {
    pub path: Path,
    pub name: String,
    pub number: Option<u32>,
    pub side: Side,
    /// The connection point, on the grid.
    pub at: Xy,
    /// Where the lead meets the body.
    pub attach: Xy,
    /// A rail name at this (top or bottom) pin is written horizontally: there is room beside it.
    pub upright: bool,
    /// A rail symbol at this pin may be drawn wide: no pin beside it on its side for two squares.
    pub wide: bool,
    /// The connection point of a bus.
    pub bus: bool,
    /// Its lead and name belong to a comb of the symbol.
    pub combed: bool,
}

impl SymPin {
    /// Whether the name of a rail symbol here is written across the pin instead of along it: only at a pin that
    /// leaves up or down, where there is room.
    pub fn across(&self) -> bool {
        self.upright && matches!(self.side, Side::Top | Side::Bottom)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Shape {
    Box {
        w: i64,
        h: i64,
        /// The center of the area inside the body the fields are set in.
        fields_at: Xy,
    },
    Two {
        kind: PassiveKind,
        vertical: bool,
        /// The connection point at the start of the axis (left or top) is the anode.
        anode_first: bool,
        /// Drawn 0.9 squares across instead of 1.8: something passes close beside it.
        compact: bool,
    },
    /// A drawn symbol; `bulk`: a MOSFET's body has a pin of its own.
    Glyph { glyph: Glyph, bulk: bool },
    /// The drawing of a `symbol` module of the design, and the area it covers.
    Own { body: (Xy, Xy) },
    /// A block in its parent's sheet: a piece with its ports on a concave right edge.
    Block {
        /// The corners of its outline (lower left, upper right).
        body: (Xy, Xy),
        /// The heights of the first and the last port; `None` without ports: a plain rectangle.
        rows: Option<(i64, i64)>,
        fields_at: Xy,
        /// Drawn as a box around its own sheet, whose port tab carries the names of the ports.
        open: bool,
    },
    /// The port tab of a module's own sheet: the piece whose convex left edge fits a block's.
    Tab {
        /// The corners of its outline without the bump, which stands out to the left of it.
        body: (Xy, Xy),
        rows: Option<(i64, i64)>,
    },
}

/// One line of text a symbol or a trace shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub text: String,
    /// The name stands out; everything else is muted.
    pub name: bool,
    /// A provisional designator.
    pub italic: bool,
}

/// The size of a block of `n` lines of text at most `widest` wide.
pub fn field_size(fields: &[Field], m: Metrics) -> Xy {
    let widest = fields
        .iter()
        .map(|f| text_width(&f.text, m.text()))
        .max()
        .unwrap_or(0);
    let n = i64::try_from(fields.len()).unwrap_or(0);
    (widest, n * line_pitch(m))
}

/// The distance between lines of a field block.
pub fn line_pitch(m: Metrics) -> i64 {
    m.tenths(12)
}

/// A generated symbol in local coordinates. `min`/`max` hold everything the symbol draws, including
/// room for labels at top and bottom pins, and are aligned to the grid.
#[derive(Clone, Debug)]
pub struct Sym {
    pub instance: Path,
    pub label: String,
    /// What the symbol shows besides its pins, one line each: name first, then component, value and
    /// stated fields. A box sets them inside; for other symbols the sheet finds them a place outside.
    pub fields: Vec<Field>,
    pub kind: SymbolKind,
    pub shape: Shape,
    /// What is drawn in place of what the shape has: the strokes of the design's own `symbol` module.
    pub art: Option<Art>,
    /// In path order.
    pub pins: Vec<SymPin>,
    /// In the symbol's own frame, however it is posed.
    pub combs: Vec<Comb>,
    pub min: Xy,
    pub max: Xy,
}

impl Sym {
    pub fn width(&self) -> i64 {
        self.max.0 - self.min.0
    }
}

/// How the sheet decided to draw an instance (from its `symbol` parameter or the name rules).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    /// A box: a part's, or a block's (`part: false`).
    Box {
        part: bool,
    },
    Passive(PassiveKind),
    Glyph(Glyph),
    /// By the `symbol` module of the part ([`own`]); [`make`] gives the box that stands in for it.
    Own,
}

/// Builds the symbol for one instance. `pins` are in path order; `fields` starts with the name. A drawing
/// whose terminals the pins do not match falls back to a box.
pub fn make(
    instance: Path,
    label: String,
    fields: Vec<Field>,
    drawn: Drawn,
    pins: Vec<PinIn>,
    m: Metrics,
) -> Sym {
    match drawn {
        Drawn::Passive(kind) if pins.len() == 2 => two_terminal(instance, label, fields, kind, pins, None, m),
        Drawn::Glyph(g) => match glyph::build(
            instance.clone(),
            label.clone(),
            fields.clone(),
            g,
            pins.clone(),
            m,
        ) {
            Some(sym) => sym,
            None => boxed(instance, label, fields, SymbolKind::Part, pins, m),
        },
        Drawn::Box { part: false } => piece::block(instance, label, fields, pins, m),
        Drawn::Box { part: true } | Drawn::Passive(_) | Drawn::Own => {
            boxed(instance, label, fields, SymbolKind::Part, pins, m)
        }
    }
}

/// A pin name as a sort key that orders numbers by value: `gpio2` before `gpio10`.
fn natural(name: &str) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = Vec::new();
    let mut text = String::new();
    let mut digits = String::new();
    for c in name.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            if !digits.is_empty() {
                out.push((std::mem::take(&mut text), digits.parse().unwrap_or(u64::MAX)));
                digits.clear();
            }
            text.push(c);
        }
    }
    out.push((text, digits.parse().unwrap_or(0)));
    out
}

/// The room a label at a pin needs beyond its connection point.
fn reach(pin: &PinIn, upright: bool, m: Metrics) -> i64 {
    pin.label.map_or(0, |kind| {
        label_reach(kind, pin.net.as_deref().unwrap_or(""), upright, m)
    })
}

/// Whether a label of `kind` can be written horizontally at a vertical pin.
fn rail(kind: Option<LabelKind>) -> bool {
    matches!(kind, Some(LabelKind::Supply | LabelKind::Ground))
}

/// The length of a two-terminal symbol in grid squares, from one connection point to the other.
///
/// A resistor's body keeps its long shape at both widths (at least twice as long as wide): 2 squares long
/// when compact, 4 at full width, its ends on the edges of grid squares, with a lead of at least one
/// square at each end. Other passives have a body of two squares between one-square leads.
fn span(kind: PassiveKind) -> i64 {
    match kind {
        PassiveKind::Resistor => 7,
        _ => 4,
    }
}

/// Where the body starts and ends along the axis, at full width.
pub fn body_span(kind: PassiveKind, g: i64) -> (i64, i64) {
    match kind {
        PassiveKind::Resistor => (g + g / 2, 5 * g + g / 2),
        _ => (g, 3 * g),
    }
}

/// How a two-terminal symbol lies: upright or not, and which of its pins (in path order) is at the start
/// of its axis, the top or the left end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Orient {
    pub vertical: bool,
    pub first: usize,
}

impl Orient {
    /// The drawing as it is in the library: lying, the anode on the left, else the first pin.
    pub fn drawn(pins: &[PinIn]) -> Orient {
        let anode = |i: usize| pins.get(i).and_then(|p| classify::is_anode(&p.name));
        let first = match (anode(0), anode(1)) {
            (Some(false), _) | (None, Some(true)) => 1,
            _ => 0,
        };
        Orient {
            vertical: false,
            first,
        }
    }

    /// How it stands where nobody says so: upright with a rail, supply up and ground down; else as it is drawn.
    pub fn usual(pins: &[PinIn]) -> Orient {
        let rail = |i: usize, r: RailKind| pins.get(i).is_some_and(|p| p.rail == Some(r));
        let first = if rail(0, RailKind::Ground) || rail(1, RailKind::Supply) {
            1
        } else if rail(1, RailKind::Ground) || rail(0, RailKind::Supply) {
            0
        } else {
            Orient::drawn(pins).first
        };
        Orient {
            vertical: pins.iter().any(|p| p.rail.is_some()),
            first,
        }
    }
}
/// The symbol of a two-terminal passive; `orient` overrides the default (upright with a rail, supply up and
/// ground down; else lying, anode first).
pub fn two_terminal(
    instance: Path,
    label: String,
    fields: Vec<Field>,
    kind: PassiveKind,
    pins: Vec<PinIn>,
    orient: Option<Orient>,
    m: Metrics,
) -> Sym {
    let g = m.g;
    let Orient { vertical, first } = orient.unwrap_or_else(|| Orient::usual(&pins));
    let first = first.min(1);

    let anode = Orient::drawn(&pins).first;
    let span = span(kind) * g;
    let (lead, _) = body_span(kind, g);
    let ends: [(Xy, Xy, Side); 2] = if vertical {
        [
            ((0, 0), (0, -lead), Side::Top),
            ((0, -span), (0, -span + lead), Side::Bottom),
        ]
    } else {
        [
            ((0, 0), (lead, 0), Side::Left),
            ((span, 0), (span - lead, 0), Side::Right),
        ]
    };
    let reaches: Vec<i64> = pins.iter().map(|p| reach(p, true, m)).collect();
    // A rail name written upright over an end reaches half its width to either side of the axis.
    let beside = pins
        .iter()
        .filter(|p| self::rail(p.label))
        .map(|p| text_width(p.net.as_deref().unwrap_or(""), m.text()) / 2 + g / 4)
        .max()
        .unwrap_or(0);
    let (mut top, mut bottom) = (0, 0);
    let mut out = Vec::with_capacity(2);
    for (i, pin) in pins.into_iter().enumerate() {
        let (at, attach, side) = if i == first { ends[0] } else { ends[1] };
        match side {
            Side::Top => top = reaches[i],
            Side::Bottom => bottom = reaches[i],
            Side::Left | Side::Right => {}
        }
        out.push(SymPin {
            path: pin.path,
            name: pin.name,
            number: None,
            side,
            at,
            attach,
            upright: true,
            wide: true,
            bus: false,
            combed: false,
        });
    }
    let (text_w, text_h) = field_size(&fields, m);
    // Room for the labels at the ends and for the fields beside the body.
    let (min, max) = if vertical {
        (
            (-round_up(beside, g).max(g), -span - round_up(bottom, g).max(g)),
            (
                round_up(g + text_w + g / 2, g).max(round_up(beside, g)),
                round_up(top, g).max(g),
            ),
        )
    } else {
        (
            (
                round_down((span - text_w) / 2 - g / 2, g).min(0),
                -round_up(text_h + g, g).max(g),
            ),
            (
                round_up((span + text_w) / 2 + g / 2, g).max(span),
                round_up(text_h + g, g).max(g),
            ),
        )
    };
    Sym {
        instance,
        label,
        fields,
        kind: SymbolKind::Passive(kind),
        shape: Shape::Two {
            kind,
            vertical,
            anode_first: anode == first,
            compact: false,
        },
        art: None,
        pins: out,
        combs: Vec::new(),
        min,
        max,
    }
}

fn boxed(
    instance: Path,
    label: String,
    fields: Vec<Field>,
    kind: SymbolKind,
    pins: Vec<PinIn>,
    m: Metrics,
) -> Sym {
    let g = m.g;
    // One pin per grid square, so every square between symbols can carry a trace.
    let pitch = g;
    let mut sides: Vec<Option<Side>> = pins
        .iter()
        .map(|p| p.slot.map(|s| s.0).or(p.role.map(Side::of_role)))
        .collect();
    let count = |sides: &[Option<Side>], side: Side| sides.iter().filter(|s| **s == Some(side)).count();
    // Pins without a role split evenly between left and right, in path order, evening out the known ones.
    let unknown = sides.iter().filter(|s| s.is_none()).count();
    let (left, right) = (count(&sides, Side::Left), count(&sides, Side::Right));
    let to_left = ((unknown + right).saturating_sub(left)).div_ceil(2).min(unknown);
    let mut seen = 0;
    for side in &mut sides {
        if side.is_none() {
            *side = Some(if seen < to_left { Side::Left } else { Side::Right });
            seen += 1;
        }
    }
    let sides: Vec<Side> = sides.into_iter().map(|s| s.unwrap_or(Side::Left)).collect();
    let slot = |side: Side| match side {
        Side::Left => 0,
        Side::Right => 1,
        Side::Top => 2,
        Side::Bottom => 3,
    };
    // The place of each pin along its side: stated places first, then the others by group (in the order
    // groups first appear) and name, numbers by value.
    let group_rank: Vec<usize> = pins
        .iter()
        .map(|p| {
            p.group
                .as_ref()
                .and_then(|g| pins.iter().position(|q| q.group.as_ref() == Some(g)))
                .unwrap_or(usize::MAX)
        })
        .collect();
    let mut order: Vec<usize> = (0..pins.len()).collect();
    order.sort_by_cached_key(|&i| {
        (
            slot(sides[i]),
            pins[i].slot.and_then(|s| s.1).unwrap_or(u32::MAX),
            group_rank[i],
            natural(&pins[i].name),
            i,
        )
    });
    // Pins of a group of two or more on a side stand a square apart from the pins around them.
    let mut sizes: BTreeMap<(usize, &str), usize> = BTreeMap::new();
    for (i, pin) in pins.iter().enumerate() {
        if let Some(g) = &pin.group {
            *sizes.entry((slot(sides[i]), g.as_str())).or_insert(0) += 1;
        }
    }
    let big = |k: usize, i: usize| {
        let group = pins[i].group.as_ref();
        pins[i].bus.is_some() || group.is_some_and(|g| sizes.get(&(k, g.as_str())).is_some_and(|&n| n > 1))
    };
    let mut place = vec![0i64; pins.len()];
    let mut gap_before = vec![false; pins.len()];
    let mut count = [0i64; 4];
    let mut last: [Option<usize>; 4] = [None; 4];
    for &i in &order {
        let k = slot(sides[i]);
        if let Some(j) = last[k]
            && pins[j].group != pins[i].group
            && (big(k, j) || big(k, i))
        {
            count[k] += 1;
            gap_before[i] = true;
        }
        count[k] += 1;
        place[i] = count[k];
        // A bus takes a row for each member it gathers.
        let more = pins[i].bus.as_ref().map_or(0, |b| b.len().saturating_sub(1));
        count[k] += i64::try_from(more).unwrap_or(0);
        last[k] = Some(i);
    }
    // A rail name at a top or bottom pin is written horizontally where it does not reach its neighbours'
    // labels; two crowded ones both turn vertical.
    let half = |i: usize| {
        let p = &pins[i];
        if rail(p.label) {
            text_width(p.net.as_deref().unwrap_or(""), m.text()) / 2
        } else if p.label.is_some() {
            m.text() / 2
        } else {
            0
        }
    };
    let mut upright = vec![true; pins.len()];
    let mut wide = vec![true; pins.len()];
    for (a, b) in order.iter().zip(order.iter().skip(1)) {
        let (a, b) = (*a, *b);
        if sides[a] == sides[b] && (place[b] - place[a]) * pitch < 2 * g {
            wide[a] = false;
            wide[b] = false;
        }
        let vertical_side = matches!(sides[a], Side::Top | Side::Bottom);
        if !vertical_side || sides[a] != sides[b] {
            continue;
        }
        let gap = (place[b] - place[a]) * pitch;
        if gap < half(a) + half(b) + g / 2 {
            upright[a] = false;
            upright[b] = false;
        }
    }
    for (i, pin) in pins.iter().enumerate() {
        upright[i] = upright[i] && rail(pin.label);
    }
    let mut beyond = [0i64; 4];
    for (i, (pin, side)) in pins.iter().zip(&sides).enumerate() {
        let k = slot(*side);
        beyond[k] = beyond[k].max(reach(pin, upright[i], m));
    }
    // Just as large as the text needs.
    let mut widths: [Vec<i64>; 4] = Default::default();
    for &i in &order {
        if gap_before[i] {
            widths[slot(sides[i])].push(0);
        }
        match &pins[i].bus {
            Some(members) => {
                let names = members.iter().map(|x| text_width(&x.shown, m.text()));
                widths[slot(sides[i])].extend(names);
            }
            None => widths[slot(sides[i])].push(text_width(&pins[i].name, m.text())),
        }
    }
    let (w, h, start, fields_at) = fit_box(
        [&widths[0], &widths[1], &widths[2], &widths[3]],
        field_size(&fields, m),
        m,
    );
    let lead = m.pin_len();
    let mut out = Vec::with_capacity(pins.len());
    let flags = upright.into_iter().zip(wide);
    let mut combs = Vec::new();
    for (((pin, side), k), (upright, wide)) in pins.into_iter().zip(sides).zip(place).zip(flags) {
        // Where the lead at the place `k` ends, and where it meets the body.
        let ends = |k: i64| {
            let row = k * pitch;
            let col = start + (k - 1) * pitch;
            match side {
                Side::Left => ((-lead, -row), (-g / 2, -row)),
                Side::Right => ((w + lead, -row), (w + g / 2, -row)),
                Side::Top => ((col, lead), (col, g / 2)),
                Side::Bottom => ((col, -h - lead), (col, -h - g / 2)),
            }
        };
        let (mut at, mut attach) = ends(k);
        let bus = pin.bus.is_some();
        if let Some(members) = &pin.bus {
            let along = match side {
                Side::Left | Side::Right => (0, -1),
                Side::Top | Side::Bottom => (1, 0),
            };
            let tips: Vec<(Xy, Xy)> = (k..).take(members.len()).map(ends).collect();
            let port = pin.path.clone();
            let (comb, end) = Comb::gather(port, members, &tips, (side.outward(), along), m);
            (at, attach) = (end, comb.spine[1]);
            combs.push(comb);
        }
        out.push(SymPin {
            path: pin.path,
            name: pin.name,
            number: pin.number,
            side,
            at,
            attach,
            upright,
            wide,
            bus,
            combed: bus,
        });
    }
    let above = if count[2] > 0 {
        lead + round_up(beyond[2], g)
    } else {
        0
    };
    let below = if count[3] > 0 {
        lead + round_up(beyond[3], g)
    } else {
        0
    };
    let (mut min, mut max) = ((-lead, -h - below - g), (w + lead, above + g));
    for comb in &combs {
        let (lo, hi) = comb.area(m);
        min = (min.0.min(round_down(lo.0, g)), min.1.min(round_down(lo.1, g)));
        max = (max.0.max(round_up(hi.0, g)), max.1.max(round_up(hi.1, g)));
    }
    Sym {
        instance,
        label,
        fields,
        kind,
        shape: Shape::Box { w, h, fields_at },
        art: None,
        pins: out,
        combs,
        min,
        max,
    }
}

/// The smallest box its texts fit in without touching, by width plus height, then area: the names of
/// the left and right pins in rows reading inwards from the edges, those of the top and bottom pins in
/// columns reading inwards, and the fields where they keep clear of all of them, nearest the middle.
/// `names` are the widths of the names along each side in order (left, right, top, bottom), `fields`
/// the size of the field block. Returns the width and height (between the pins' grid lines, as in
/// [`boxed`]), the first column of the top and bottom pins and the center of the fields.
fn fit_box(names: [&[i64]; 4], fields: Xy, m: Metrics) -> (i64, i64, i64, Xy) {
    type Rect = (i64, i64, i64, i64);
    let g = m.g;
    let half = m.text() * 55 / 100;
    let pad = m.tenths(3);
    let count = |k: usize| i64::try_from(names[k].len()).unwrap_or(0);
    let (rows, cols) = (count(0).max(count(1)), count(2).max(count(3)));
    let width = |k: usize, i: usize| names[k].get(i).copied().unwrap_or(0);
    // Lower bounds: each row's two names side by side, every column clear of the corners, the fields.
    let row_w = (0..names[0].len().max(names[1].len()))
        .map(|i| width(0, i) + width(1, i) + pad)
        .max()
        .unwrap_or(0);
    let w0 = round_up(row_w.max(fields.0 + 2 * pad), g)
        .max((cols + 1) * g)
        .max(2 * g);
    let h0 = round_up(fields.1 + 2 * pad, g).max((rows + 1) * g);
    let clear =
        |a: &Rect, b: &Rect| a.2 + pad <= b.0 || b.2 + pad <= a.0 || a.3 + pad <= b.1 || b.3 + pad <= a.1;
    // The names of each side as rectangles, and the center of the fields where they fit, if they do.
    let fits = |w: i64, h: i64, start: i64| -> Option<Xy> {
        let mut rects: Vec<(usize, Rect)> = Vec::new();
        for (k, side) in names.iter().enumerate() {
            for (i, &tw) in side.iter().enumerate() {
                let at = i64::try_from(i).unwrap_or(0);
                let (row, col) = (-(at + 1) * g, start + at * g);
                let rect = match k {
                    0 => (0, row - half, tw, row + half),
                    1 => (w - tw, row - half, w, row + half),
                    2 => (col - half, -tw, col + half, 0),
                    _ => (col - half, -h, col + half, -h + tw),
                };
                if tw > 0 {
                    rects.push((k, rect));
                }
            }
        }
        // Names along one side never meet: they are a square apart.
        for (i, (ka, a)) in rects.iter().enumerate() {
            if rects[i + 1..].iter().any(|(kb, b)| ka != kb && !clear(a, b)) {
                return None;
            }
        }
        let center = (w / 2, -h / 2);
        if fields == (0, 0) {
            return Some(center);
        }
        let (hw, hh) = (fields.0 / 2, fields.1 / 2);
        let step = (g / 4).max(1);
        let mut best: Option<(i64, Xy)> = None;
        let mut x = hw;
        while x <= w - hw {
            let mut y = -h + hh;
            while y <= -hh {
                let spot = ((x - center.0).abs() + (y - center.1).abs(), (x, y));
                let rect = (x - hw, y - hh, x + hw, y + hh);
                if best.is_none_or(|b| spot < b) && rects.iter().all(|(_, r)| clear(&rect, r)) {
                    best = Some(spot);
                }
                y += step;
            }
            x += step;
        }
        best.map(|b| b.1)
    };
    for extra in 0..=64 {
        let mut best: Option<(i64, i64, i64, i64, Xy)> = None;
        for dw in 0..=extra {
            let (w, h) = (w0 + dw * g, h0 + (extra - dw) * g);
            // The top and bottom columns as near the middle as they fit, clear of the corners.
            let last = (w - cols * g).max(g);
            let middle = round_up((w - (cols - 1).max(0) * g) / 2, g).clamp(g, last);
            let mut starts: Vec<i64> = (0..=(last - g) / g).map(|k| g + k * g).collect();
            starts.sort_by_key(|s| ((s - middle).abs(), *s));
            let found = starts
                .into_iter()
                .find_map(|start| fits(w, h, start).map(|at| (start, at)));
            if let Some((start, at)) = found
                && best.is_none_or(|b| w * h < b.0)
            {
                best = Some((w * h, w, h, start, at));
            }
        }
        if let Some((_, w, h, start, at)) = best {
            return (w, h, start, at);
        }
    }
    (w0, h0, g, (w0 / 2, -h0 / 2))
}
/// Where a pin's lead ends: on the edge of the grid square of its connection point. The half square
/// beyond belongs to what connects there (a trace, a label), which may turn in it.
pub fn lead_end(pin: &SymPin, m: Metrics) -> Xy {
    pin_edge(pin.at, pin.side, m)
}

/// The edge of the grid square around the connection point `at` of a pin on `side`, towards its body.
pub fn pin_edge(at: Xy, side: Side, m: Metrics) -> Xy {
    let d = side.outward();
    add(at, scale(d, -m.g / 2))
}

/// The area a passive's body covers at full width, in its own frame.
pub fn passive_body(kind: PassiveKind, vertical: bool, m: Metrics) -> (Xy, Xy) {
    let (g, wide) = (m.g, m.g * 850 / 1000);
    let (u0, u1) = body_span(kind, g);
    if vertical {
        ((-wide, -u1), (wide, -u0))
    } else {
        ((u0, -wide), (u1, wide))
    }
}

/// The side `side` becomes after `quarter` quarter turns counterclockwise.
fn turned_side(side: Side, quarter: u8) -> Side {
    match turn(side.outward(), quarter) {
        (x, _) if x > 0 => Side::Right,
        (x, _) if x < 0 => Side::Left,
        (_, y) if y > 0 => Side::Top,
        _ => Side::Bottom,
    }
}

/// `sym` mirrored left to right about its origin when `mirror`, then turned as [`turned`].
pub fn posed(sym: &Sym, quarter: u8, mirror: bool) -> Sym {
    if !mirror {
        return turned(sym, quarter);
    }
    let mut out = sym.clone();
    for pin in &mut out.pins {
        pin.at = mirror_x(pin.at);
        pin.attach = mirror_x(pin.attach);
        pin.side = match pin.side {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
            other => other,
        };
    }
    out.min = (-sym.max.0, sym.min.1);
    out.max = (-sym.min.0, sym.max.1);
    turned(&out, quarter)
}
/// `sym` turned a quarter counterclockwise `quarter` times about its origin: pins, sides and box. The
/// shape stays as it was; drawing turns it with the painter's transform.
pub fn turned(sym: &Sym, quarter: u8) -> Sym {
    let mut out = sym.clone();
    for pin in &mut out.pins {
        pin.at = turn(pin.at, quarter);
        pin.attach = turn(pin.attach, quarter);
        pin.side = turned_side(pin.side, quarter);
    }
    let (a, b) = (turn(sym.min, quarter), turn(sym.max, quarter));
    out.min = (a.0.min(b.0), a.1.min(b.1));
    out.max = (a.0.max(b.0), a.1.max(b.1));
    out
}

/// Where the name and value of a drawn symbol go first, for `around`, the area it keeps wires out of on the sheet:
/// beside an upright one, above a lying one, with the edge of the area, where a wire would touch them. `None` for symbols that hold their fields inside.
pub fn fields_beside(sym: &Sym, around: (Xy, Xy), m: Metrics) -> Option<(Xy, Xy)> {
    if matches!(sym.shape, Shape::Box { .. } | Shape::Block { .. }) || sym.fields.is_empty() {
        return None;
    }
    let ((x0, y0), (x1, y1)) = around;
    let ((w, h), gap) = (field_size(&sym.fields, m), m.tenths(4));
    let (cx, cy) = ((x0 + x1) / 2, (y0 + y1) / 2);
    Some(if x1 - x0 >= y1 - y0 {
        ((cx - w / 2, y1 - 1), (cx + w / 2, y1 + gap + h))
    } else {
        ((x1 - 1, cy - h / 2), (x1 + gap + w, cy + h / 2))
    })
}
/// The area wires must not enter, in the symbol's own (unturned) frame: its body and leads, out to the
/// pins' connection points, which lie on its edge; then, each on its own, its combs.
pub fn keep_outs(sym: &Sym, m: Metrics) -> Vec<(Xy, Xy)> {
    let combs = sym.combs.iter().map(|comb| comb.area(m));
    std::iter::once(keep_out(sym, m)).chain(combs).collect()
}

/// The first of [`keep_outs`]: the body with the leads of the pins that are not in a comb.
pub fn keep_out(sym: &Sym, m: Metrics) -> (Xy, Xy) {
    let g = m.g;
    // An LED's light arrows reach 1.5 squares across its axis (to one side, which turns with it).
    let across = |kind: PassiveKind| {
        if kind == PassiveKind::Led {
            g + m.tenths(6)
        } else {
            g
        }
    };
    let (mut min, mut max) = match sym.shape {
        Shape::Box { w, h, .. } => ((-g, -h - g), (w + g, g)),
        Shape::Two {
            vertical: true, kind, ..
        } => ((-across(kind), -span(kind) * g), (across(kind), 0)),
        Shape::Two {
            vertical: false,
            kind,
            ..
        } => ((0, -across(kind)), (span(kind) * g, across(kind))),
        Shape::Glyph { glyph, .. } => glyph::body(glyph, m),
        Shape::Own { body } => body,
        Shape::Block { body: (a, b), .. } => (
            (round_down(a.0, g), round_down(a.1, g)),
            (round_up(b.0, g), round_up(b.1, g)),
        ),
        // The bump and its leads are covered by the pins.
        Shape::Tab { body: (a, b), .. } => (
            (a.0 - g / 2, round_down(a.1, g)),
            (round_up(b.0, g), round_up(b.1, g)),
        ),
    };
    for pin in sym.pins.iter().filter(|pin| !pin.combed) {
        min = (min.0.min(pin.at.0), min.1.min(pin.at.1));
        max = (max.0.max(pin.at.0), max.1.max(pin.at.1));
    }
    (min, max)
}
