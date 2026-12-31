//! Symbols as components: a part says which symbol it is drawn with by a parameter `symbol` whose value is
//! a variant of an enum (`std::symbol::Symbol`, `docs/03-language.typ`, "A fragment has facets"), the way it
//! says which footprint it has with `package`. A generator turns the variant's plain data into a
//! [`SymbolSpec`]; generators are registered by the enum and variant they realize, so a project or a vendor
//! library adds its own enum the same way the standard library registers `Symbol`.
//!
//! What is drawn comes from the `symbol` module of the part; the kind chosen here says how the arrangement treats it
//! and, for a box, which pin goes on which side in which group (`Box { left: "usb.p usb.n | run", .. }`).

use std::collections::BTreeMap;

use crate::Value;
use zap_base::diag::{Diagnostic, Span};

use crate::schematic::{PassiveKind, codes};

/// A drawn symbol other than a two-terminal passive or a box, with fixed pin sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Glyph {
    /// Base left, collector up, emitter down.
    Npn,
    Pnp,
    /// Gate left, drain up, source down.
    Nmos,
    Pmos,
    /// Inverting and non-inverting inputs left, output right, supplies up and down (first unit only).
    OpAmp,
    /// A crystal with its case: `a` left, `b` right, the case (`gnd`) down.
    CrystalCase,
}

/// The pins of a box symbol by side, each side a list of groups of pin names relative to the instance
/// (`usb.p`, `gpio4`), top to bottom or left to right. Groups are set a square apart. Pins it does not
/// name are placed by their roles, after the named ones.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct BoxLayout {
    pub left: Vec<Vec<String>>,
    pub right: Vec<Vec<String>>,
    pub top: Vec<Vec<String>>,
    pub bottom: Vec<Vec<String>>,
}

impl BoxLayout {
    /// Parses one side: groups separated by `|`, names by spaces or commas
    /// (`"usb.p usb.n | run swclk swdio"`).
    pub fn side(text: &str) -> Vec<Vec<String>> {
        text.split('|')
            .map(|group| {
                group
                    .split(|c: char| c.is_whitespace() || c == ',')
                    .filter(|w| !w.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .filter(|g| !g.is_empty())
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        [&self.left, &self.right, &self.top, &self.bottom]
            .iter()
            .all(|s| s.is_empty())
    }
}

/// What a generator decides about a symbol; the sheet builds the geometry from it and the pins.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SymbolSpec {
    /// Chosen by the name rules and the pins, as for a part without a `symbol` parameter.
    Auto,
    /// A two-terminal passive drawn in its own small shape.
    Passive(PassiveKind),
    /// A drawn symbol; `units` of them for a part with several (a dual op-amp: 2), the pins split among
    /// them by name (`a.inp`, `inp_b`).
    Glyph { glyph: Glyph, units: u32 },
    /// A connector: a narrow box, its pins numbered in order on one side (two rows: both sides).
    Connector,
    /// A box with its pins grouped as stated.
    Box(BoxLayout),
}

/// The data of a variant, as a generator sees it.
#[derive(Clone, Copy, Debug)]
pub struct Params<'a> {
    pub variant: &'a str,
    pub fields: &'a BTreeMap<String, Value>,
}

impl Params<'_> {
    /// A `String` field; `""` when absent.
    pub fn text(&self, name: &str) -> Result<&str, Diagnostic> {
        match self.fields.get(name) {
            None => Ok(""),
            Some(Value::Str(s)) => Ok(s),
            Some(other) => Err(invalid(format!(
                "`{}.{name}` must be a String, not `{other}`",
                self.variant
            ))),
        }
    }

    /// A positive `Int` field, `default` when absent.
    pub fn count(&self, name: &str, default: u32) -> Result<u32, Diagnostic> {
        match self.fields.get(name) {
            None => Ok(default),
            Some(Value::Int(n)) => u32::try_from(*n)
                .ok()
                .filter(|n| (1..=26).contains(n))
                .ok_or_else(|| invalid(format!("`{}.{name}` must be 1 to 26, not {n}", self.variant))),
            Some(other) => Err(invalid(format!(
                "`{}.{name}` must be an Int, not `{other}`",
                self.variant
            ))),
        }
    }
}

fn invalid(message: String) -> Diagnostic {
    Diagnostic::error(codes::INVALID, Span::DETACHED, message)
}

/// A symbol generator: the variant's data in plain form.
pub type SymbolFn = fn(&Params<'_>) -> Result<SymbolSpec, Diagnostic>;

/// Generators by `(enum, variant)`.
#[derive(Clone, Debug, Default)]
pub struct Library {
    generators: BTreeMap<(String, String), SymbolFn>,
}

/// The enum of the standard symbols.
pub const STD_SYMBOL: &str = "Symbol";

/// The variants of `std::symbol::Symbol` and what each draws.
pub const STD_VARIANTS: [&str; 22] = [
    "Auto",
    "Resistor",
    "Capacitor",
    "PolarizedCapacitor",
    "Inductor",
    "Ferrite",
    "Diode",
    "Schottky",
    "Zener",
    "Tvs",
    "Led",
    "Crystal",
    "CrystalCase",
    "Npn",
    "Pnp",
    "Nmos",
    "Pmos",
    "OpAmp",
    "Connector",
    "Box",
    "Ground",
    "Supply",
];

fn std_symbol(params: &Params<'_>) -> Result<SymbolSpec, Diagnostic> {
    let passive = |kind| Ok(SymbolSpec::Passive(kind));
    let glyph = |glyph| Ok(SymbolSpec::Glyph { glyph, units: 1 });
    match params.variant {
        "Auto" => Ok(SymbolSpec::Auto),
        "Resistor" => passive(PassiveKind::Resistor),
        "Capacitor" => passive(PassiveKind::Capacitor),
        "PolarizedCapacitor" => passive(PassiveKind::PolarizedCapacitor),
        "Inductor" => passive(PassiveKind::Inductor),
        "Ferrite" => passive(PassiveKind::Ferrite),
        "Diode" => passive(PassiveKind::Diode),
        "Schottky" => passive(PassiveKind::Schottky),
        "Zener" => passive(PassiveKind::Zener),
        "Tvs" => passive(PassiveKind::Tvs),
        "Led" => passive(PassiveKind::Led),
        "Crystal" => passive(PassiveKind::Crystal),
        "CrystalCase" => glyph(Glyph::CrystalCase),
        "Npn" => glyph(Glyph::Npn),
        "Pnp" => glyph(Glyph::Pnp),
        "Nmos" => glyph(Glyph::Nmos),
        "Pmos" => glyph(Glyph::Pmos),
        "OpAmp" => Ok(SymbolSpec::Glyph {
            glyph: Glyph::OpAmp,
            units: params.count("units", 1)?,
        }),
        "Connector" => Ok(SymbolSpec::Connector),
        "Box" => Ok(SymbolSpec::Box(BoxLayout {
            left: BoxLayout::side(params.text("left")?),
            right: BoxLayout::side(params.text("right")?),
            top: BoxLayout::side(params.text("top")?),
            bottom: BoxLayout::side(params.text("bottom")?),
        })),
        // A part standing for a rail (a ground or supply flag as a component) is drawn by its net: the
        // pin gets the rail symbol, the part no body.
        "Ground" | "Supply" => Ok(SymbolSpec::Auto),
        other => Err(invalid(format!("`Symbol::{other}` has no generator"))),
    }
}

impl Library {
    /// No generators.
    pub fn new() -> Library {
        Library::default()
    }

    /// The generators of `std::symbol::Symbol`.
    pub fn standard() -> Library {
        let mut library = Library::new();
        for variant in STD_VARIANTS {
            library.register(STD_SYMBOL, variant, std_symbol);
        }
        library
    }

    /// Registers `generator` for `ty::variant` (the enum's own name, without its module), returning the one
    /// it replaces.
    pub fn register(&mut self, ty: &str, variant: &str, generator: SymbolFn) -> Option<SymbolFn> {
        self.generators
            .insert((ty.to_owned(), variant.to_owned()), generator)
    }

    /// The symbol of a `symbol` value: a `symbol.unknown` diagnostic for a variant without a generator, a
    /// `symbol.invalid` one for anything else it cannot use. Diagnostics are detached; the caller adds the
    /// instance.
    pub fn generate(&self, value: &Value) -> Result<SymbolSpec, Diagnostic> {
        let Value::Variant { ty, variant, fields } = value else {
            return Err(invalid(format!("a symbol is an enum variant, not `{value}`")));
        };
        let variant = variant.as_str();
        let ty = ty.rsplit("::").next().unwrap_or(ty);
        let Some(generator) = self.generators.get(&(ty.to_owned(), variant.to_owned())) else {
            return Err(Diagnostic::error(
                codes::UNKNOWN,
                Span::DETACHED,
                format!("no symbol generator for `{ty}::{variant}`"),
            )
            .with_hint("register one in the symbol library, or use a symbol of `std::symbol`"));
        };
        generator(&Params { variant, fields })
    }
}

#[cfg(test)]
mod tests;
