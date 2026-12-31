//! What a schematic sheet is made from, before anything is laid out: the kinds of pins, sides, rails,
//! symbols and labels with the name rules that stand in for missing data ([`classify`]), the choice of
//! symbol a part states ([`Library`]), and the options a schematic file and the design's meanings give a
//! sheet ([`stated_options`], [`Options`], [`Theme`]). Laying a sheet out and drawing it are separate
//! steps above this crate (`zap_solvers::schematic`, `zap_scene::schematic`).

pub mod classify;
mod kind;
mod library;
mod options;
mod stated;
mod theme;

pub use classify::{PassiveKind, PinRole, RailKind, Side, passive_kind, rail_from_name, role_from_name};
pub use kind::{LabelKind, SymbolKind};
pub use library::{BoxLayout, Glyph, Library, Params, STD_SYMBOL, STD_VARIANTS, SymbolFn, SymbolSpec};
pub use options::{Fixed, FixedWire, Held, LabelCase, Near, Options, PinSlot, SymbolStyle};
pub use stated::{roles_from_meanings, stated_options};
pub use theme::{LIGHT_BACKGROUND, Mode, Theme};

/// The diagnostic codes of symbols. Renaming one is a breaking change.
pub mod codes {
    use zap_base::diag::Code;

    /// A `symbol` variant without a registered generator.
    pub const UNKNOWN: Code = Code("symbol.unknown");
    /// A `symbol` value a generator does not accept.
    pub const INVALID: Code = Code("symbol.invalid");
}
