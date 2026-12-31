//! What a parameter of a trait measures, free of what it is for: `voltage`, not `supply_voltage`. The registry packs
//! quantity, use and basis into one id (`supply_voltage.abs_max`); here only the physical kind is named, and the
//! place on the part, the basis and the position of a number are axes of their own (`docs/parts/21-taxonomy.typ`).

use std::collections::HashMap;
use std::sync::OnceLock;
use zs_model::Unit;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Number(Unit),
    /// A whole number of things.
    Count,
    /// A word from an open list: a colour, a shape.
    Word,
    /// A code with a meaning outside the part: `M3`, `X7R`, `IP67`, `8.8`.
    Designation,
    Flag,
    /// What a sensor measures decides the unit.
    Any,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quantity {
    pub id: &'static str,
    pub kind: Kind,
}

const fn n(id: &'static str, unit: Unit) -> Quantity {
    Quantity {
        id,
        kind: Kind::Number(unit),
    }
}

const fn w(id: &'static str, kind: Kind) -> Quantity {
    Quantity { id, kind }
}

pub static QUANTITIES: &[Quantity] = &[
    // Electrical.
    n("voltage", Unit::Volt),
    n("current", Unit::Ampere),
    n("resistance", Unit::Ohm),
    n("capacitance", Unit::Farad),
    n("inductance", Unit::Henry),
    n("frequency", Unit::Hertz),
    n("power", Unit::Watt),
    n("apparent_power", Unit::VoltAmpere),
    n("charge", Unit::Coulomb),
    n("melting_integral", Unit::AmpereSquaredSecond),
    n("level", Unit::Decibel),
    // Volts per second; no source states it in a unit of its own that would need one here.
    n("slew_rate", Unit::One),
    // Heat.
    n("temperature", Unit::Celsius),
    n("temperature_difference", Unit::Kelvin),
    n("temperature_coefficient", Unit::PerKelvin),
    n("thermal_resistance", Unit::KelvinPerWatt),
    n("thermal_conductivity", Unit::WattPerMetreKelvin),
    // Geometry and mechanics.
    n("length", Unit::Metre),
    n("area", Unit::SquareMetre),
    n("volume", Unit::CubicMetre),
    n("volume_flow", Unit::CubicMetrePerSecond),
    n("angle", Unit::Degree),
    n("mass", Unit::Kilogram),
    n("linear_mass", Unit::KilogramPerMetre),
    n("density", Unit::KilogramPerCubicMetre),
    n("force", Unit::Newton),
    n("torque", Unit::NewtonMetre),
    n("pressure", Unit::Pascal),
    n("spring_rate", Unit::NewtonPerMetre),
    n("speed", Unit::MetrePerSecond),
    n("rotational_speed", Unit::Hertz),
    // A hardness is a number on a scale, and the scale is part of the statement's conditions.
    n("hardness", Unit::One),
    // Light.
    n("luminous_flux", Unit::Lumen),
    n("luminous_intensity", Unit::Candela),
    n("illuminance", Unit::Lux),
    // The rest.
    n("time", Unit::Second),
    n("ratio", Unit::Percent),
    n("number", Unit::One),
    n("information", Unit::Bit),
    n("data_rate", Unit::BitPerSecond),
    w("count", Kind::Count),
    w("word", Kind::Word),
    w("material", Kind::Word),
    w("designation", Kind::Designation),
    w("flag", Kind::Flag),
    w("any", Kind::Any),
];

pub fn quantity(id: &str) -> Option<&'static Quantity> {
    static BY_ID: OnceLock<HashMap<&'static str, &'static Quantity>> = OnceLock::new();
    BY_ID
        .get_or_init(|| QUANTITIES.iter().map(|q| (q.id, q)).collect())
        .get(id)
        .copied()
}
