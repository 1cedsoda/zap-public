use serde::{Deserialize, Serialize};
use std::fmt;

/// SI base or derived unit of a quantity. Values are stored in the base unit (volt, not millivolt).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Volt,
    Ampere,
    Ohm,
    Farad,
    Henry,
    Hertz,
    Watt,
    Celsius,
    Metre,
    Second,
    Decibel,
    Percent,
    One,
    Newton,
    NewtonMetre,
    NewtonPerMetre,
    Pascal,
    PascalSecond,
    Kilogram,
    KilogramPerMetre,
    KilogramPerCubicMetre,
    KilogramPerSecond,
    Joule,
    VoltAmpere,
    /// Charge; ampere-hours are stored in it.
    Coulomb,
    AmpereSquaredSecond,
    /// A difference of temperatures; a temperature is in degrees Celsius.
    Kelvin,
    KelvinPerWatt,
    PerKelvin,
    WattPerMetreKelvin,
    Lumen,
    LumenPerWatt,
    Candela,
    Lux,
    /// Plane angle.
    Degree,
    SquareMetre,
    CubicMetre,
    CubicMetrePerSecond,
    MetrePerSecond,
    MetrePerSecondSquared,
    Tesla,
    OhmMetre,
    OhmPerMetre,
    Bit,
    BitPerSecond,
}

impl Unit {
    pub fn symbol(self) -> &'static str {
        match self {
            Unit::Volt => "V",
            Unit::Ampere => "A",
            Unit::Ohm => "Ω",
            Unit::Farad => "F",
            Unit::Henry => "H",
            Unit::Hertz => "Hz",
            Unit::Watt => "W",
            Unit::Celsius => "°C",
            Unit::Metre => "m",
            Unit::Second => "s",
            Unit::Decibel => "dB",
            Unit::Percent => "%",
            Unit::One => "",
            Unit::Newton => "N",
            Unit::NewtonMetre => "N·m",
            Unit::NewtonPerMetre => "N/m",
            Unit::Pascal => "Pa",
            Unit::PascalSecond => "Pa·s",
            Unit::Kilogram => "kg",
            Unit::KilogramPerMetre => "kg/m",
            Unit::KilogramPerCubicMetre => "kg/m³",
            Unit::KilogramPerSecond => "kg/s",
            Unit::Joule => "J",
            Unit::VoltAmpere => "VA",
            Unit::Coulomb => "C",
            Unit::AmpereSquaredSecond => "A²s",
            Unit::Kelvin => "K",
            Unit::KelvinPerWatt => "K/W",
            Unit::PerKelvin => "1/K",
            Unit::WattPerMetreKelvin => "W/(m·K)",
            Unit::Lumen => "lm",
            Unit::LumenPerWatt => "lm/W",
            Unit::Candela => "cd",
            Unit::Lux => "lx",
            Unit::Degree => "°",
            Unit::SquareMetre => "m²",
            Unit::CubicMetre => "m³",
            Unit::CubicMetrePerSecond => "m³/s",
            Unit::MetrePerSecond => "m/s",
            Unit::MetrePerSecondSquared => "m/s²",
            Unit::Tesla => "T",
            Unit::OhmMetre => "Ω·m",
            Unit::OhmPerMetre => "Ω/m",
            Unit::Bit => "bit",
            Unit::BitPerSecond => "bit/s",
        }
    }

    /// Whether an SI prefix may stand before the symbol. `m kg` or `µ m²` would be read wrongly.
    pub fn takes_prefix(self) -> bool {
        !matches!(
            self,
            Unit::Celsius
                | Unit::Decibel
                | Unit::Percent
                | Unit::Kilogram
                | Unit::KilogramPerMetre
                | Unit::KilogramPerCubicMetre
                | Unit::KilogramPerSecond
                | Unit::AmpereSquaredSecond
                | Unit::Kelvin
                | Unit::KelvinPerWatt
                | Unit::PerKelvin
                | Unit::Degree
                | Unit::SquareMetre
                | Unit::CubicMetre
                | Unit::CubicMetrePerSecond
        )
    }
}

/// A claimed value. Quantities and ranges carry a unit; a `Set` is a value set in Zap's sense (any of
/// these), which is how a refinement is expressed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Value {
    Text {
        text: String,
    },
    Bool {
        value: bool,
    },
    Int {
        value: i64,
    },
    Quantity {
        value: f64,
        unit: Unit,
    },
    Range {
        min: Option<f64>,
        max: Option<f64>,
        unit: Unit,
    },
    Set {
        items: Vec<Value>,
    },
    Json {
        json: serde_json::Value,
    },
}

impl Value {
    pub fn text(s: impl Into<String>) -> Value {
        Value::Text { text: s.into() }
    }
    pub fn qty(value: f64, unit: Unit) -> Value {
        Value::Quantity { value, unit }
    }
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text { text } => Some(text),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Quantity { value, .. } => Some(*value),
            Value::Int { value } => Some(*value as f64),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int { value } => Some(*value),
            _ => None,
        }
    }
}

fn eng(v: f64) -> String {
    let a = v.abs();
    let (scale, prefix) = if a == 0.0 {
        (1.0, "")
    } else if a >= 1e9 {
        (1e9, "G")
    } else if a >= 1e6 {
        (1e6, "M")
    } else if a >= 1e3 {
        (1e3, "k")
    } else if a >= 1.0 {
        (1.0, "")
    } else if a >= 1e-3 {
        (1e-3, "m")
    } else if a >= 1e-6 {
        (1e-6, "µ")
    } else if a >= 1e-9 {
        (1e-9, "n")
    } else {
        (1e-12, "p")
    };
    let n = v / scale;
    let s = format!("{n:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s} {prefix}")
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Text { text } => f.write_str(text),
            Value::Bool { value } => write!(f, "{value}"),
            Value::Int { value } => write!(f, "{value}"),
            Value::Quantity { value, unit } if !unit.takes_prefix() => {
                write!(f, "{value} {}", unit.symbol())
            }
            Value::Quantity { value, unit } => write!(f, "{}{}", eng(*value), unit.symbol()),
            Value::Range { min, max, unit } => {
                let side = |v: &Option<f64>| match v {
                    Some(v) if !unit.takes_prefix() => format!("{v}"),
                    Some(v) => eng(*v).trim_end().to_owned(),
                    None => "…".to_owned(),
                };
                write!(f, "{} … {} {}", side(min), side(max), unit.symbol())
            }
            Value::Set { items } => {
                let parts: Vec<String> = items.iter().map(ToString::to_string).collect();
                write!(f, "{{{}}}", parts.join(", "))
            }
            Value::Json { json } => write!(f, "{json}"),
        }
    }
}
