//! What a realized sheet is made from (the options: what the schematic file states) and what it gives
//! back: the scene, pick targets and the placed structure behind it.

use std::collections::{BTreeMap, BTreeSet};

use crate::Path;
use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};

use crate::schematic::{LabelKind, PinRole, Side};

/// How to realize a sheet: the grid, and what the schematic file states. Everything not stated is
/// arranged, turned and routed automatically, so any mix of stated and automatic is valid.
#[derive(Clone, Debug)]
pub struct Options {
    /// Connection points, wires and symbol boxes lie on this grid; every other size scales with it.
    pub grid: Nm,
    /// Pin roles by pin path, overriding the name rules ([`role_from_name`](crate::schematic::role_from_name)), and by the
    /// name of a net `Supply` or `Return` where its meaning makes it a rail.
    pub roles: BTreeMap<Path, PinRole>,
    /// The font text is set in.
    pub font: String,
    /// Trace colors by net name, overriding the palette.
    pub net_colors: BTreeMap<String, Rgba>,
    /// Widths of the drawn lines by net name, instead of the common one.
    pub net_widths: BTreeMap<String, Nm>,
    /// The color and line width of single symbols, by instance path.
    pub symbol_styles: BTreeMap<Path, SymbolStyle>,
    /// Relations between symbols, in source order.
    pub relations: Vec<crate::SchRule>,
    /// How labels are drawn, by net path (every pin of the net) or pin path (that pin). `Supply` or
    /// `Ground` on a net makes it a rail; any other style on a rail makes it an ordinary net.
    pub labels: BTreeMap<Path, LabelKind>,
    /// Stated symbol positions by instance path.
    pub placements: BTreeMap<Path, Fixed>,
    /// Symbols that stay where an earlier arrangement has put them, by symbol path (`u1`, `u2.a` for one unit of
    /// several). A stated position wins.
    pub held: BTreeMap<Path, Held>,
    /// Stated wires.
    pub wires: Vec<FixedWire>,
    /// Stated pin sides and order on box symbols, by pin path (symbol editing); the rest is automatic. A
    /// block has all ports on one side, so only the order counts there.
    pub pins: BTreeMap<Path, PinSlot>,
    /// Extra lines shown with an instance or a net (specs, notes), by instance or net path.
    pub fields: BTreeMap<Path, Vec<String>>,
    /// The reference designators, by instance path.
    pub designators: crate::Designators,
    /// How net labels, rail names, port symbols and trace names are written.
    pub label_case: LabelCase,
    /// Parameters as text, by field path (`r1.value`), for the values symbols show
    /// (`zap_solvers::schematic::SHOWN_PARAMS`); formatting quantities needs units, which this crate does not know.
    pub params: BTreeMap<Path, String>,
    /// Differential pairs, as two net (or port) paths each. Where the two nets run side by side one
    /// square apart, undisturbed, they are drawn twisted.
    pub diff_pairs: Vec<(Path, Path)>,
    /// The symbol generators for the parts' `symbol` parameters.
    pub library: crate::schematic::Library,
    /// Symbols stated `near` a pin or an instance, by instance path; placed by it, clear of the rest.
    pub near: BTreeMap<Path, Near>,
    /// The pin each instance serves (its purpose: `for Decoupling(u1.vdd)`), by instance path: a part that
    /// touches only rails is hosted by the symbol of that pin.
    pub hosts: BTreeMap<Path, Path>,
    /// The pin or instance that relations of the board (`near`, `loop`) want each instance beside, by instance path. A part
    /// on rails alone is hosted there where it states no purpose. No input of a pinned arrangement: a board moves no
    /// symbol that has its place.
    pub beside: BTreeMap<Path, Path>,
    /// The blocks drawn open, with their own sheets inside, by instance path. They move no symbol for good: the
    /// arrangement is that of the blocks drawn closed, and the view makes room.
    pub expanded: BTreeSet<Path>,
    /// Light or dark, and the background: the whole sheet, backdrops included, is colored to match.
    pub theme: crate::schematic::Theme,
    /// The edge of the sheet its port tab stands at: `Right`, or `Left` for the sheet of a mirrored block,
    /// so the tab fits the block's edge. Any other side reads as `Right`.
    pub tab_side: Side,
    /// Where the port tab was before. It stays there as long as it has the room.
    pub tab_at: Option<Point2>,
}

impl Options {
    /// Whether a turn of the symbol is stated, which then holds alone: the arrangement turns nothing.
    pub fn is_turned(&self, symbol: &Path) -> bool {
        let placed = self.placements.get(symbol).map(|p| p.quarter_turns);
        placed
            .or_else(|| self.near.get(symbol).map(|n| n.quarter_turns))
            .flatten()
            .is_some()
    }
}
impl Default for Options {
    /// A 2.54 mm grid (100 mil, the usual pin pitch: one pin and one trace per square) and Google Sans.
    fn default() -> Options {
        Options {
            grid: Nm(2_540_000),
            roles: BTreeMap::new(),
            font: "Google Sans".to_owned(),
            net_colors: BTreeMap::new(),
            net_widths: BTreeMap::new(),
            symbol_styles: BTreeMap::new(),
            relations: Vec::new(),
            labels: BTreeMap::new(),
            placements: BTreeMap::new(),
            held: BTreeMap::new(),
            wires: Vec::new(),
            pins: BTreeMap::new(),
            fields: BTreeMap::new(),
            designators: crate::Designators::default(),
            label_case: LabelCase::AsWritten,
            params: BTreeMap::new(),
            diff_pairs: Vec::new(),
            library: crate::schematic::Library::standard(),
            near: BTreeMap::new(),
            hosts: BTreeMap::new(),
            beside: BTreeMap::new(),
            expanded: BTreeSet::new(),
            theme: crate::schematic::Theme::default(),
            tab_side: Side::Right,
            tab_at: None,
        }
    }
}

/// How the drawing of one symbol differs from the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SymbolStyle {
    pub color: Option<Rgba>,
    pub width: Option<Nm>,
}
/// A stated symbol position: the symbol's origin on the sheet (rounded to the grid), its mirror and its
/// rotation in quarter turns counterclockwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fixed {
    pub at: Point2,
    /// From the drawing as the library has it, a part with two pins lying with the first or the anode on the left.
    /// `None`: as the arrangement turns it.
    pub quarter_turns: Option<u8>,
    /// Mirrored left to right before it is turned.
    pub mirror: bool,
}

/// Where an earlier arrangement has put a symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Held {
    pub pose: Fixed,
    /// Which way a drawing of two pins was turned to fit what it connects: upright, and which of its pins comes first.
    /// A turn of `pose` comes on top.
    pub axis: Option<(bool, usize)>,
}
/// A symbol placed next to an anchor (`near(x, u1.vdd)`): a pin, or an instance for its whole symbol.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Near {
    pub anchor: Path,
    /// A stated turn; `None`: as the arrangement turns it.
    pub quarter_turns: Option<u8>,
    /// Mirrored left to right before it is turned.
    pub mirror: bool,
}
/// The case labels are written in: as the names are written by default (snake_case, as in code), or all
/// capitals, the convention of other tools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LabelCase {
    #[default]
    AsWritten,
    Upper,
}

impl LabelCase {
    pub fn apply(self, name: &str) -> String {
        match self {
            LabelCase::AsWritten => name.to_owned(),
            LabelCase::Upper => name.to_uppercase(),
        }
    }
}
/// A stated side of a box symbol for a pin and, optionally, its place along that side (1 is the first,
/// from the top or the left); pins without a stated place follow in path order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PinSlot {
    pub side: Side,
    pub order: Option<u32>,
}

/// A stated wire from one pin (or interface port, then a bus) to another through `via` (rounded to the grid); where two consecutive
/// points differ in both coordinates the leg goes horizontally first.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FixedWire {
    pub from: Path,
    pub to: Path,
    pub via: Vec<Point2>,
}
