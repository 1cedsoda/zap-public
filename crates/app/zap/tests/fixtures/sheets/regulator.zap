//! A plug, a regulator with its capacitors and one load. No purposes: only the pins and the order of the statements say
//! what belongs together.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Capacitor}
use std::connector::PinHeader
use std::parts::{Ap2112k33, LtstC191kgkt}

board Main() {
  net v5 is Supply
  net v3 is Supply
  net gnd is Return

  let j_in = PinHeader(n: 2, i_rated: 1A) { pin: [gnd, v5] }
  let ldo = Ap2112k33() { vin: v5, vout: v3, gnd: gnd, en: v5 }
  let c1 = Capacitor(value: 1µF) { a: v5, b: gnd }
  let c2 = Capacitor(value: 1µF) { a: v3, b: gnd }
  let c3 = Capacitor(value: 10µF) { a: v3, b: gnd }
  let r_led = Resistor(value: 1kΩ) { a: v3, b: led.anode }
  let led = LtstC191kgkt() { cathode: gnd }
  let j_out = PinHeader(n: 2, i_rated: 1A) { pin: [gnd, v3] }
}
