// Two brushed DC motors from a 12 V or 24 V supply, each on an H-bridge with its own current limit. The logic comes from
// another board over a five-pin header.
use std::units::*
use std::electrical::*
use std::passive::Resistor
use std::connector::PinHeader
use std::package::*
use std::mech::MountingHole
use std::parts::LtstC191kgkt
use shop::parts::Wj500v
use ./channel::Channel

board Main() {
  // From the other board: high and low drive forward, low and high backward, both high brake.
  port in1: [Net; 2]
  port in2: [Net; 2]
  net vm is Supply { voltage: 10V .. 26V }
  net gnd is Return

  let j_supply = Wj500v() { pin: [vm, gnd] }
  let ch: [Channel; 2] = Channel() { vm: vm, gnd: gnd, in1: in1, in2: in2 }
  let j_logic = PinHeader(n: 5, i_rated: 1A) {
    pin: [gnd, in1[0], in2[0], in1[1], in2[1]],
  }

  // Lit while there is a supply: 1 mA to 2.5 mA.
  let led = LtstC191kgkt() { cathode: gnd }
  let r_led = Resistor(value: 10kΩ ± 5%, package: Chip(I0805)) { a: vm, b: led.anode }

  let hole: [MountingHole; 4] = MountingHole()
}
