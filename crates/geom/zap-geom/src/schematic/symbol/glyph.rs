//! Drawn symbols with fixed pin sides (transistors, op-amps, a crystal with its case): which pin of the
//! part is which terminal of the drawing, by name, and the drawing itself. Geometry is local, y up, in
//! tenths of a grid square; connection points lie on the grid.

use zap_model::Path;
use zap_model::schematic::{Glyph, Side, SymbolKind};

use super::{Field, PinIn, Shape, Sym, SymPin, reach};
use crate::schematic::{Metrics, Xy, round_up};

/// A terminal of a drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Terminal {
    Base,
    Collector,
    Emitter,
    Gate,
    Drain,
    Source,
    /// The body (bulk) of a MOSFET, drawn joined to its source.
    Bulk,
    Inverting,
    NonInverting,
    Out,
    PlusSupply,
    MinusSupply,
    CrystalA,
    CrystalB,
    Case,
}

/// The terminal a pin name (its last word, unit stripped) stands for in `glyph`.
fn terminal(glyph: Glyph, name: &str) -> Option<Terminal> {
    use Terminal as T;
    let n = name.to_ascii_lowercase();
    let n = n.as_str();
    match glyph {
        Glyph::Npn | Glyph::Pnp => match n {
            "b" | "base" => Some(T::Base),
            "c" | "collector" => Some(T::Collector),
            "e" | "emitter" => Some(T::Emitter),
            _ => None,
        },
        Glyph::Nmos | Glyph::Pmos => match n {
            "g" | "gate" => Some(T::Gate),
            "d" | "drain" => Some(T::Drain),
            "s" | "source" => Some(T::Source),
            "b" | "bulk" | "body" => Some(T::Bulk),
            _ => None,
        },
        Glyph::OpAmp => match n {
            "inn" | "in_n" | "inm" | "minus" | "neg" | "in-" | "inv" => Some(T::Inverting),
            "inp" | "in_p" | "plus" | "pos" | "in+" | "noninv" => Some(T::NonInverting),
            "out" | "output" | "o" => Some(T::Out),
            "vcc" | "vdd" | "vp" | "v_pos" | "vpos" | "v+" | "pwr" => Some(T::PlusSupply),
            "vee" | "vss" | "gnd" | "vn" | "v_neg" | "vneg" | "v-" => Some(T::MinusSupply),
            _ => None,
        },
        Glyph::CrystalCase => match n {
            "a" | "x1" | "xin" | "1" => Some(T::CrystalA),
            "b" | "x2" | "xout" | "2" => Some(T::CrystalB),
            "gnd" | "case" | "lid" => Some(T::Case),
            _ => None,
        },
    }
}

/// Where a terminal's connection point and the end of its lead on the body lie, in tenths, and its side.
fn place_of(t: Terminal) -> ((i64, i64), (i64, i64), Side) {
    use Terminal as T;
    match t {
        T::Base => ((0, 0), (12, 0), Side::Left),
        T::Collector => ((20, 20), (20, 10), Side::Top),
        T::Emitter => ((20, -20), (20, -10), Side::Bottom),
        T::Gate => ((0, 0), (10, 0), Side::Left),
        T::Drain => ((20, 20), (20, 6), Side::Top),
        T::Source => ((20, -20), (20, -6), Side::Bottom),
        // Joined to the source inside the drawing: a pin of its own only when the part has one.
        T::Bulk => ((30, 0), (20, 0), Side::Right),
        T::Inverting => ((0, 10), (10, 10), Side::Left),
        T::NonInverting => ((0, -10), (10, -10), Side::Left),
        T::Out => ((50, 0), (40, 0), Side::Right),
        T::PlusSupply => ((20, 30), (20, 13), Side::Top),
        T::MinusSupply => ((20, -30), (20, -13), Side::Bottom),
        T::CrystalA => ((0, 0), (10, 0), Side::Left),
        T::CrystalB => ((40, 0), (30, 0), Side::Right),
        T::Case => ((20, -20), (20, -10), Side::Bottom),
    }
}

/// The terminals a drawing cannot do without.
fn required(glyph: Glyph) -> &'static [Terminal] {
    use Terminal as T;
    match glyph {
        Glyph::Npn | Glyph::Pnp => &[T::Base, T::Collector, T::Emitter],
        Glyph::Nmos | Glyph::Pmos => &[T::Gate, T::Drain, T::Source],
        Glyph::OpAmp => &[T::Inverting, T::NonInverting, T::Out],
        Glyph::CrystalCase => &[T::CrystalA, T::CrystalB, T::Case],
    }
}

/// The width of a drawing in tenths, from its leftmost connection point.
fn width(glyph: Glyph) -> i64 {
    match glyph {
        Glyph::Npn | Glyph::Pnp | Glyph::Nmos | Glyph::Pmos => 30,
        Glyph::OpAmp => 50,
        Glyph::CrystalCase => 40,
    }
}

/// The terminal a pin name stands for: its last word (`a.inp` is `inp`), else that word without a
/// one-character unit suffix (`inp_a`).
fn terminal_of(glyph: Glyph, name: &str) -> Option<Terminal> {
    let last = name.rsplit('.').next().unwrap_or(name);
    terminal(glyph, last).or_else(|| {
        let (stem, unit) = last.rsplit_once('_')?;
        (unit.len() == 1 && !stem.is_empty())
            .then(|| terminal(glyph, stem))
            .flatten()
    })
}

/// The unit a pin of `glyph` belongs to: the first part of a dotted name (`a.inp`) or a one-character
/// suffix that is not part of a terminal's name (`inp_a`, `out_2`, but not `in_p`); `None` for a pin all
/// units share (a supply).
pub fn unit_of(glyph: Glyph, name: &str) -> Option<&str> {
    if let Some((first, _)) = name.split_once('.') {
        return Some(first);
    }
    if terminal(glyph, name).is_some() {
        return None;
    }
    match name.rsplit_once('_') {
        Some((stem, unit)) if unit.len() == 1 && terminal(glyph, stem).is_some() => Some(unit),
        _ => None,
    }
}

/// The symbol of `glyph` for `pins`, or `None` when a pin names no terminal of the drawing, two name the
/// same one, or one it needs is missing (the caller draws a box instead).
pub(super) fn build(
    instance: Path,
    label: String,
    fields: Vec<Field>,
    glyph: Glyph,
    pins: Vec<PinIn>,
    m: Metrics,
) -> Option<Sym> {
    let t = |k: i64| m.tenths(k);
    let g = m.g;
    let mut seen: Vec<Terminal> = Vec::with_capacity(pins.len());
    let mut out = Vec::with_capacity(pins.len());
    let (mut top, mut bottom) = (0i64, 0i64);
    for pin in pins {
        let term = terminal_of(glyph, &pin.name)?;
        if seen.contains(&term) {
            return None;
        }
        seen.push(term);
        let (at, attach, side) = place_of(term);
        let reach = reach(&pin, true, m);
        match side {
            Side::Top => top = top.max(reach),
            Side::Bottom => bottom = bottom.max(reach),
            Side::Left | Side::Right => {}
        }
        out.push(SymPin {
            path: pin.path,
            name: pin.name,
            number: None,
            side,
            at: (t(at.0), t(at.1)),
            attach: (t(attach.0), t(attach.1)),
            upright: true,
            bus: false,
            combed: false,
            wide: true,
        });
    }
    if required(glyph).iter().any(|r| !seen.contains(r)) {
        return None;
    }
    let high = out.iter().map(|p| p.at.1).max().unwrap_or(0).max(2 * g);
    let low = out.iter().map(|p| p.at.1).min().unwrap_or(0).min(-2 * g);
    let bulk = seen.contains(&Terminal::Bulk);
    Some(Sym {
        instance,
        label,
        fields,
        kind: SymbolKind::Glyph(glyph),
        shape: Shape::Glyph { glyph, bulk },
        art: None,
        pins: out,
        combs: Vec::new(),
        min: (0, low - round_up(bottom, g) - g),
        max: (round_up(t(width(glyph)), g), high + round_up(top, g) + g),
    })
}

/// The body a drawing covers, in its own frame, without its leads: what wires keep away from.
pub(super) fn body(glyph: Glyph, m: Metrics) -> (Xy, Xy) {
    let g = m.g;
    match glyph {
        Glyph::OpAmp => ((g, -2 * g), (4 * g, 2 * g)),
        Glyph::CrystalCase => ((g, -g), (3 * g, g)),
        _ => ((0, -2 * g), (3 * g, 2 * g)),
    }
}
