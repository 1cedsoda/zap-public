//! The rules the automatic arrangement follows, as data, and the design behind them.
//!
//! # Design
//!
//! Hand-drawn schematics read left to right (signal flow), supply up and ground down, with each helper part
//! (pull-up, decoupling or load capacitor, clamp) next to the pin it serves. The arrangement follows the
//! classic pipeline of automatic schematic generators (partition, topological placement, geometric
//! placement, channel routing; ASG, SPAR) on the layered approach of Sugiyama as refined for diagrams with
//! ports (ELK Layered: port sides fixed, layer sweeps, orthogonal routing between layers). Every step is
//! integer and deterministic, and near linear in the sheet: anything pairwise is capped.
//!
//! Objectives, in priority: a readable picture (flow, rails, helpers by their pins, a compact sheet instead
//! of tall single columns), then short wires, few bends, few crossings, and few nets that fall back to
//! labels. In order:
//!
//! 1. *Turning* (`orient.rs`). Box symbols keep their sides (inputs left, outputs right, supply top, return
//!    bottom). Two-terminal passives turn freely ([`PASSIVES`]): with a rail they stand upright, supply up
//!    and ground down; between two pins on one side of one box they stand upright beside it (a crystal on
//!    `xin` and `xout`); otherwise they lie in the signal path, the end towards the driver first, the anode
//!    first when nothing decides.
//! 2. *Hosts* (`hosts.rs`, `cluster.rs`). A passive or a tag that touches only rails ([`Turning::hosted`]) stands
//!    below the part it serves and moves with it as one symbol. No wire says which part that is, so the design is
//!    asked: the purpose of the part, the `near` and `loop` relations of the board, its name (`c_mcu` by `mcu`),
//!    what a regulator needs at its input and output, the order of the statements, and only then the size of the
//!    boxes on its rail. Two upright parts in series between rails (a resistor and its LED) are stacked.
//! 3. *Partition and layers* (`place.rs`). Symbols joined by signal nets form a unit; rails do not join. Within a
//!    unit a breadth-first walk from its biggest box fixes each symbol's column from the sides of the pins it is
//!    wired through (a right pin wired to a left pin is one column to the right), so a helper lands in the column
//!    next to the pin it serves; a passive from one side of a box to the other lies above the box. Two barycenter
//!    sweeps order each column.
//! 4. *Heights* (`route.rs`). Each column is placed by isotonic regression (pool adjacent violators): every
//!    symbol wants the median height that lines its pins up with its neighbours', the column keeps its
//!    order and a free square between symbols, and conflicts settle at the weighted mean, so symbols move
//!    up as well as down. Three sweeps (from the left, the right, the left) let both neighbours pull.
//! 5. *Channels.* A net whose pins all leave into one gap between columns gets a vertical track there.
//!    Tracks are ordered to save crossings (the hyperedge ordering of Sander and of ELK's orthogonal
//!    router: crossings counted per pair, greedy cycle breaking, the longest path as the track) under the
//!    hard rule that two stubs at one height never overlap; nets whose spans do not meet share a track.
//!    Nets the channels cannot take (a top pin of a box, pins in two channels) are wired by the grid
//!    router (`maze.rs`, turns cost extra) in a window around their pins when the pins lie close together
//!    ([`FALLBACK_SPAN`]); the rest get labels.
//!    A unit with crossings is laid out again with one symbol at a time elsewhere in its column (`order.rs`), and the
//!    best of these stays: the sweeps of step 3 see neither heights nor tracks.
//! 6. *Packing* (`flow.rs`, `pack.rs`). Units are laid in columns or rows, whichever gives the smaller landscape sheet
//!    ([`ASPECT`]), in the order the supply flows: where it comes in, what makes other supplies of it, who uses them,
//!    and last the plugs that only pass them on.
//! 7. *Stated positions.* Everything stated is fixed; the automatic part goes on the side of the stated
//!    symbols (right, below, left, above) where the nets between them are shortest, at the median offset
//!    of their pins, and a grid router (`maze.rs`) wires those nets.
//! 8. *Ports.* The ports of the sheet's component stand on one tab at the edge of the sheet, beyond everything
//!    else, so that the tab fits the block's edge when the sheet is drawn inside its block. The grid router
//!    wires them last ([`TAB_AREA`]). A block has its ports on one side too: the right, or the left when more
//!    signals enter than leave it.

use zap_model::schematic::{PassiveKind, SymbolKind};

/// How the automatic arrangement may turn and place a kind of symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Turning {
    /// May lie horizontal or stand vertical, either end first.
    pub free: bool,
    /// Has an anode or positive end, which leads when nothing else decides the direction.
    pub polarized: bool,
    /// When it touches only rails, sits beside a symbol on its rarest rail instead of on its own.
    pub hosted: bool,
}

const TWO: Turning = Turning {
    free: true,
    polarized: false,
    hosted: true,
};

const POLARIZED: Turning = Turning {
    polarized: true,
    ..TWO
};

/// The rule for each two-terminal passive; one line per kind, so a new kind is one more line.
pub(crate) const PASSIVES: &[(PassiveKind, Turning)] = &[
    (PassiveKind::Resistor, TWO),
    (PassiveKind::Capacitor, TWO),
    (PassiveKind::PolarizedCapacitor, POLARIZED),
    (PassiveKind::Inductor, TWO),
    (PassiveKind::Ferrite, TWO),
    (PassiveKind::Diode, POLARIZED),
    (PassiveKind::Schottky, POLARIZED),
    (PassiveKind::Zener, POLARIZED),
    (PassiveKind::Tvs, POLARIZED),
    (PassiveKind::Led, POLARIZED),
    (PassiveKind::Crystal, TWO),
];

/// Boxes and blocks keep the sides of their pins and are never turned by the arrangement.
const BOX: Turning = Turning {
    free: false,
    polarized: false,
    hosted: false,
};

/// The tag of a net that leaves the page.
const PORT: Turning = Turning {
    free: false,
    polarized: false,
    hosted: true,
};

/// The rule for a symbol kind.
pub(crate) fn turning(kind: SymbolKind) -> Turning {
    match kind {
        SymbolKind::Passive(p) => PASSIVES.iter().find(|(k, _)| *k == p).map_or(TWO, |(_, t)| *t),
        SymbolKind::Part | SymbolKind::Block | SymbolKind::Glyph(_) => BOX,
        SymbolKind::Port => PORT,
    }
}

/// The target shape of the packed sheet, width to height.
pub(crate) const ASPECT: (i64, i64) = (3, 2);

/// Free grid squares between packed units.
pub(crate) const UNIT_GAP: i64 = 3;

/// Channels with more candidate nets than this keep first-fit track assignment: the crossing-aware order
/// compares every pair of nets in a channel.
pub(crate) const ORDER_CAP: usize = 40;

/// How many pins the search for a better order within the columns looks at for one unit (`order.rs`): a small unit is laid
/// out some hundred times, one of a thousand pins a few times.
pub(crate) const TRIES: usize = 24_000;
/// What a crossing and a net that falls back to labels are worth, in squares of wire. The label is the dearer one: a net
/// without a wire crosses nothing, and still nobody sees where it goes. Set by a sweep over the sheets of
/// `crates/app/zap/tests/sheets.rs`.
pub(crate) const CROSSING: i64 = 50;
pub(crate) const LABELLED: i64 = 90;
/// What a square of the height of a unit is worth, in squares of wire.
pub(crate) const HEIGHT: i64 = 2;
/// How many connections of one net a symbol looks at when it decides a height or a direction: big nets
/// would make that quadratic.
pub(crate) const LOOK: usize = 32;

/// A net the column router labels is wired by the grid router instead when it has at most this many pins
/// within a box of at most [`FALLBACK_SPAN`] squares (width plus height); farther apart, labels read better
/// than a long wire.
pub(crate) const FALLBACK_PINS: usize = 8;
pub(crate) const FALLBACK_SPAN: i64 = 80;
/// The column router keeps no room for the labels of a net it cannot wire when the net is small and its
/// pins lie within this many columns and squares of height: the grid router wires such a net, and the room
/// would only spread the sheet.
pub(crate) const NEAR_COLUMNS: usize = 4;
pub(crate) const NEAR_HEIGHT: i64 = 16;

/// At most this many such nets per sheet, so the work stays linear in the sheet.
pub(crate) const FALLBACK_NETS: usize = 48;

/// A symbol joins a bus by wires when one of its pins is at most this many squares (across plus up) from it; farther
/// away its pins get labels. The same length as [`FALLBACK_SPAN`] for the same reason: nobody follows a longer wire,
/// least of all one of many side by side.
pub(crate) const TAP_SPAN: i64 = FALLBACK_SPAN;
/// At most this many wires join one bus, those of the nearest symbols: each is searched for around all the others, and
/// more of them read as a band without a beginning.
pub(crate) const TAP_WAYS: usize = 48;

/// How often the nets of stated symbols and ports are routed in another order when some find no way.
pub(crate) const ROUNDS: usize = 6;

/// Up to this many circuits with ports of the sheet are stacked, each with a free way to the port tab on its
/// right; more are packed in rows like others.
pub(crate) const TAB_ROWS: usize = 4;
/// The grid router looks for ways to the port tab across the whole sheet, up to this many grid points; on a
/// bigger sheet the ports get labels.
pub(crate) const TAB_AREA: i64 = 250_000;

#[cfg(test)]
mod tests;
