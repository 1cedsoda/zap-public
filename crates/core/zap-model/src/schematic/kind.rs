//! What a symbol or a label on a sheet is, apart from how it is drawn.

use crate::schematic::{Glyph, PassiveKind};

/// What kind of symbol was generated for an instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SymbolKind {
    /// A part drawn as a box, or by a `symbol` module of the design.
    Part,
    /// A hierarchical block, drawn as a puzzle piece; its own sheet is realized separately.
    Block,
    /// A two-terminal passive with its own small symbol.
    Passive(PassiveKind),
    /// A drawn symbol with fixed pin sides (a transistor, an op-amp unit).
    Glyph(Glyph),
    /// Where nets continue outside the sheet: the port tab.
    Port,
}

/// How a net label at a pin is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LabelKind {
    /// A flag that names the net on a short trace; pins with the same name are connected.
    Net,
    /// A label shaped as an arrow into the pin: the signal comes from elsewhere.
    Input,
    /// An arrow away from the pin: the signal goes elsewhere.
    Output,
    /// Pointed at both ends.
    Bidirectional,
    /// A cross at the pin: deliberately left open.
    NoConnect,
    /// A supply symbol.
    Supply,
    /// A ground symbol.
    Ground,
}
