//! The puzzle pieces of the hierarchy. A block in its parent's sheet has all its ports on one *concave*
//! edge, which faces the parent. In the module's own sheet the same ports stand on the *convex* edge of
//! the port tab, the piece that plugs into the parent. Both edges are [`mating_edge`] of the same ports, so
//! a block drawn open ([`expanded`]) holds the tab of its sheet in its notch without a gap.
//!
//! In their own frames a block has its ports on the right and a tab on the left (the tab stands at the right
//! edge of its sheet); a mirrored frame turns both around.

use std::collections::BTreeMap;
use zap_model::Path;
use zap_model::schematic::{PinRole, RailKind, SymbolKind};

use super::{Comb, Field, Member, PinIn, Shape, Sym, SymPin, field_size, fit_box, line_pitch, natural, rail};
use crate::schematic::{Metrics, Xf, Xy, mirror_x, round_down, round_up, text_width};
use zap_model::schematic::Side;

/// The edge a block and its port tab share, from `top` to `bottom`: straight shoulders at `x`, and between
/// them, around the ports from height `first` down to `last`, a wall one square to the left. The outline of a
/// block is notched by it, the tab's stands out to it.
pub fn mating_edge(x: i64, (top, bottom): (i64, i64), (first, last): (i64, i64), g: i64) -> [Xy; 6] {
    let (wall, half) = (x - g, g / 2);
    [
        (x, top),
        (x, first + half + g),
        (wall, first + half),
        (wall, last - half),
        (x, last - half - g),
        (x, bottom),
    ]
}

/// The outline of a block or a port tab in its own frame; `None` for other shapes.
pub fn outline(shape: &Shape, m: Metrics) -> Option<Vec<Xy>> {
    let edge = |x: i64, (a, b): (Xy, Xy), rows: Option<(i64, i64)>| match rows {
        Some(rows) => mating_edge(x, (b.1, a.1), rows, m.g).to_vec(),
        None => vec![(x, b.1), (x, a.1)],
    };
    match *shape {
        Shape::Block { body, rows, .. } => {
            let mut points = edge(body.1.0, body, rows);
            points.extend([body.0, (body.0.0, body.1.1)]);
            Some(points)
        }
        Shape::Tab { body, rows } => {
            let mut points = edge(body.0.0, body, rows);
            points.extend([(body.1.0, body.0.1), body.1]);
            Some(points)
        }
        _ => None,
    }
}

/// What stands on the edge as one: a pin, or the members of an interface port that leaves as one bus.
struct Unit {
    /// Indices into the pins, in their order down the edge.
    pins: Vec<usize>,
    /// The port and its name when the unit is one, taken apart beside the block.
    port: Option<(Path, String)>,
    /// The row of its first pin.
    row: i64,
}

impl Unit {
    /// The row its lead leaves from: a bus that is taken apart leaves at its last member.
    fn lead(&self) -> i64 {
        self.row + i64::try_from(self.pins.len()).unwrap_or(1) - 1
    }
}

/// The ports down the edge from row 0, and the number of rows: stated places first, then supplies, signals and
/// returns, each by name. The members of an interface port stay together, a row apart from the rest.
fn units(pins: &[PinIn]) -> (Vec<Unit>, usize) {
    let rank = |pin: &PinIn| match (pin.rail, pin.role) {
        (Some(RailKind::Supply), _) | (None, Some(PinRole::Supply)) => 0,
        (Some(RailKind::Ground), _) | (None, Some(PinRole::Return)) => 2,
        _ => 1,
    };
    let order = |i: usize| {
        let pin = &pins[i];
        let place = pin.slot.and_then(|s| s.1).unwrap_or(u32::MAX);
        (place, rank(pin), natural(&pin.name), i)
    };
    let mut ports: BTreeMap<&Path, Vec<usize>> = BTreeMap::new();
    let mut units: Vec<Unit> = Vec::new();
    for (i, pin) in pins.iter().enumerate() {
        match &pin.member_of {
            Some((port, _)) => ports.entry(port).or_default().push(i),
            None => units.push(Unit {
                pins: vec![i],
                port: None,
                row: 0,
            }),
        }
    }
    for (_, mut members) in ports {
        members.sort_by_cached_key(|i| order(*i));
        let port = members.first().and_then(|i| pins[*i].member_of.clone());
        units.push(Unit {
            pins: members,
            port,
            row: 0,
        });
    }
    units.sort_by_cached_key(|unit| {
        let ranks = || unit.pins.iter().map(|i| rank(&pins[*i]));
        // A power port, supply and return, counts as a supply; one with a signal as a signal.
        let rank = ranks().find(|r| *r == 1).or(ranks().min());
        let (place, _, name, i) = unit.pins.first().map(|i| order(*i)).unwrap_or_default();
        let name = unit.port.as_ref().map_or(name, |p| natural(&p.1));
        (place, rank, name, i)
    });
    let mut next = 0;
    let mut apart = false;
    for (k, unit) in units.iter_mut().enumerate() {
        let port = unit.port.is_some();
        if k > 0 && (port || apart) {
            next += 1;
        }
        apart = port;
        unit.row = next;
        next = unit.lead() + 1;
    }
    (units, usize::try_from(next).unwrap_or(0))
}

/// The widths of the names down the edge, by row.
fn name_widths(pins: &[PinIn], units: &[Unit], rows: usize, m: Metrics) -> Vec<i64> {
    let mut widths = vec![0i64; rows];
    for unit in units {
        let name = match (&unit.port, unit.pins.first()) {
            (Some((_, name)), _) => name,
            (None, Some(i)) => &pins[*i].name,
            (None, None) => continue,
        };
        if let Some(width) = usize::try_from(unit.lead()).ok().and_then(|k| widths.get_mut(k)) {
            *width = text_width(name, m.text());
        }
    }
    widths
}

/// The ports `pins` on `side`, row 0 at height `first`, with the x of their connection points and of the edge they
/// stand on, and the combs that take their buses apart.
fn stand(
    pins: Vec<PinIn>,
    units: &[Unit],
    side: Side,
    (at, attach): (i64, i64),
    first: i64,
    m: Metrics,
) -> (Vec<SymPin>, Vec<Comb>) {
    let g = m.g;
    let mut place = vec![((0, 0), (0, 0)); pins.len()];
    let mut combs = Vec::new();
    for unit in units {
        let y = first - unit.lead() * g;
        let Some((port, name)) = &unit.port else {
            for &i in &unit.pins {
                place[i] = ((at, y), (attach, y));
            }
            continue;
        };
        let members: Vec<Member> = unit
            .pins
            .iter()
            .map(|&i| {
                let shown = pins[i].name.clone();
                let within = shown.strip_prefix(name.as_str()).unwrap_or(&shown);
                Member {
                    path: pins[i].path.clone(),
                    name: within.trim_start_matches('.').to_owned(),
                    shown,
                    number: None,
                }
            })
            .collect();
        let ends = ((attach, y), (at, y));
        let comb = Comb::split(port.clone(), &members, ends, (side.outward(), (0, -1)), m);
        for (&i, entry) in unit.pins.iter().zip(&comb.entries) {
            place[i] = (entry.tip, entry.bend);
        }
        combs.push(comb);
    }
    let alone = pins.len() == 1;
    let pins = pins
        .into_iter()
        .zip(place)
        .map(|(pin, (at, attach))| SymPin {
            upright: rail(pin.label),
            path: pin.path,
            name: pin.name,
            number: None,
            side,
            at,
            attach,
            wide: alone,
            bus: pin.bus.is_some(),
            combed: pin.member_of.is_some(),
        })
        .collect();
    (pins, combs)
}

/// The heights of `n` rows from `first` down, a square apart.
fn rows(n: usize, first: i64, g: i64) -> Option<(i64, i64)> {
    let n = i64::try_from(n).unwrap_or(0);
    (n > 0).then(|| (first, first - (n - 1) * g))
}

/// A block in its parent's sheet, its ports on the right.
pub(super) fn block(instance: Path, label: String, fields: Vec<Field>, pins: Vec<PinIn>, m: Metrics) -> Sym {
    let g = m.g;
    let (units, count) = units(&pins);
    let widths = name_widths(&pins, &units, count, m);
    // Free rows above and below the ports, for the shoulders of the edge.
    let fit = |above: usize, below: usize| {
        let names = [vec![0; above], widths.clone(), vec![0; below]].concat();
        fit_box([&[], &names, &[], &[]], field_size(&fields, m), m)
    };
    let shoulder = usize::from(!pins.is_empty());
    let (mut w, mut h, _, mut fields_at) = fit(shoulder, shoulder);
    let mut above = shoulder;
    // A body taller than its ports need has them in the middle.
    let needed = i64::try_from(count + 2 * shoulder + 1).unwrap_or(0) * g;
    let spare = usize::try_from((h - needed) / (2 * g)).unwrap_or(0);
    if spare > 0 && !pins.is_empty() {
        above += spare;
        (w, h, _, fields_at) = fit(above, above);
    }
    let first = -i64::try_from(above + 1).unwrap_or(1) * g;
    let rows = rows(count, first, g);
    // The names end half a square inside the wall, which the shoulders stand a square out from.
    let wall = w + g / 2;
    let right = if rows.is_some() { wall + g } else { wall };
    let lead = m.pin_len();
    let (pins, combs) = stand(pins, &units, Side::Right, (w + lead, wall), first, m);
    let reach = pins.iter().map(|pin| pin.at.0).max().unwrap_or(w + lead);
    Sym {
        instance,
        label,
        fields,
        kind: SymbolKind::Block,
        art: None,
        shape: Shape::Block {
            body: ((-g / 2, -h - g / 2), (right, g / 2)),
            rows,
            fields_at,
            open: false,
        },
        pins,
        combs,
        min: (-g, -h - g),
        max: (reach.max(w + lead), g),
    }
}

/// The port tab of the sheet of `sheet`: its ports on the left, towards the circuit, their names inside.
pub fn tab(sheet: Path, pins: Vec<PinIn>, m: Metrics) -> Sym {
    let g = m.g;
    let (units, count) = units(&pins);
    let widest = name_widths(&pins, &units, count, m)
        .into_iter()
        .max()
        .unwrap_or(0);
    let rows = rows(count, 0, g);
    let last = rows.map_or(0, |r| r.1);
    // Leads of one square as on a block; the names start half a square inside the wall.
    let wall = g + g / 2;
    let right = round_up(wall + g / 2 + widest + m.tenths(3), g).max(4 * g) + g / 2;
    let (pins, combs) = stand(pins, &units, Side::Left, (0, wall), 0, m);
    let reach = pins.iter().map(|pin| pin.at.0).min().unwrap_or(0);
    let body = ((wall + g, last - 2 * g - g / 2), (right, 2 * g + g / 2));
    Sym {
        instance: sheet,
        label: String::new(),
        fields: Vec::new(),
        kind: SymbolKind::Port,
        art: None,
        shape: Shape::Tab { body, rows },
        pins,
        combs,
        min: (reach.min(0), last - 3 * g),
        max: (right + g / 2, 3 * g),
    }
}

/// What a block drawn open holds, in the coordinates of its own sheet.
#[derive(Clone, Debug)]
pub struct Interior {
    /// The port tab of the sheet, and the frame it stands in.
    pub tab: Option<(Sym, Xf)>,
    /// The box around everything the sheet draws; the tab may be included.
    pub contents: (Xy, Xy),
}

/// The height of each port on a tab: of a pin, or of an interface port as a whole.
fn heights(tab: &Sym) -> BTreeMap<&Path, i64> {
    let whole = tab.pins.iter().filter(|pin| !pin.combed);
    let split = tab.combs.iter().map(|comb| (&comb.port, comb.spine[1].1));
    whole.map(|pin| (&pin.path, pin.at.1)).chain(split).collect()
}

/// A block drawn open: a box around the contents of `inside`, with the port tab of the sheet in its notch. The
/// `ports` the parent wires leave the flat side of the tab, outside of everything drawn, at the heights they have
/// inside. Where the parent takes a bus apart that the sheet leaves whole, what follows stands further down.
///
/// The symbol is in the coordinates of the sheet, mirrored left to right when the tab is, like any mirrored
/// block. The contents must end where the wall of the tab begins, as `zap_solvers::schematic` places it.
pub fn expanded(
    instance: Path,
    label: String,
    fields: Vec<Field>,
    ports: Vec<PinIn>,
    inside: &Interior,
    m: Metrics,
) -> Sym {
    let g = m.g;
    let mirror = inside.tab.as_ref().is_some_and(|(_, frame)| frame.mirror);
    let contents = inside.contents;
    let (lo, hi) = if mirror {
        ((-contents.1.0, contents.0.1), (-contents.0.0, contents.1.1))
    } else {
        contents
    };
    // Outlines lie half a square off the grid, at least one square around what is drawn.
    let below = |v: i64| round_down(v - g / 2, g) - g / 2;
    let above = |v: i64| round_up(v + g / 2, g) + g / 2;
    let heading = i64::try_from(fields.len()).unwrap_or(0) * line_pitch(m);
    let (mut bottom, mut top, mut right) = (below(lo.1), above(hi.1), above(hi.0));
    let (mut rows, mut reach) = (None, right);
    let (mut pins, mut combs) = (Vec::new(), Vec::new());
    if let Some((sym, frame)) = &inside.tab
        && let Shape::Tab { body, rows: own } = sym.shape
    {
        let (dx, dy) = if mirror { mirror_x(frame.off) } else { frame.off };
        rows = own.map(|(first, last)| (first + dy, last + dy));
        bottom = bottom.min(body.0.1 + dy);
        top = top.max(body.1.1 + dy);
        right = body.0.0 + dx;
        let face = body.1.0 + dx;
        reach = face + g + g / 2;

        let heights = heights(sym);
        let first = own.map_or(0, |(first, _)| first);
        let (mut units, _) = units(&ports);
        // The row of the tab each lead leaves at.
        let row = |unit: &Unit| {
            let pin = unit.pins.first().map(|i| &ports[*i].path);
            let port = unit.port.as_ref().map(|(port, _)| port).or(pin);
            let height = port.and_then(|port| heights.get(port));
            height.map_or(i64::MAX, |y| (first - y) / g)
        };
        units.sort_by_cached_key(|unit| row(unit));
        let mut free = i64::MIN;
        for unit in &mut units {
            let above = unit.lead() - unit.row;
            let lead = row(unit);
            let start = if lead == i64::MAX {
                free.max(0)
            } else {
                lead - above
            };
            unit.row = start.max(free);
            free = unit.lead() + 1;
        }
        let last = units.last().map_or(first, |unit| first - unit.lead() * g);
        bottom = bottom.min(below(last + dy));
        (pins, combs) = stand(ports, &units, Side::Right, (reach, face), first + dy, m);
        reach = pins.iter().map(|pin| pin.at.0).fold(reach, i64::max);
    }
    let top = above(top + heading);
    let left = below(lo.0);
    let shape = Shape::Block {
        body: ((left, bottom), (right, top)),
        rows,
        fields_at: ((left + right) / 2, top - g / 2 - heading / 2),
        open: true,
    };
    Sym {
        instance,
        label,
        fields,
        kind: SymbolKind::Block,
        art: None,
        shape,
        pins,
        combs,
        min: (left - g / 2, bottom - g / 2),
        max: (round_up(reach, g), top + g / 2),
    }
}

#[cfg(test)]
mod tests;
