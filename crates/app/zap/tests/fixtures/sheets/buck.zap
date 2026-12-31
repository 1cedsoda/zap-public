//! A switching regulator: it reaches its supply through the inductor only, and its capacitors stand by it all the same.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Capacitor, Inductor}
use std::connector::PinHeader

component Switcher() {
  port vin: Net is SupplyIn
  port sw: Net
  port fb: Net
  port gnd: Net is Return
}

board Main() {
  net v12 is Supply
  net v3 is Supply
  net gnd is Return

  let j_in = PinHeader(n: 2, i_rated: 1A) { pin: [gnd, v12] }
  let buck = Switcher() { vin: v12, sw: l.a, fb: r_top.b, gnd: gnd }
  let c1 = Capacitor(value: 10µF) { a: v12, b: gnd }
  let l = Inductor(value: 10µH) { b: v3 }
  let c2 = Capacitor(value: 22µF) { a: v3, b: gnd }
  let c3 = Capacitor(value: 22µF) { a: v3, b: gnd }
  let r_top = Resistor(value: 10kΩ) { a: v3, b: r_low.a }
  let r_low = Resistor(value: 3.3kΩ) { b: gnd }
  let j_out = PinHeader(n: 2, i_rated: 1A) { pin: [gnd, v3] }
}
