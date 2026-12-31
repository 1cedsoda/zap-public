/// Passive leaf parts of language 0.4. Each is a `component`: its ports are its pins.
///
/// The parts are generic: a quantity parameter without an argument stays open and is narrowed by the design;
/// selection (phase 3) picks a real part inside it. An enum parameter may be given a choice (`X7R | C0G`).

use std::units::*
use std::electrical::*
use std::design::*
use std::model::{resists, blocks, stores, induces, rectifies}
use std::package::*
use std::symbol::Symbol

/// A generic unpolarized two-terminal part, e.g. a jumper or a part not in std yet.
component TwoTerminal(
  package: Package = Unspecified,
) {
  port a: Net
  port b: Net
}

// ---- resistor ----------------------------------------------------------------------------------------------

/// A resistor. `value` carries the tolerance and the nominal (`10kΩ ± 1%`: `value.nominal` is `10kΩ`,
/// `value.tol` is `-1% .. 1%`).
component Resistor(
  symbol: Symbol = Resistor,
  package: Package = Unspecified,
  value: Resistance,
  /// Rated power at the rated ambient temperature.
  power_rated: Wattage,
  /// Temperature coefficient of the resistance (`<= 100ppm / 1K`).
  tcr: TemperatureCoefficient,
  v_rated: Voltage,
  /// The tolerance the part is sold with; selection reads it together with `value`.
  tolerance: Ratio,
) {
  port a: Net
  port b: Net

  resists(a, b, value)
}

// ---- capacitors --------------------------------------------------------------------------------------------

/// Dielectric or technology of a capacitor. `Unspecified` leaves the choice to selection.
enum Dielectric {
  Unspecified,
  C0G,
  X5R,
  X7R,
  X7S,
  X6S,
  Y5V,
  Film,
  Aluminum,
  Polymer,
  Tantalum,
}

/// An unpolarized capacitor (ceramic or film).
///
/// Class 2 ceramics (X5R, X7R) lose capacitance under DC bias. `c_eff` is what is left at `v_bias`, by a
/// straight line from `value` at 0 V to `value * (1 - bias_loss)` at `v_rated`. The default `bias_loss`
/// spans every dielectric; part families state theirs (`zap_solvers::parts`: C0G about 0, X5R in 0402 up to 85 %).
/// A design that needs capacitance under bias sets `v_bias` and asserts on `c_eff`.
component Capacitor(
  symbol: Symbol = Capacitor,
  package: Package = Unspecified,
  value: Capacitance,
  v_rated: Voltage,
  dielectric: Dielectric = Unspecified,
  /// Equivalent series resistance.
  esr: Resistance,
) {
  port a: Net
  port b: Net

  c_eff = value * (1 - bias_loss * v_bias / v_rated)
  stores(a, b, capacitance: value, series: esr)

  /// DC voltage across the capacitor in the circuit.
  out v_bias: Voltage
  /// The fraction of `value` lost at `v_rated` of DC bias.
  out bias_loss: Ratio = 0 .. 0.9
  /// The capacitance left at `v_bias`.
  out c_eff: Capacitance
}

/// A polarized capacitor (aluminum, polymer, tantalum): `pos` must stay above `neg`.
component PolarizedCapacitor(
  symbol: Symbol = PolarizedCapacitor,
  package: Package = Unspecified,
  value: Capacitance,
  v_rated: Voltage,
  dielectric: Dielectric = Aluminum,
  esr: Resistance,
  /// Ripple current rating.
  i_ripple: Current,
) through pos -> neg {
  port pos: Net
  port neg: Net

  stores(pos, neg, capacitance: value, series: esr)
}

// ---- magnetics ---------------------------------------------------------------------------------------------

/// An inductor.
component Inductor(
  symbol: Symbol = Inductor,
  package: Package = Unspecified,
  value: Inductance,
  /// Current at which the inductance has dropped by the datasheet's margin.
  i_sat: Current,
  /// Current for the rated temperature rise.
  i_rated: Current,
  /// DC resistance.
  dcr: Resistance,
) {
  port a: Net
  port b: Net

  induces(a, b, inductance: value, series: dcr)
}

/// A ferrite bead, characterized by its impedance at 100 MHz.
component Ferrite(
  symbol: Symbol = Ferrite,
  package: Package = Unspecified,
  z_100mhz: Resistance,
  i_rated: Current,
  dcr: Resistance,
) {
  port a: Net
  port b: Net

  resists(a, b, dcr)
}

// ---- diodes ------------------------------------------------------------------------------------------------

/// Technology of a rectifier or signal diode.
enum DiodeKind {
  Unspecified,
  Standard,
  FastRecovery,
  Schottky,
  Switching,
}

/// A rectifier or signal diode.
component Diode(
  symbol: Symbol = Diode,
  package: Package = Unspecified,
  kind: DiodeKind = Unspecified,
  /// Repetitive peak reverse voltage.
  v_rrm: Voltage,
  /// Average forward current.
  i_f: Current,
) through anode -> cathode {
  port anode: Net
  port cathode: Net

  /// Forward voltage at `i_f`.
  out v_f: Voltage

  rectifies(anode, cathode, forward: v_f, at: i_f)
}

/// A Zener diode: `cathode` is held `v_z` above `anode` in reverse.
component Zener(
  symbol: Symbol = Zener,
  package: Package = Unspecified,
  v_z: Voltage,
  power_rated: Wattage,
) through anode -> cathode {
  port anode: Net
  port cathode: Net

  rectifies(anode, cathode, breakdown: v_z)
}

/// A unidirectional TVS diode.
component Tvs(
  symbol: Symbol = Tvs,
  package: Package = Unspecified,
  /// Reverse stand-off voltage: no conduction up to here.
  v_rwm: Voltage,
  /// Clamping voltage at the peak pulse current.
  v_clamp: Voltage,
  i_pp: Current,
) through anode -> cathode {
  port anode: Net
  port cathode: Net

  rectifies(anode, cathode, breakdown: v_rwm .. v_clamp)
}

// ---- LEDs --------------------------------------------------------------------------------------------------

/// Color of an LED. Red, Green and Blue come first, in the order of the corpus std.
enum LedColor {
  Red,
  Green,
  Blue,
  Orange,
  Amber,
  Yellow,
  White,
  Infrared,
  Ultraviolet,
}

/// A light-emitting diode. The forward voltage follows from the color (typical ranges at a few mA); a
/// design or a selected part narrows it further.
component Led(
  symbol: Symbol = Led,
  package: Package = Unspecified,
  color: LedColor,
  /// Forward current.
  i_f: Current,
) through anode -> cathode {
  port anode: Net
  port cathode: Net

  out v_f: Voltage = match color {
    Red => 1.8V .. 2.2V,
    Green => 2.8V .. 3.4V,
    Blue => 2.8V .. 3.4V,
    Orange => 1.9V .. 2.3V,
    Amber => 1.9V .. 2.3V,
    Yellow => 1.9V .. 2.3V,
    White => 2.8V .. 3.4V,
    Infrared => 1.1V .. 1.7V,
    Ultraviolet => 3.0V .. 4.0V,
  }
  // The ranges above are those at a few milliamperes.
  rectifies(anode, cathode, forward: v_f, at: 5mA)
}

// ---- frequency control -------------------------------------------------------------------------------------

/// A two-pin quartz crystal.
component Crystal(
  symbol: Symbol = Crystal,
  package: Package = Unspecified,
  frequency: Frequency,
  /// Frequency tolerance at 25 °C (`<= 20ppm`).
  tolerance: Ratio,
  /// Load capacitance the crystal is cut for.
  c_load: Capacitance,
  esr: Resistance,
) {
  port a: Net
  port b: Net

  blocks(a, b)
}

/// A quartz crystal in a four-pad package; its two case pads are one pin, `gnd`.
component Crystal4(
  symbol: Symbol = CrystalCase,
  package: Package = Unspecified,
  frequency: Frequency,
  tolerance: Ratio,
  c_load: Capacitance,
  esr: Resistance,
) through a -> b {
  port a: Net
  port b: Net
  port gnd: Net

  blocks(a, b)
  blocks(a, gnd)
}

// ---- circuits sized as a whole -----------------------------------------------------------------------------

/// Two resistors that bring the voltage between `top` and `bot` down to `v_out` at `tap`. The parts are chosen together:
/// the cheapest pair that can be had with `v_tap` within `v_out` and `i_total` within `current`, whatever values the
/// resistors have within their tolerances. No load at `tap` is counted.
///
/// Leave `v_out` out where something else says what the divider has to come to: the feedback of a converter asserts
/// `v_fb / divider.ratio in 3.3V ± 5%`, as `Buck` does.
module Divider(
  /// The voltage across the whole divider.
  v_in: Voltage,
  /// The voltage at `tap`, with the tolerance that is allowed.
  v_out: Voltage,
  /// What the divider may draw.
  current: Current = 10µA .. 1mA,
  /// The package of both resistors.
  package: Package = Unspecified,
) through top -> tap {
  port top: Net
  port tap: Net
  port bot: Net

  let r_top = Resistor(package: package) { a: top, b: tap }
  let r_bottom = Resistor(package: package) { a: tap, b: bot }
  // Neither is more than the whole, which leaves out most parts before any pair is looked at.
  r_top.value in 0Ω .. v_in.max / current.min
  r_bottom.value in 0Ω .. v_in.max / current.min

  /// What is left at `tap` of the whole voltage, with every tolerance at its worst.
  out ratio: Ratio = 1 / (1 + r_top.value / r_bottom.value)
  /// The voltage at `tap`.
  out v_tap: Voltage = v_in * ratio
  /// What it draws.
  out i_total: Current = v_in / (r_top.value + r_bottom.value)

  assert v_tap in v_out because "the voltage of the divider"
  assert i_total in current because "the current of the divider"
}

/// A low-pass of a resistor and a capacitor to `gnd`. The parts are chosen together: the cheapest pair that can be had with
/// `f_cutoff` within `cutoff`, whatever values the parts have within their tolerances. What a class 2 ceramic loses under
/// DC bias is not counted; ask for `dielectric: C0G` where it matters.
module RcFilter(
  /// The -3 dB frequency, with the tolerance that is allowed. Capacitors of 10 % need more than that.
  cutoff: Frequency,
  /// The range the resistor is chosen from: what the source can drive and the load can bear.
  resistance: Resistance = 1kΩ .. 100kΩ,
  dielectric: Dielectric = C0G | X7R,
  /// The least rated voltage of the capacitor.
  v_rated: Voltage = >= 10V,
  /// The package of the resistor.
  package: Package = Unspecified,
  /// The package of the capacitor.
  cap_package: Package = Unspecified,
) through input -> output {
  port input: Net
  port output: Net
  port gnd: Net

  let r = Resistor(value: resistance, package: package) { a: input, b: output }
  let c = Capacitor(v_rated: v_rated, dielectric: dielectric, package: cap_package) { a: output, b: gnd }
  c.value in 1 / (6.283185307 * r.value * cutoff)

  /// The -3 dB frequency with every tolerance at its worst.
  out f_cutoff: Frequency = 1 / (6.283185307 * r.value * c.value)

  assert f_cutoff in cutoff because "the cutoff of the filter"
}

// ---- test and mechanics ------------------------------------------------------------------------------------

/// A test point: one pad. `Custom(TestPad(d: 1mm))` of `std::package::hole` is a package for it.
component TestPoint(
  package: Package = Unspecified,
) {
  port p: Net
}
