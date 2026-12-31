//! Ids of the first model (`vin_max`, `attr.vgs`) to the registry.

use crate::{Mapped, free, get, is_known, source};
use zs_model::{Claim, Condition, Route, Value};

/// The field an import id of the first model came from. Several fields shared an id; they map alike.
fn field_of(connection: &str, old: &str) -> Option<&'static str> {
    if connection == "librepcb" {
        return Some(match old {
            "vceo_max" => "V_CEO",
            "ic_max" => "I_C",
            _ => return None,
        });
    }
    Some(match old {
        "vin_max" => "Voltage - Supply",
        "vout" => "Output Voltage",
        "iout_max" => "Output Current",
        "dropout" => "Voltage Dropout",
        "temperature_range" => "Operating Temperature",
        "resistance" => "Resistance",
        "capacitance" => "Capacitance",
        "inductance" => "Inductance",
        "tolerance" => "Tolerance",
        "power_rating" => "Power Dissipation",
        "voltage_rating" => "Rated Voltage",
        "dielectric" => "Temperature Coefficient",
        "vf" => "Forward Voltage",
        "vr_max" => "Reverse Voltage",
        "vceo_max" => "Collector-Emitter Breakdown Voltage (Vceo)",
        "ic_max" => "Collector Current (Ic)",
        _ => return None,
    })
}

/// The property an id meant when an extractor, a reviewer or a rule wrote it.
fn property_of(old: &str, value: &Value) -> Option<&'static str> {
    let range = matches!(value, Value::Range { .. });
    Some(match old {
        "vin_max" if range => "supply_voltage.recommended",
        "vin_max" => "supply_voltage.abs_max",
        // A maximum rating read from a table without a title: no operating range starts a diode drop
        // below ground.
        "vin_range" if matches!(value, Value::Range { min: Some(x), .. } if (-1.0..0.0).contains(x)) => {
            "supply_voltage.abs_max"
        }
        "vin_range" => "supply_voltage.recommended",
        "vout" if range => "output_voltage.recommended",
        "vout" => "output_voltage.nominal",
        "iout_max" => "output_current.recommended",
        "dropout" => "dropout_voltage.typical",
        "temperature_range" => "ambient_temperature.recommended",
        "storage_temperature" => "storage_temperature.abs_max",
        "tj_max" => "junction_temperature.abs_max",
        "resistance" => "resistance.nominal",
        "capacitance" => "capacitance.nominal",
        "inductance" => "inductance.nominal",
        "tolerance" => "tolerance.nominal",
        "power_rating" => "power_dissipation.abs_max",
        "voltage_rating" => "rated_voltage.nominal",
        "dielectric" => "temperature_coefficient",
        "vf" => "forward_voltage.typical",
        "vr_max" => "reverse_voltage.abs_max",
        "vceo_max" => "collector_emitter_voltage.abs_max",
        "ic_max" => "collector_current.abs_max",
        _ => return None,
    })
}

fn migrate(
    connection: &str,
    route: Route,
    old: &str,
    value: &Value,
    conditions: &[Condition],
) -> Option<Mapped> {
    let conditions = conditions.to_vec();
    if is_known(old) {
        return Some(Mapped {
            property: old.to_owned(),
            value: value.clone(),
            conditions,
        });
    }
    if value.as_text().is_some_and(|t| t.trim().is_empty()) {
        return None;
    }
    let raw = old.strip_prefix("attr.");
    if route == Route::Import
        && let Some(s) = source(connection)
        && let Some(name) = raw.or_else(|| field_of(connection, old))
    {
        return s.map(name, value.clone(), conditions);
    }
    if route == Route::Extract && old == "temperature_range" {
        return None;
    }
    if let Some(d) = property_of(old, value).and_then(get)
        && let Some(value) = d.fit_upper_end(value)
    {
        return Some(Mapped {
            property: d.id.to_owned(),
            value,
            conditions: d.name_conditions(conditions),
        });
    }
    Some(Mapped {
        property: free(connection, raw.unwrap_or(old)),
        value: value.clone(),
        conditions,
    })
}

/// A property id and value of the first model under the registry. An id that is already registered stays;
/// what no definition fits becomes the connection's free attribute. `None` drops the claim: an empty text,
/// or an extracted `temperature_range`, which did not say whether it is the ambient's or the junction's
/// range nor on which basis; running the extraction again does.
///
/// Prefer [`migrate_claim`] where the whole claim is at hand: conditions decide too (`@(Tj)`), and they
/// are renamed (`current` to `load_current`).
pub fn migrate_property(
    connection: &str,
    route: Route,
    old_id: &str,
    value: &Value,
) -> Option<(String, Value)> {
    migrate(connection, route, old_id, value, &[]).map(|m| (m.property, m.value))
}

/// A claim of the first model under the registry; `None` as for [`migrate_property`].
pub fn migrate_claim(claim: &Claim) -> Option<Claim> {
    let m = migrate(
        &claim.source.connection,
        claim.route,
        &claim.property,
        &claim.value,
        &claim.conditions,
    )?;
    Some(Claim {
        property: m.property,
        value: m.value,
        conditions: m.conditions,
        ..claim.clone()
    })
}
