//! An audio amplifier: input at a plug, gain set by resistors, a coupled output.
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::{Resistor, Capacitor}
use std::connector::PinHeader

component Amp() {
  port in_p: Net
  port in_n: Net
  port out: Net
  port bypass: Net
  port vdd: Net
  port gnd: Net
}

board Main() {
  net v5 is Supply
  net gnd is Return
  net audio
  net speaker
  net bias

  let j_in = PinHeader(n: 2, i_rated: 1A) { pin: [gnd, audio] }
  let j_power = PinHeader(n: 2, i_rated: 1A) { pin: [gnd, v5] }
  let amp = Amp() { in_p: bias, bypass: bias, vdd: v5, gnd: gnd }
  let c_a = Capacitor(value: 100nF) { a: v5, b: gnd }
  purpose(c_a, Decoupling(amp.vdd))
  let c_b = Capacitor(value: 100µF) { a: v5, b: gnd }
  let c_in = Capacitor(value: 1µF) { a: audio }
  let r_in = Resistor(value: 10kΩ) { a: c_in.b, b: amp.in_n }
  let r_f = Resistor(value: 100kΩ) { a: amp.in_n, b: amp.out }
  let c_bypass = Capacitor(value: 1µF) { a: bias, b: gnd }
  let c_out = Capacitor(value: 220µF) { a: amp.out, b: speaker }
  let j_out = PinHeader(n: 2, i_rated: 1A) { pin: [gnd, speaker] }
}
