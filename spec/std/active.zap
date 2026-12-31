/// Generic regulators and amplifiers. A *part* is a component whose parameters are open until the design or selection
/// narrows them (`LdoPart`, `Opamp`); a *block* wires a part with its passives between two rails (`Ldo`, `Buck`).
/// Parts with a number are in `std::parts`.

use std::units::*
use std::electrical::*
use std::design::purpose
use std::iface::Power
use std::model::regulates
use std::package::Package
use std::passive::{Divider, Capacitor, Inductor}
use std::symbol::Symbol

// ---- linear regulator --------------------------------------------------------------------------------------

/// A low-dropout regulator with a fixed output. `en` high enables it.
component LdoPart(
  package: Package = Unspecified,
  v_out: Voltage,
  i_out_max: Current,
  /// Absolute maximum input voltage.
  v_in_max: Voltage,
  /// Dropout at `i_out_max`.
  v_dropout: Voltage,
  /// Quiescent current.
  i_q: Current,
) {
  port vin: Net
  port vout: Net
  port gnd: Net
  port en: Net

  require(vin, voltage: <= v_in_max, level: abs_max)
  provide(vout, voltage: v_out, current: <= i_out_max)
  vout.voltage = v_out
  regulates(vin, vout, gnd, voltage: v_out, quiescent: i_q, dropout: v_dropout, limit: i_out_max)
}

/// A linear regulator from `input` to `output`, always enabled, with its two capacitors. The input capacitor is rated for
/// the absolute maximum of the part, the output capacitor for 1.5 times the output (loss under bias, and life). Both rails
/// have one return: a design that names it on both sides joins them with `connect`.
module Ldo(
  /// The package of the regulator.
  package: Package = Unspecified,
  /// The package of the capacitors.
  cap_package: Package = Unspecified,
  v_out: Voltage,
  i_out_max: Current,
  v_in_max: Voltage,
  /// Dropout at `i_out_max`. The default spans common parts, from about 50 mV (CMOS) to 1.5 V (NPN regulators such as the
  /// 1117); the value of the datasheet decides a tight headroom.
  v_dropout: Voltage = 50mV .. 1.5V,
) through input -> output {
  port input: Power
  port output: Power
  connect input.gnd, output.gnd

  let u = LdoPart(package: package, v_out: v_out, i_out_max: i_out_max, v_in_max: v_in_max, v_dropout: v_dropout) {
    vin: input.vcc, vout: output.vcc, gnd: input.gnd, en: input.vcc,
  }
  let c_in = Capacitor(value: >= 1µF prefer 10µF, v_rated: >= v_in_max, dielectric: X7R, package: cap_package) {
    a: input.vcc, b: input.gnd,
  }
  purpose(c_in, Decoupling(u.vin))
  let c_out = Capacitor(value: >= 1µF prefer 10µF, v_rated: >= 1.5 * v_out, dielectric: X7R, package: cap_package) {
    a: output.vcc, b: output.gnd,
  }
  purpose(c_out, Bulk(output.vcc))
  output.current_max = i_out_max

  assert input.voltage >= output.voltage + v_dropout because "the regulator needs its dropout"
  assert c_in.v_rated >= input.voltage
  assert c_out.v_rated >= output.voltage
}

// ---- switching regulator -----------------------------------------------------------------------------------

/// A step-down converter with an external feedback divider.
component BuckPart(
  package: Package = Unspecified,
  v_in_max: Voltage,
  i_out_max: Current,
  /// Switching frequency.
  f_sw: Frequency,
  /// Feedback reference voltage.
  v_fb: Voltage,
  /// Least on time: it limits how far a high `f_sw` can step down.
  t_on_min: Time,
) {
  port vin: Net
  port sw: Net
  port fb: Net
  port gnd: Net
  port en: Net

  require(vin, voltage: <= v_in_max, level: abs_max)
}

/// A step-down converter from `input` to `output`: the part, its inductor, the feedback divider and the bulk capacitors,
/// which are rated like those of `Ldo`. The two resistors of the divider are chosen together for `v_out`, which has to allow
/// for the tolerance of `v_fb` and theirs.
module Buck(
  /// The package of the converter.
  package: Package = Unspecified,
  v_out: Voltage,
  i_out_max: Current,
  v_in_max: Voltage,
  f_sw: Frequency,
  v_fb: Voltage,
  /// The inductor.
  inductance: Inductance,
  /// What the feedback divider may draw from the output.
  i_feedback: Current = 20µA .. 500µA,
) through input -> output {
  port input: Power
  port output: Power
  connect input.gnd, output.gnd
  net sw
  net fb

  let u = BuckPart(package: package, v_in_max: v_in_max, i_out_max: i_out_max, f_sw: f_sw, v_fb: v_fb) {
    vin: input.vcc, sw: sw, fb: fb, gnd: input.gnd, en: input.vcc,
  }
  let l = Inductor(value: inductance, i_sat: >= i_out_max) { a: sw, b: output.vcc }
  let feedback = Divider(v_in: v_out, current: i_feedback) { top: output.vcc, tap: fb, bot: input.gnd }
  let c_in = Capacitor(value: >= 10µF, v_rated: >= v_in_max, dielectric: X7R) { a: input.vcc, b: input.gnd }
  purpose(c_in, Decoupling(u.vin))
  let c_out = Capacitor(value: >= 22µF, v_rated: >= 1.5 * v_out, dielectric: X7R) { a: output.vcc, b: output.gnd }
  purpose(c_out, Bulk(output.vcc))
  output.voltage = v_out
  output.current_max = i_out_max
  /// The output with every tolerance at its worst.
  out v_reached: Voltage = v_fb / feedback.ratio

  assert v_reached in v_out because "the output voltage, with the tolerances of the reference and the divider"
  assert input.voltage > output.voltage because "it only steps down"
  assert c_in.v_rated >= input.voltage
  assert c_out.v_rated >= output.voltage
}

// ---- amplifiers --------------------------------------------------------------------------------------------

/// One amplifier of a package: its inputs and its output.
interface OpampChannel {
  net in_p
  net in_n
  net out
}

/// An operational amplifier.
component Opamp(
  symbol: Symbol = OpAmp { units: 1 },
  package: Package = Unspecified,
  rail_to_rail_in: Bool = false,
  rail_to_rail_out: Bool = false,
  /// Gain-bandwidth product.
  gbw: Frequency,
  slew_rate: SlewRate,
  /// Input offset voltage.
  v_os: Voltage,
  /// Input bias current.
  i_bias: Current,
  /// Quiescent current.
  i_q: Current,
  /// The supply, `v_pos` against `v_neg`, it is specified for.
  v_supply: Voltage,
) {
  port in_p: Net
  port in_n: Net
  port out: Net
  port v_pos: Net
  port v_neg: Net
}

/// `n` amplifiers on one supply; packages have two or four. The pins are `ch[0].in_p` and so on.
component OpampMulti(
  n: Int = 2,
  symbol: Symbol = OpAmp { units: n },
  package: Package = Unspecified,
  rail_to_rail_in: Bool = false,
  rail_to_rail_out: Bool = false,
  /// Gain-bandwidth product.
  gbw: Frequency,
  slew_rate: SlewRate,
  /// Input offset voltage.
  v_os: Voltage,
  /// The supply, `v_pos` against `v_neg`, it is specified for.
  v_supply: Voltage,
) {
  port ch: [OpampChannel; n]
  port v_pos: Net
  port v_neg: Net

  swappable(ch)
}

/// A comparator with a push-pull or an open-drain output.
component Comparator(
  symbol: Symbol = OpAmp { units: 1 },
  package: Package = Unspecified,
  open_drain: Bool = false,
  /// Propagation delay.
  t_pd: Time,
  /// Input offset voltage.
  v_os: Voltage,
  /// The supply, `v_pos` against `v_neg`, it is specified for.
  v_supply: Voltage,
) {
  port in_p: Net
  port in_n: Net
  port out: Net
  port v_pos: Net
  port v_neg: Net
}
