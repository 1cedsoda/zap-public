/// What a part does electrically, as facts between its pins. The operating point (spec section 9.9) is solved from the
/// linear ones for direct current; what depends on a diode says so. A simulation (section 11.3) uses all of them.
///
/// A value that a datasheet gives as typical alone is `Range { nominal: x }`: a simulation takes it, no proof does.

use std::units::*

fact(circuit) struct ResistanceModel { a: Conn, b: Conn, resistance: Resistance }
fact(circuit) struct SourceModel { pos: Conn, neg: Conn, voltage: Voltage }
fact(circuit) struct LoadModel { from: Conn, to: Conn, current: Current }
fact(circuit) struct RegulatorModel {
  input: Conn, output: Conn, ground: Conn, voltage: Voltage, quiescent: Current, dropout: Voltage, limit: Current,
}
fact(circuit) struct BlockingModel { a: Conn, b: Conn }
fact(circuit) struct CapacitorModel { a: Conn, b: Conn, capacitance: Capacitance, series: Resistance }
fact(circuit) struct InductorModel { a: Conn, b: Conn, inductance: Inductance, series: Resistance }
fact(circuit) struct DiodeModel { anode: Conn, cathode: Conn, forward: Voltage, at: Current, breakdown: Voltage }
fact(circuit) struct ContactModel { at: Conn }
fact(circuit) struct SpiceModel { file: String, name: String, pins: {String: Conn}, origin: String, licence: String }

/// A resistance between `a` and `b`.
fn resists(a: Conn, key b: Conn, resistance: Resistance) -> ResistanceModel { ResistanceModel { a, b, resistance } }

/// An ideal source: `pos` is `voltage` above `neg`, whatever current flows.
fn holds(pos: Conn, key neg: Conn, voltage: Voltage) -> SourceModel { SourceModel { pos, neg, voltage } }

/// A load that takes `current` from `from` to `to`, whatever the voltage is.
fn draws(from: Conn, key to: Conn, current: Current) -> LoadModel { LoadModel { from, to, current } }

/// A linear regulator: `output` is `voltage` above `ground`, and `input` takes the output current and `quiescent`, which
/// leaves through `ground`. True while `input` is at least `dropout` above `output` and the output current is between
/// 0 A and `limit`.
fn regulates(
  input: Conn, key output: Conn, ground: Conn, voltage: Voltage, quiescent: Current, dropout: Voltage, limit: Current,
) -> RegulatorModel {
  RegulatorModel { input, output, ground, voltage, quiescent, dropout, limit }
}

/// No direct current flows between `a` and `b`: a capacitor without its leakage.
fn blocks(a: Conn, key b: Conn) -> BlockingModel { BlockingModel { a, b } }

/// A capacitor with its series resistance. No direct current flows.
fn stores(a: Conn, key b: Conn, capacitance: Capacitance, series: Resistance) -> CapacitorModel {
  CapacitorModel { a, b, capacitance, series }
}

/// An inductor with the resistance of its winding, which is what direct current sees.
fn induces(a: Conn, key b: Conn, inductance: Inductance, series: Resistance) -> InductorModel {
  InductorModel { a, b, inductance, series }
}

/// A diode that drops `forward` at the current `at` and conducts backwards from `breakdown` on. The defaults are those
/// of a small silicon junction without a stated breakdown.
fn rectifies(
  anode: Conn, key cathode: Conn, forward: Voltage = 0.6V .. 0.8V, at: Current = 10mA, breakdown: Voltage = >= 0V,
) -> DiodeModel {
  DiodeModel { anode, cathode, forward, at, breakdown }
}

/// The pin leads out of the design: a contact of a connector. What is plugged in takes no current unless the design states
/// it (`draws`).
fn contacts(at: Conn) -> ContactModel { ContactModel { at } }

/// The model that the maker of the part gives out: the subcircuit `name` in a SPICE file of the project, relative to this
/// file, with the net of each of its pins by the name the pin has there. A simulation takes it in the place of all other
/// models of the part; the operating point does not read it. `origin` is where the file is from, `licence` what allows its use.
fn simulates(file: String, key name: String, pins: {String: Conn}, origin: String, licence: String) -> SpiceModel {
  SpiceModel { file, name, pins, origin, licence }
}
