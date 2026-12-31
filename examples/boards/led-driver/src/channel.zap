/// One string of LEDs with its own constant current.
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::{Capacitor, Resistor}
use std::package::*
use shop::parts::B340a
use ./parts::{Pt4115, Swpa6045s680}

module Channel(i_led: Current) {
  port vin: Net
  port gnd: Net
  port pwm: Net
  port anode: Net
  port cathode: Net

  let u = Pt4115() { vin: vin, gnd: gnd, csn: anode }
  // The mean of the sense voltage over the resistor is the current of the string.
  let r_sense = Resistor(value: 270mΩ ± 1%, power_rated: 0.25W, package: Chip(I1206)) { a: vin, b: anode }
  let l = Swpa6045s680() { a: cathode, b: u.sw }
  let d = B340a() { anode: u.sw, cathode: vin }
  let c_in = Capacitor(value: 4.7µF ± 10%, v_rated: >= 50V, dielectric: X7R, package: ChipCap(I1206)) { a: vin, b: gnd }
  purpose(c_in, Decoupling(u.vin))
  // The driver pulls `dim` up inside: the resistor keeps the string dark while nothing drives the input.
  let r_pwm = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: pwm, b: u.dim }
  let r_off = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: pwm, b: gnd }
  purpose(r_off, PullDown(pwm))

  out i_out: Current = u.v_sense / r_sense.value
  out i_peak: Current = i_out.max * (1 + u.hysteresis)
  assert i_out in i_led * 0.9 .. i_led * 1.1
  assert i_peak <= l.i_sat
  assert i_out <= l.i_rated
  assert i_out <= u.i_sw_max
  assert d.i_f >= i_peak
  assert i_peak ^ 2 * r_sense.value.max <= r_sense.power_rated
}
