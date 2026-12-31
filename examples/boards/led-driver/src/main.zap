// Three strings of LEDs at 350 mA from 24 V, each dimmed by a signal of 3.3 V or 5 V.
use std::units::*
use std::electrical::*
use std::design::*
use std::connector::PinHeader
use std::mech::MountingHole
use shop::parts::{Wj500v, Rvt1v101}
use ./channel::Channel

board Main() {
  net vin is Supply { voltage: 24V ± 5% }
  net gnd is Return
  port pwm: [Net; 3]

  let j_in = Wj500v() { pin: [vin, gnd] }
  let c_bulk = Rvt1v101() { pos: vin, neg: gnd }
  purpose(c_bulk, Bulk(vin))

  let ch: [Channel; 3] = Channel(i_led: 350mA) { vin: vin, gnd: gnd, pwm: pwm }
  let j_led: [Wj500v; 3] = Wj500v() { pin[0]: ch.anode, pin[1]: ch.cathode }
  let j_pwm = PinHeader(n: 4, i_rated: 1A) { pin: [gnd, pwm[0], pwm[1], pwm[2]] }
  let hole: [MountingHole; 4] = MountingHole()

}
