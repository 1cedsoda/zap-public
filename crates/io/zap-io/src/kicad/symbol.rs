//! Library symbols (`lib_symbols` of a schematic, `.kicad_sym` libraries): their pins with number, name,
//! electrical type and where they sit, in the symbol's own frame (KiCad library coordinates, +y up).

use std::collections::BTreeMap;

use zap_base::num::{Angle, Nm};

use crate::kicad::sexpr::Sexpr;

#[cfg(test)]
mod tests;

/// A pin's electrical type as KiCad's ERC knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PinType {
    Input,
    Output,
    Bidirectional,
    TriState,
    Passive,
    Free,
    Unspecified,
    PowerIn,
    PowerOut,
    OpenCollector,
    OpenEmitter,
    NoConnect,
}

impl PinType {
    pub fn parse(word: &str) -> PinType {
        match word {
            "input" => PinType::Input,
            "output" => PinType::Output,
            "bidirectional" => PinType::Bidirectional,
            "tri_state" => PinType::TriState,
            "passive" => PinType::Passive,
            "free" => PinType::Free,
            "power_in" => PinType::PowerIn,
            "power_out" => PinType::PowerOut,
            "open_collector" => PinType::OpenCollector,
            "open_emitter" => PinType::OpenEmitter,
            "no_connect" => PinType::NoConnect,
            _ => PinType::Unspecified,
        }
    }
}

/// Which side of the body a pin leaves from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PinSide {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibPin {
    pub number: String,
    /// The name as written (`~` or empty for none, `~{RESET}` for an overbar).
    pub name: String,
    pub kind: PinType,
    /// The connection point (the pin's outer end), library frame (+y up).
    pub at: (Nm, Nm),
    /// The direction from the connection point into the body.
    pub angle: Angle,
    /// From the connection point to the body.
    pub length: Nm,
    /// `0`: common to every unit.
    pub unit: u32,
    /// The body style (`1` normal, `2` De Morgan); `0` common.
    pub style: u32,
    pub hidden: bool,
    /// How its line is drawn: `line`, `inverted`, `clock`, `inverted_clock`, ..
    pub shape: String,
}

impl LibPin {
    pub fn side(&self) -> PinSide {
        match self.angle.normalized().0 / 1_000_000 {
            45..135 => PinSide::Bottom,
            135..225 => PinSide::Right,
            225..315 => PinSide::Top,
            _ => PinSide::Left,
        }
    }
}

/// A library symbol, with the pins of its units flattened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibSymbol {
    /// `Library:Name` in a schematic, `Name` in a `.kicad_sym` file.
    pub id: String,
    /// A power symbol: it names a global net instead of being a part.
    pub power: bool,
    /// Pins of every unit and of body styles 0 and 1, in file order.
    pub pins: Vec<LibPin>,
    /// The `Description` property (`ki_description` before KiCad 8).
    pub description: String,
    /// The `Reference` property's prefix (`R`, `U`, `#PWR`).
    pub reference: String,
    pub value: String,
    pub footprint: String,
    /// The parent it `extends`, unresolved.
    pub extends: Option<String>,
}

impl LibSymbol {
    pub fn parse(node: &Sexpr) -> LibSymbol {
        let mut pins = Vec::new();
        for unit in node.children("symbol") {
            let (u, style) = unit_of(unit.arg(0).unwrap_or(""));
            if style > 1 {
                continue;
            }
            for pin in unit.children("pin") {
                if let Some(p) = parse_pin(pin, u, style) {
                    pins.push(p);
                }
            }
        }
        // Old flat libraries keep pins directly in the symbol.
        for pin in node.children("pin") {
            if let Some(p) = parse_pin(pin, 0, 0) {
                pins.push(p);
            }
        }
        let props: BTreeMap<&str, &str> = node
            .children("property")
            .filter_map(|p| Some((p.arg(0)?, p.arg(1)?)))
            .collect();
        let get = |k: &str| props.get(k).copied().unwrap_or("").to_owned();
        let description = if props.contains_key("Description") {
            get("Description")
        } else {
            get("ki_description")
        };
        LibSymbol {
            id: node.arg(0).unwrap_or("").to_owned(),
            power: node.flag("power"),
            pins,
            description,
            reference: get("Reference"),
            value: get("Value"),
            footprint: get("Footprint"),
            extends: node.value("extends").map(str::to_owned),
        }
    }

    /// The pins drawn with unit `unit` (its own and the common ones).
    pub fn unit_pins(&self, unit: u32) -> impl Iterator<Item = &LibPin> {
        self.pins.iter().filter(move |p| p.unit == 0 || p.unit == unit)
    }

    /// The number of units (at least 1).
    pub fn units(&self) -> u32 {
        self.pins.iter().map(|p| p.unit).max().unwrap_or(0).max(1)
    }

    /// One pin per number, the first in file order: the symbol's ports.
    pub fn distinct_pins(&self) -> Vec<&LibPin> {
        let mut seen = std::collections::BTreeSet::new();
        self.pins
            .iter()
            .filter(|p| seen.insert(p.number.clone()))
            .collect()
    }
}

/// `Name_U_S` (unit, body style) of a unit's sub-symbol.
fn unit_of(name: &str) -> (u32, u32) {
    let mut parts = name.rsplitn(3, '_');
    let style = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let unit = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (unit, style)
}

fn parse_pin(pin: &Sexpr, unit: u32, style: u32) -> Option<LibPin> {
    let at = pin.child("at")?;
    Some(LibPin {
        number: pin.value("number").unwrap_or("").to_owned(),
        name: pin.value("name").unwrap_or("").to_owned(),
        kind: PinType::parse(pin.arg(0).unwrap_or("")),
        at: (at.mm(0)?, at.mm(1)?),
        angle: at.angle(2).unwrap_or(Angle::ZERO),
        length: pin.child("length").and_then(|l| l.mm(0)).unwrap_or(Nm::ZERO),
        unit,
        style,
        hidden: pin.flag("hide"),
        shape: pin.arg(1).unwrap_or("line").to_owned(),
    })
}

/// The symbols of a `.kicad_sym` library, with `extends` resolved (a derived symbol takes its parent's
/// pins), by name.
pub fn library(root: &Sexpr) -> BTreeMap<String, LibSymbol> {
    let mut symbols: BTreeMap<String, LibSymbol> = root
        .children("symbol")
        .map(LibSymbol::parse)
        .map(|s| (s.id.clone(), s))
        .collect();
    let derived: Vec<(String, String)> = symbols
        .values()
        .filter_map(|s| Some((s.id.clone(), s.extends.clone()?)))
        .collect();
    for (name, parent) in derived {
        let Some(p) = symbols.get(&parent).cloned() else {
            continue;
        };
        if let Some(s) = symbols.get_mut(&name)
            && s.pins.is_empty()
        {
            s.pins = p.pins;
            s.power |= p.power;
        }
    }
    symbols
}
