use std::units::*
use std::electrical::Net
use std::passive::Resistor

board Main() {
  // Interface
  port vin: Net
  port vout: Net
  port gnd: Net

  // Content
  let r_top = Resistor(value: 10kΩ ± 1%, package: Chip(I0603))
  let r_bottom = Resistor(value: 10kΩ ± 1%, package: Chip(I0603))

  // Wiring
  connect vin, r_top.a
  connect r_top.b, vout
  connect vout, r_bottom.a
  connect r_bottom.b, gnd

  // Rules
  assert r_bottom.value / (r_top.value + r_bottom.value) in 0.48..0.52
}
