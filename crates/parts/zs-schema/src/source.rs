//! The declared table of each source: field to property, or to the source's free attribute.

use crate::{PropertyDef, free, get};
use std::collections::HashMap;
use std::sync::OnceLock;
use zs_model::{Condition, Value};

/// Where a source's field goes. A value that does not fit the property (another unit, a list in a text)
/// stays a free attribute, so nothing a source states is lost or bent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Is(&'static str),
    /// A range property for which the source's single number is the upper end.
    UpTo(&'static str),
    /// Two properties, told apart by the value: a single number or a range.
    ByForm {
        single: &'static str,
        range: &'static str,
    },
    /// An operating temperature whose condition says where it is measured (`@(Ta)`, `@(Tj)`); ambient
    /// when it does not say.
    OperatingTemperature,
    /// The source's own attribute.
    Free,
    /// Not a statement about the part.
    Ignored,
}

#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub name: &'static str,
    pub to: To,
}

pub struct Source {
    pub connection: &'static str,
    tables: &'static [&'static [Field]],
    index: OnceLock<HashMap<String, &'static Field>>,
}

/// A source's field as a claim states it.
#[derive(Clone, Debug, PartialEq)]
pub struct Mapped {
    pub property: String,
    pub value: Value,
    pub conditions: Vec<Condition>,
}

/// A field name as compared and as it stands in a free attribute's id: sources write one field in several
/// ways (`VCE Saturation(VCE(sat))`, `Vce Saturation (Vce(sat))`).
pub fn slug(name: &str) -> String {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join("_")
}

impl Source {
    const fn new(connection: &'static str, tables: &'static [&'static [Field]]) -> Source {
        Source {
            connection,
            tables,
            index: OnceLock::new(),
        }
    }

    pub fn fields(&self) -> impl Iterator<Item = &'static Field> {
        self.tables.iter().flat_map(|t| t.iter())
    }

    /// The declaration of a field, `None` if the table does not name it.
    pub fn field(&self, name: &str) -> Option<&'static Field> {
        self.index
            .get_or_init(|| self.fields().map(|f| (slug(f.name), f)).collect())
            .get(&slug(name))
            .copied()
    }

    /// A field's value as a claim, `None` if there is nothing to claim. An undeclared field becomes a free
    /// attribute; the fixture tests make sure that none stays undeclared.
    pub fn map(&self, name: &str, value: Value, conditions: Vec<Condition>) -> Option<Mapped> {
        if value.as_text().is_some_and(|t| t.trim().is_empty()) {
            return None;
        }
        let def = |id: &str| get(id).expect("tables name registered properties");
        let to = self.field(name).map_or(To::Free, |f| f.to);
        let fitted: Option<(&PropertyDef, Value, Vec<Condition>)> = match to {
            To::Ignored => return None,
            To::Free => None,
            To::Is(id) => def(id).fit(&value).map(|v| (def(id), v, conditions.clone())),
            To::UpTo(id) => def(id)
                .fit_upper_end(&value)
                .map(|v| (def(id), v, conditions.clone())),
            To::ByForm { single, range } => {
                let d = def(if matches!(value, Value::Range { .. }) {
                    range
                } else {
                    single
                });
                d.fit(&value).map(|v| (d, v, conditions.clone()))
            }
            To::OperatingTemperature => {
                let at = |c: &Condition, what: &str| {
                    c.name == "at"
                        && c.value
                            .as_text()
                            .is_some_and(|t| t.trim().eq_ignore_ascii_case(what))
                };
                let d = def(if conditions.iter().any(|c| at(c, "Tj")) {
                    "junction_temperature.recommended"
                } else {
                    "ambient_temperature.recommended"
                });
                // The property says it now.
                let rest = conditions
                    .iter()
                    .filter(|c| !at(c, "Tj") && !at(c, "Ta"))
                    .cloned()
                    .collect();
                d.fit(&value).map(|v| (d, v, rest))
            }
        };
        Some(match fitted {
            Some((d, value, conditions)) => Mapped {
                property: d.id.to_owned(),
                value,
                conditions: d.name_conditions(conditions),
            },
            None => Mapped {
                property: free(self.connection, name),
                value,
                conditions,
            },
        })
    }
}

/// The declared source of a connection.
pub fn source(connection: &str) -> Option<&'static Source> {
    SOURCES.iter().copied().find(|s| s.connection == connection)
}

const fn is(name: &'static str, id: &'static str) -> Field {
    Field { name, to: To::Is(id) }
}

const fn up_to(name: &'static str, id: &'static str) -> Field {
    Field {
        name,
        to: To::UpTo(id),
    }
}

const fn own(name: &'static str) -> Field {
    Field { name, to: To::Free }
}

const fn ignored(name: &'static str) -> Field {
    Field {
        name,
        to: To::Ignored,
    }
}

/// JLCPCB's attribute names. A field is mapped when its quantity and basis are clear from the values
/// JLCPCB states; a characteristic whose value is typical for one part and a limit for the next (gate
/// threshold, capacitances, standby current) stays free.
static JLC_FIELDS: &[Field] = &[
    // The operating range: `4.5V~16V` for an NE555 whose absolute maximum is 18 V. Regulators and
    // oscillators state only the upper end (`6V` for the AP2112K, recommended 2.5 … 6 V, absolute
    // maximum 6.5 V).
    up_to("Voltage - Supply", "supply_voltage.recommended"),
    up_to("Supply Voltage", "supply_voltage.recommended"),
    up_to("Input Voltage", "supply_voltage.recommended"),
    // Operational amplifiers state their supply here.
    up_to("Single Supply", "supply_voltage.recommended"),
    Field {
        name: "Output Voltage",
        to: To::ByForm {
            single: "output_voltage.nominal",
            range: "output_voltage.recommended",
        },
    },
    is("Output Current", "output_current.recommended"),
    is("Voltage Dropout", "dropout_voltage.typical"),
    is("Charge Current - Max", "charge_current.recommended"),
    is("Frequency - Switching", "switching_frequency.typical"),
    is("CPU Maximum Speed", "clock_frequency.recommended"),
    Field {
        name: "Operating Temperature",
        to: To::OperatingTemperature,
    },
    is(
        "Operating Junction Temperature Range",
        "junction_temperature.recommended",
    ),
    is("Power(Watts)", "power_dissipation.abs_max"),
    is("Power Dissipation", "power_dissipation.abs_max"),
    is("Pd - Power Dissipation", "power_dissipation.abs_max"),
    is("Resistance", "resistance.nominal"),
    is("Capacitance", "capacitance.nominal"),
    is("Inductance", "inductance.nominal"),
    // In per cent; a temperature sensor's accuracy (`±1℃`) stands in the same field and stays free.
    is("Tolerance", "tolerance.nominal"),
    is("Voltage Rated", "rated_voltage.nominal"),
    is("Rated Voltage", "rated_voltage.nominal"),
    is("Voltage Rating", "rated_voltage.nominal"),
    is("Current Rating", "rated_current.nominal"),
    // A resistor's maximum working voltage (50 V for 0402, 75 V for 0603), not a supply.
    is("Voltage-Supply(Max)", "working_voltage.recommended"),
    is("DC Resistance(DCR)", "dc_resistance.guaranteed"),
    is("Temperature Coefficient", "temperature_coefficient"),
    is("Frequency", "frequency.nominal"),
    is("Load Capacitance", "load_capacitance.nominal"),
    is(
        "Equivalent Series Resistance(ESR)",
        "equivalent_series_resistance.guaranteed",
    ),
    // Diodes state the maximum at a current (`1.25V@150mA` for a 1N4148W), LEDs the typical value or
    // its band without one.
    is("Voltage - Forward(Vf@If)", "forward_voltage.guaranteed"),
    is("Forward Voltage (Vf@If)", "forward_voltage.guaranteed"),
    is("Voltage - Forward(Vf)", "forward_voltage.typical"),
    is("Forward Voltage", "forward_voltage.typical"),
    is("Voltage - DC Reverse(Vr)", "reverse_voltage.abs_max"),
    is("Reverse Voltage (Vr)", "reverse_voltage.abs_max"),
    is("Reverse Voltage", "reverse_voltage.abs_max"),
    is("Current - Rectified", "forward_current.abs_max"),
    is(
        "Non-Repetitive Peak Forward Surge Current",
        "surge_current.abs_max",
    ),
    is("Reverse Leakage Current (Ir)", "reverse_current.guaranteed"),
    is("Zener Voltage(Nom)", "zener_voltage.nominal"),
    is("Zener Voltage(Range)", "zener_voltage.guaranteed"),
    is("Reverse Stand-Off Voltage (Vrwm)", "standoff_voltage.recommended"),
    is("Voltage - Breakdown", "breakdown_voltage.guaranteed"),
    is("Clamping Voltage", "clamping_voltage.guaranteed"),
    is("Peak Pulse Current (Ipp)", "pulse_current.abs_max"),
    is("Peak Pulse Power Dissipation (Ppp)", "pulse_power.abs_max"),
    is(
        "Collector - Emitter Voltage VCEO",
        "collector_emitter_voltage.abs_max",
    ),
    is(
        "Collector-Emitter Breakdown Voltage (Vceo)",
        "collector_emitter_voltage.abs_max",
    ),
    is("Emitter-Base Voltage(Vebo)", "emitter_base_voltage.abs_max"),
    is("Current - Collector(Ic)", "collector_current.abs_max"),
    is("Collector Current (Ic)", "collector_current.abs_max"),
    is("Drain to Source Voltage", "drain_source_voltage.abs_max"),
    is("Current - Continuous Drain(Id)", "drain_current.abs_max"),
    is("Vgs", "gate_source_voltage.abs_max"),
    is("RDS(on)", "on_resistance.guaranteed"),
    own("0V Battery Charge"),
    own("Access Time"),
    own("ADC (Bit)"),
    own("Application Grade"),
    own("Applications Function"),
    own("Battery Temperature Detection"),
    own("Block Erase Time(tBE)"),
    own("Charging Saturation Voltage"),
    // The highest clock of a memory, a typical toggle rate of a shift register.
    own("Clock Frequency"),
    own("Common Mode Rejection Ratio(CMRR)"),
    own("Configuration"),
    own("Connector Type"),
    own("Core Size"),
    own("CPU Core"),
    own("Current - Collector Cutoff"),
    own("Current - Output High(IOH)"),
    own("Current - Output Low(IOL)"),
    own("Current - Supply"),
    // A connector's power contacts, not the connector.
    own("Current Rating(Power)"),
    own("Data Rate"),
    own("Data Retention - TDR (Year)"),
    own("DC Current Gain"),
    own("Detection Color"),
    own("Detection Temperature Range"),
    own("Diode Configuration"),
    own("Dual Supply"),
    own("Emitting Material"),
    own("Features"),
    own("Frequency - Self Resonant"),
    own("Frequency Stability"),
    own("Function"),
    own("Gain Bandwidth Product"),
    own("Gate Charge(Qg)"),
    own("Gate Threshold Voltage (Vgs(th))"),
    own("Gender"),
    own("Half Wave Width"),
    own("Ib - Input Bias Current"),
    own("Illumination Color"),
    own("Impedance @ Frequency"),
    own("Impedance(Zzk)"),
    own("Impedance(Zzt)"),
    own("Input Capacitance(Ciss)"),
    own("Input Offset Current(Ios)"),
    own("Input Offset Voltage Drift(Vos TC)"),
    own("Input Type"),
    own("Input Voltage Noise Density"),
    own("Interface"),
    own("Junction Capacitance"),
    own("Lamp Holder Type"),
    own("Lens Color"),
    own("Level of Protection"),
    own("Luminous Intensity"),
    own("Memory Size"),
    own("Mounting Style"),
    own("Mounting Type"),
    own("Noise"),
    own("Normal Temperature Frequency Tolerance"),
    own("Number"),
    own("Number of Cells"),
    own("Number of Channels"),
    own("Number of Circuits"),
    own("Number of Contacts"),
    own("Number of Elements"),
    own("Number of I/O"),
    own("Number of Outputs"),
    own("Number of Ports"),
    own("Operating Current"),
    own("Oscillator Type"),
    own("Output Capacitance(Coss)"),
    own("Output Configuration"),
    own("Output Type"),
    own("Page Programming Time (Tpp)"),
    own("Peak Wavelength"),
    own("Polarity"),
    own("Power Supply Rejection Ratio (PSRR)"),
    own("Program / Erase Cycles"),
    own("Program Memory Type"),
    own("Program Storage Size"),
    own("Propagation Delay"),
    own("Protocol Standard"),
    own("Q @ Frequency"),
    own("Quiescent Current"),
    own("Quiescent Supply Current"),
    own("Rail to Rail"),
    own("RAM Size"),
    own("Resolution"),
    own("Reverse Recovery Time (trr)"),
    own("Reverse Transfer Capacitance (Crss@Vds)"),
    own("Series"),
    own("Slew Rate"),
    own("Standby Current"),
    own("Standby Supply Current"),
    own("Supply Current"),
    own("Supply Current (Iq)"),
    own("Switch Tube (Built-in/External)"),
    own("Synchronous Rectifier"),
    own("Temperature Conversion Time"),
    own("Temperature Resolution"),
    own("Test Current"),
    own("The Chip Type"),
    own("Timer Number"),
    own("Topology"),
    own("Transition frequency(fT)"),
    own("Type"),
    own("Type of Battery"),
    own("USB Protocol"),
    own("Vce Saturation(VCE(sat))"),
    own("Viewing Angle"),
    own("Vos - Input Offset Voltage"),
    own("Wavelength - Dominant"),
    own("Write Cycle Endurance"),
    own("Write Cycle Time(tW)"),
];

/// What the mirror adds to JLCPCB's attributes.
static JLCPARTS_FIELDS: &[Field] = &[
    is("Package", "package_text"),
    is("Manufacturer", "manufacturer"),
    own("Basic/Extended"),
    // Whether the mirror still sees the part, not a statement about it.
    ignored("Status"),
];

/// The properties of a symbol and the text fields of a footprint.
static KICAD_FIELDS: &[Field] = &[
    is("Description", "description"),
    is("descr", "description"),
    is("ki_description", "description"),
    is("ki_keywords", "keywords"),
    is("tags", "keywords"),
    is("Value", "value"),
    is("Reference", "reference"),
    is("Footprint", "footprint"),
    is("Datasheet", "datasheet_url"),
    // Editor hints: footprint filters and locked units.
    ignored("ki_fp_filters"),
    ignored("ki_locked"),
    ignored("KiLib_Generator"),
    // How a simulator models the symbol.
    ignored("Sim.Pins"),
    ignored("Sim.Device"),
    ignored("Sim.Type"),
    ignored("Sim.Enable"),
    ignored("Sim.Params"),
    ignored("Sim.Name"),
    ignored("Sim.Library"),
    ignored("Ibis_Pin"),
    ignored("Ibis_Model"),
    ignored("Ibis_Diff"),
];

/// The attributes LibrePCB's devices carry per part.
static LIBREPCB_FIELDS: &[Field] = &[
    is("V_CEO", "collector_emitter_voltage.abs_max"),
    is("I_C", "collector_current.abs_max"),
    is("V_R", "reverse_voltage.abs_max"),
    is("I_O", "forward_current.abs_max"),
    is("POWER_DISSIPATION", "power_dissipation.abs_max"),
    is("FREQUENCY", "frequency.nominal"),
    is("LOAD_CAPACITANCE", "load_capacitance.nominal"),
    // Written as text (`-40..85°C`, `±20ppm`).
    own("OPERATING_TEMPERATURE"),
    own("FREQUENCY_TOLERANCE"),
    own("FREQUENCY_STABILITY"),
    own("BETA"),
    own("PACKAGING"),
    own("QUALIFICATION"),
    own("STATUS"),
];

/// DigiKey's parameter names. The OpenAPI file does not list them, so these are unverified until a live
/// answer is seen; a wrong name maps nothing.
static DIGIKEY_FIELDS: &[Field] = &[
    is("Current - Output", "output_current.recommended"),
    up_to("Voltage - Input (Max)", "supply_voltage.recommended"),
    Field {
        name: "Operating Temperature",
        to: To::OperatingTemperature,
    },
    is("Resistance", "resistance.nominal"),
    is("Capacitance", "capacitance.nominal"),
    is("Inductance", "inductance.nominal"),
    is("Tolerance", "tolerance.nominal"),
    is("Power (Watts)", "power_dissipation.abs_max"),
    is("Voltage - Rated", "rated_voltage.nominal"),
    is("Temperature Coefficient", "temperature_coefficient"),
    is("Package / Case", "package_text"),
    // The output of a fixed regulator, but the lowest setting of an adjustable one.
    own("Voltage - Output (Min/Fixed)"),
    // A maximum; the registry knows the typical dropout only.
    own("Voltage Dropout (Max)"),
    own("Protection Features"),
];

/// The Search API's product attributes describe the packaging, not the part.
static MOUSER_FIELDS: &[Field] = &[
    // Read into the offer.
    ignored("Packaging"),
    own("Standard Pack Qty"),
];

/// The attribute names of the examples in element14's documentation. Its two ends of the operating
/// temperature come as two fields and do not say where they are measured.
static ELEMENT14_FIELDS: &[Field] = &[
    own("Operating Temperature Max"),
    own("Operating Temperature Min"),
    own("Voltage Rating V AC"),
    own("Power Dissipation Max"),
    own("Series"),
    own("SVHC"),
    own("Standard"),
];
pub static JLCPCB: Source = Source::new("jlcpcb", &[JLC_FIELDS]);
pub static JLCPARTS: Source = Source::new("jlcparts", &[JLC_FIELDS, JLCPARTS_FIELDS]);
pub static KICAD: Source = Source::new("kicad", &[KICAD_FIELDS]);
pub static LIBREPCB: Source = Source::new("librepcb", &[LIBREPCB_FIELDS]);
pub static DIGIKEY: Source = Source::new("digikey", &[DIGIKEY_FIELDS]);
pub static MOUSER: Source = Source::new("mouser", &[MOUSER_FIELDS]);
pub static ELEMENT14: Source = Source::new("element14", &[ELEMENT14_FIELDS]);

pub static SOURCES: &[&Source] = &[
    &JLCPCB, &JLCPARTS, &KICAD, &LIBREPCB, &DIGIKEY, &MOUSER, &ELEMENT14,
];
