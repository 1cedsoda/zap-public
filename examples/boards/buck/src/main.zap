// 7 V to 28 V in, 3.3 V at up to 2.5 A out: the typical application of the TPS54331 (ds figure 8-1), whose loop is worked
// out for these values.
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::{Resistor, Capacitor}
use std::package::*
use std::mech::MountingHole
use std::parts::LtstC191kgkt
use shop::parts::{Wj500v, B340a}
use ./parts::{Tps54331, Swpa6045s6r8}

/// The largest load.
let i_out = 2.5A

board Main() {
  net vin is Supply { voltage: 7V .. 28V }
  net v3 is Supply
  net gnd is Return
  net ph

  let j_in = Wj500v() { pin: [vin, gnd] }
  let u = Tps54331() { vin: vin, gnd: gnd, ph: ph }

  let c_in: [Capacitor; 2] = Capacitor(value: 4.7µF ± 10%, v_rated: >= 50V, dielectric: X7R, package: ChipCap(I1206)) {
      a: vin, b: gnd,
    }
  let c_hf = Capacitor(value: 10nF ± 10%, v_rated: >= 50V, dielectric: X7R, package: ChipCap(I0402)) { a: vin, b: gnd }
  purpose(c_hf, Decoupling(u.vin))

  // Starts above 7 V.
  let r_en1 = Resistor(value: 332kΩ ± 1%, package: Chip(I0402)) { a: vin, b: u.en }
  let r_en2 = Resistor(value: 68.1kΩ ± 1%, package: Chip(I0402)) { a: u.en, b: gnd }
  let c_ss = Capacitor(value: 10nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: u.ss, b: gnd }
  let c_boot = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: u.boot, b: ph }

  let d = B340a() { cathode: ph, anode: gnd }
  let l = Swpa6045s6r8() { a: ph, b: v3 }
  let c_out: [Capacitor; 2] = Capacitor(value: 47µF ± 20%, v_rated: >= 6.3V, dielectric: X5R, package: ChipCap(I1206)) {
    a: v3, b: gnd,
  }

  // Feedback and compensation.
  let r_top = Resistor(value: 10.2kΩ ± 1%, package: Chip(I0402)) { a: v3, b: u.vsense }
  let r_bottom = Resistor(value: 3.24kΩ ± 1%, package: Chip(I0402)) { a: u.vsense, b: gnd }
  let c_zero = Capacitor(value: 1nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: u.comp, b: r_zero.a }
  let r_zero = Resistor(value: 29.4kΩ ± 1%, package: Chip(I0402)) { b: gnd }
  let c_pole = Capacitor(value: 47pF ± 5%, v_rated: >= 16V, dielectric: C0G, package: ChipCap(I0402)) { a: u.comp, b: gnd }

  v3.voltage = u.v_ref * (r_top.value / r_bottom.value + 1)
  provide(v3, voltage: v3.voltage, current: <= i_out)

  let j_out = Wj500v() { pin: [v3, gnd] }
  let led = LtstC191kgkt() { cathode: gnd }
  let r_led = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: v3, b: led.anode }
  let hole: [MountingHole; 4] = MountingHole()

  /// Peak to peak, at the highest input.
  out i_ripple: Current = v3.voltage.max * (1 - v3.voltage.max / vin.voltage.max) / (l.value.min * u.f_sw)
  assert i_out + i_ripple / 2 <= l.i_sat
  assert i_out <= l.i_rated
  assert i_out + i_ripple / 2 <= u.i_limit
  assert v3.voltage in 3.1V .. 3.5V
  assert d.v_rrm >= vin.voltage
}
