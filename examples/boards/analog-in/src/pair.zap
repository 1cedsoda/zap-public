/// Two inputs of 0 V to 10 V on one header: divider, filter and follower for each.
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::{Resistor, Capacitor}
use std::connector::PinHeader
use std::package::*
use ./tlv9062::Tlv9062

module Pair() {
  port v3: Net
  port gnd: Net
  port out: [Net; 2]

  net input: [Net; 2]
  net low: [Net; 2]

  let j_in = PinHeader(n: 3, i_rated: 1A) { pin: [input[0], gnd, input[1]] }
  // 10 V become 3.2 V.
  let r_high: [Resistor; 2] = Resistor(value: 100kΩ ± 1%, package: Chip(I0402)) { a: input, b: low }
  let r_low: [Resistor; 2] = Resistor(value: 47kΩ ± 1%, package: Chip(I0402)) { a: low, b: gnd }
  // Below the amplifier, on the other side: 50 Hz with the divider.
  let c_filter: [Capacitor; 2] = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) {
    a: low, b: gnd,
  }
  let amp = Tlv9062() { v_pos: v3, v_neg: gnd }
  connect amp.ch.in_p, low
  connect amp.ch.in_n, out
  connect amp.ch.out, out
  let c_amp = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: v3, b: gnd }
  purpose(c_amp, Decoupling(amp.v_pos))

  /// Out over in.
  out gain: Ratio = r_low[0].value / (r_low[0].value + r_high[0].value)
  assert 10V * gain <= 3.3V
}
