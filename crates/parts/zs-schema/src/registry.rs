use crate::{Basis, DEFAULT_TOLERANCE, Matching, Nesting, PropertyDef, Shape};
use zs_model::{Route, Unit};

pub const DEFAULT_ORDER: &[Route] = &[
    Route::Review,
    Route::Extract,
    Route::Import,
    Route::Grammar,
    Route::Derive,
];

/// A distributor names the package of the orderable it sells and a library the one it draws; an extractor
/// reading a datasheet that covers several packages can take a sibling's. So extraction ranks last and
/// decides only alone; a disagreement stays open for review.
const PACKAGE_ORDER: &[Route] = &[
    Route::Review,
    Route::Import,
    Route::Grammar,
    Route::Derive,
    Route::Extract,
];

const PIN_COUNT_ORDER: &[Route] = &[Route::Review, Route::Extract, Route::Import, Route::Derive];

const BASE: PropertyDef = PropertyDef {
    id: "",
    quantity: "",
    basis: None,
    shape: Shape::Text,
    unit: None,
    tolerance: DEFAULT_TOLERANCE,
    conditions: &[],
    order: DEFAULT_ORDER,
    newest_wins: false,
    matching: Matching::Value,
    floor: None,
    nesting: Nesting::Conflict,
};

impl PropertyDef {
    const fn needs(mut self, conditions: &'static [&'static str]) -> PropertyDef {
        self.conditions = conditions;
        self
    }
    const fn order(mut self, order: &'static [Route]) -> PropertyDef {
        self.order = order;
        self
    }
    const fn newest(mut self) -> PropertyDef {
        self.newest_wins = true;
        self
    }
    const fn matching(mut self, matching: Matching) -> PropertyDef {
        self.matching = matching;
        self
    }
    const fn floor(mut self, floor: f64) -> PropertyDef {
        self.floor = Some(floor);
        self
    }
    const fn graded(mut self) -> PropertyDef {
        self.nesting = Nesting::GradeOfFamily;
        self
    }
    const fn unit(mut self, unit: Unit) -> PropertyDef {
        self.unit = Some(unit);
        self
    }
}

macro_rules! basis {
    (abs_max) => {
        Basis::AbsMax
    };
    (recommended) => {
        Basis::Recommended
    };
    (guaranteed) => {
        Basis::Guaranteed
    };
    (typical) => {
        Basis::Typical
    };
    (nominal) => {
        Basis::Nominal
    };
}

macro_rules! electrical {
    ($quantity:ident . $basis:ident, $shape:ident, $unit:ident) => {
        PropertyDef {
            id: concat!(stringify!($quantity), ".", stringify!($basis)),
            quantity: stringify!($quantity),
            basis: Some(basis!($basis)),
            shape: Shape::$shape,
            unit: Some(Unit::$unit),
            ..BASE
        }
    };
}

const fn plain(id: &'static str, shape: Shape) -> PropertyDef {
    PropertyDef {
        id,
        quantity: id,
        shape,
        ..BASE
    }
}

const fn many(id: &'static str) -> PropertyDef {
    plain(id, Shape::Text).matching(Matching::Many)
}

pub static REGISTRY: &[PropertyDef] = &[
    // Supply and output.
    electrical!(supply_voltage.abs_max, UpperLimit, Volt),
    // A supply below ground is a split supply or a maximum rating, never this range.
    electrical!(supply_voltage.recommended, Range, Volt)
        .floor(0.0)
        .graded(),
    electrical!(output_voltage.nominal, Scalar, Volt),
    // What an adjustable part can be set to.
    electrical!(output_voltage.recommended, Range, Volt),
    electrical!(output_current.recommended, UpperLimit, Ampere),
    electrical!(dropout_voltage.typical, Scalar, Volt).needs(&["load_current"]),
    electrical!(charge_current.recommended, UpperLimit, Ampere),
    electrical!(switching_frequency.typical, Scalar, Hertz),
    electrical!(clock_frequency.recommended, UpperLimit, Hertz),
    // Temperatures, by where they are measured. A maximum rating may state both ends (`TJ, Tstg
    // -55 … 150 °C`) or only the upper one (`TJ 150 °C`), so all are ranges.
    electrical!(ambient_temperature.recommended, Range, Celsius).graded(),
    electrical!(ambient_temperature.abs_max, Range, Celsius),
    electrical!(case_temperature.recommended, Range, Celsius).graded(),
    electrical!(case_temperature.abs_max, Range, Celsius),
    electrical!(junction_temperature.recommended, Range, Celsius).graded(),
    electrical!(junction_temperature.abs_max, Range, Celsius),
    electrical!(storage_temperature.abs_max, Range, Celsius),
    electrical!(power_dissipation.abs_max, UpperLimit, Watt),
    // Passives, crystals, connectors.
    electrical!(resistance.nominal, Scalar, Ohm),
    electrical!(capacitance.nominal, Scalar, Farad),
    electrical!(inductance.nominal, Scalar, Henry),
    electrical!(tolerance.nominal, Range, Percent),
    electrical!(rated_voltage.nominal, Scalar, Volt),
    electrical!(rated_current.nominal, Scalar, Ampere),
    electrical!(working_voltage.recommended, UpperLimit, Volt),
    electrical!(dc_resistance.guaranteed, UpperLimit, Ohm),
    electrical!(frequency.nominal, Scalar, Hertz),
    electrical!(load_capacitance.nominal, Scalar, Farad),
    electrical!(equivalent_series_resistance.guaranteed, UpperLimit, Ohm),
    plain("temperature_coefficient", Shape::Text),
    // Diodes.
    electrical!(forward_voltage.typical, Scalar, Volt).needs(&["forward_current"]),
    electrical!(forward_voltage.guaranteed, UpperLimit, Volt).needs(&["forward_current"]),
    electrical!(forward_current.abs_max, UpperLimit, Ampere),
    electrical!(surge_current.abs_max, UpperLimit, Ampere),
    electrical!(reverse_voltage.abs_max, UpperLimit, Volt),
    electrical!(reverse_current.guaranteed, UpperLimit, Ampere).needs(&["reverse_voltage"]),
    electrical!(zener_voltage.nominal, Scalar, Volt),
    electrical!(zener_voltage.guaranteed, Range, Volt),
    electrical!(standoff_voltage.recommended, UpperLimit, Volt),
    electrical!(breakdown_voltage.guaranteed, LowerLimit, Volt),
    electrical!(clamping_voltage.guaranteed, UpperLimit, Volt).needs(&["pulse_current"]),
    electrical!(pulse_current.abs_max, UpperLimit, Ampere),
    electrical!(pulse_power.abs_max, UpperLimit, Watt),
    // Transistors.
    electrical!(collector_emitter_voltage.abs_max, UpperLimit, Volt),
    electrical!(emitter_base_voltage.abs_max, UpperLimit, Volt),
    electrical!(collector_current.abs_max, UpperLimit, Ampere),
    electrical!(drain_source_voltage.abs_max, UpperLimit, Volt),
    electrical!(drain_current.abs_max, UpperLimit, Ampere),
    electrical!(gate_source_voltage.abs_max, Range, Volt),
    electrical!(on_resistance.guaranteed, UpperLimit, Ohm).needs(&["gate_source_voltage"]),
    // What guideline 3 asks for passives, protection, optics, electromechanical and mechanical parts.
    electrical!(tolerance.guaranteed, Range, Percent),
    electrical!(resistance.guaranteed, Range, Ohm),
    electrical!(resistance_temperature_coefficient.guaranteed, Range, PerKelvin),
    electrical!(b_constant.nominal, Scalar, Kelvin),
    electrical!(varistor_voltage.nominal, Scalar, Volt),
    electrical!(pulse_energy.abs_max, UpperLimit, Joule),
    electrical!(leakage_current.guaranteed, UpperLimit, Ampere),
    electrical!(ripple_current.abs_max, UpperLimit, Ampere).needs(&["frequency"]),
    electrical!(dissipation_factor.guaranteed, UpperLimit, Percent).needs(&["frequency"]),
    electrical!(saturation_current.nominal, Scalar, Ampere),
    electrical!(self_resonant_frequency.guaranteed, LowerLimit, Hertz),
    electrical!(impedance.nominal, Scalar, Ohm).needs(&["frequency"]),
    electrical!(turns_ratio.nominal, Scalar, One),
    electrical!(leakage_inductance.guaranteed, UpperLimit, Henry),
    electrical!(insulation_voltage.guaranteed, LowerLimit, Volt),
    electrical!(insulation_resistance.guaranteed, LowerLimit, Ohm),
    electrical!(operating_frequency.nominal, Scalar, Hertz),
    electrical!(operating_frequency.recommended, Range, Hertz),
    electrical!(gain.typical, Scalar, Decibel).needs(&["frequency"]),
    electrical!(insertion_loss.guaranteed, UpperLimit, Decibel).needs(&["frequency"]),
    // Parts per million are stored as a ratio.
    electrical!(frequency_tolerance.guaranteed, Range, One),
    electrical!(frequency_stability.guaranteed, Range, One),
    electrical!(drive_level.abs_max, UpperLimit, Watt),
    electrical!(supply_current.guaranteed, UpperLimit, Ampere),
    electrical!(breaking_current.abs_max, UpperLimit, Ampere).needs(&["voltage"]),
    electrical!(melting_integral.typical, Scalar, AmpereSquaredSecond),
    electrical!(hold_current.nominal, Scalar, Ampere),
    electrical!(trip_current.nominal, Scalar, Ampere),
    electrical!(junction_capacitance.typical, Scalar, Farad).needs(&["reverse_voltage"]),
    electrical!(sparkover_voltage.nominal, Scalar, Volt),
    electrical!(zener_impedance.guaranteed, UpperLimit, Ohm).needs(&["zener_current"]),
    electrical!(gate_emitter_voltage.abs_max, Range, Volt),
    electrical!(saturation_voltage.guaranteed, UpperLimit, Volt).needs(&["collector_current"]),
    electrical!(off_state_voltage.abs_max, UpperLimit, Volt),
    electrical!(on_state_current.abs_max, UpperLimit, Ampere),
    electrical!(on_state_voltage.guaranteed, UpperLimit, Volt).needs(&["on_state_current"]),
    electrical!(gate_trigger_current.guaranteed, UpperLimit, Ampere),
    electrical!(gate_trigger_voltage.guaranteed, UpperLimit, Volt),
    electrical!(holding_current.guaranteed, UpperLimit, Ampere),
    electrical!(cutoff_voltage.guaranteed, Range, Volt).needs(&["drain_current"]),
    electrical!(zero_gate_drain_current.guaranteed, Range, Ampere).needs(&["drain_source_voltage"]),
    electrical!(luminous_intensity.guaranteed, LowerLimit, Candela).needs(&["forward_current"]),
    electrical!(luminous_intensity.typical, Scalar, Candela).needs(&["forward_current"]),
    electrical!(luminous_flux.guaranteed, LowerLimit, Lumen).needs(&["forward_current"]),
    electrical!(luminous_flux.typical, Scalar, Lumen).needs(&["forward_current"]),
    electrical!(wavelength.typical, Scalar, Metre),
    electrical!(viewing_angle.typical, Scalar, Degree),
    electrical!(current_transfer_ratio.guaranteed, Range, Percent).needs(&["forward_current"]),
    electrical!(dark_current.guaranteed, UpperLimit, Ampere).needs(&["reverse_voltage"]),
    electrical!(memory_size.nominal, Scalar, Bit),
    electrical!(write_endurance.guaranteed, LowerLimit, One),
    electrical!(data_retention.guaranteed, LowerLimit, Second),
    electrical!(rated_voltage.recommended, UpperLimit, Volt),
    electrical!(rated_current.recommended, UpperLimit, Ampere),
    electrical!(contact_resistance.guaranteed, UpperLimit, Ohm),
    electrical!(contact_current.nominal, Scalar, Ampere).needs(&["voltage"]),
    electrical!(contact_voltage.nominal, Scalar, Volt),
    electrical!(coil_voltage.nominal, Scalar, Volt),
    electrical!(coil_resistance.nominal, Scalar, Ohm),
    electrical!(coil_power.nominal, Scalar, Watt),
    electrical!(operate_voltage.guaranteed, UpperLimit, Volt),
    electrical!(release_voltage.guaranteed, LowerLimit, Volt),
    electrical!(switching_voltage.abs_max, UpperLimit, Volt),
    electrical!(switching_current.abs_max, UpperLimit, Ampere),
    electrical!(switching_power.abs_max, UpperLimit, VoltAmpere),
    electrical!(sound_pressure_level.guaranteed, LowerLimit, Decibel).needs(&["distance"]),
    electrical!(sensitivity.typical, Scalar, Decibel),
    electrical!(signal_to_noise_ratio.typical, Scalar, Decibel),
    electrical!(rated_torque.nominal, Scalar, NewtonMetre),
    electrical!(stall_torque.nominal, Scalar, NewtonMetre),
    electrical!(stall_current.nominal, Scalar, Ampere),
    // Turns per second.
    electrical!(no_load_speed.nominal, Scalar, Hertz),
    electrical!(no_load_current.nominal, Scalar, Ampere),
    electrical!(thermal_resistance.typical, Scalar, KelvinPerWatt),
    // What the part is.
    plain("mpn", Shape::Text).matching(Matching::Mpn),
    plain("manufacturer", Shape::Text).matching(Matching::Manufacturer),
    plain("category", Shape::Text),
    plain("description", Shape::Text).matching(Matching::Prose),
    plain("keywords", Shape::Text).matching(Matching::Prose),
    // Package: the canonical statement and a distributor's text for it.
    plain("package", Shape::Text)
        .matching(Matching::Package)
        .order(PACKAGE_ORDER),
    plain("package_text", Shape::Text).matching(Matching::Package),
    // The outline a library measured on its own pads, in canonical form.
    plain("outline", Shape::Text),
    plain("pitch", Shape::Scalar).unit(Unit::Metre),
    plain("pin_count", Shape::Int).order(PIN_COUNT_ORDER),
    plain("pad_count", Shape::Int),
    // What a library record says about itself.
    plain("names_part", Shape::Text),
    plain("value", Shape::Text),
    plain("reference", Shape::Text),
    plain("footprint", Shape::Text),
    plain("librepcb_device", Shape::Text),
    // Supply.
    plain("library", Shape::Text).newest(),
    plain("stock", Shape::Int).newest(),
    plain("moq", Shape::Int),
    plain("price_breaks", Shape::Json).newest(),
    // Documents and relations.
    many("datasheet_url"),
    // A pin table that is not sure enough to stand: rows, confidence, doubts. An accepted one becomes the
    // part's pin table.
    plain("pin_table.proposal", Shape::Json),
    // A number a document names, stated about the identity it would have; and why that became one.
    plain("mention", Shape::Json).matching(Matching::Many),
    plain("promotion", Shape::Json).newest(),
    many("rel.package"),
    many("rel.footprint"),
    many("locator.document"),
    many("locator.page_text"),
    many("locator.source_file"),
    many("locator.package"),
    many("locator.footprint"),
    many("locator.symbol"),
    many("locator.body"),
    many("locator.model3d"),
    many("locator.pin_map"),
    many("locator.pin_table"),
    many("locator.emission"),
    many("locator.report"),
];
