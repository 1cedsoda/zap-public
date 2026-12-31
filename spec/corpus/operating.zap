// --- case: divider
/// Section 9.9: a divider from a source that the design states.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Capacitor}
use std::model::holds

module Main() {
  net vin is Supply
  net out
  net gnd is Return
  holds(vin, gnd, 5V ± 5%)
  let r1 = Resistor(value: 20kΩ ± 1%) { a: vin, b: out }
  let r2 = Resistor(value: 10kΩ ± 1%) { a: out, b: gnd }
  let c1 = Capacitor(value: 100nF) { a: out, b: gnd }
}

// --- case: ldo
/// A regulator from a plug that provides its supply, with a resistor, a stated load and a part without a model.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Capacitor, Led}
use std::parts::Ap2112k33
use std::model::draws

component Plug() {
  port vbus: Net
  port gnd: Net
  provide(vbus, voltage: 5V ± 5%)
}

module Main() {
  net vin is Supply
  net v3 is Supply
  net lit
  net gnd is Return
  let j1 = Plug() { vbus: vin, gnd: gnd }
  let u1 = Ap2112k33() { vin: vin, vout: v3, gnd: gnd, en: vin }
  let c1 = Capacitor(value: 1µF) { a: v3, b: gnd }
  let r1 = Resistor(value: 330Ω ± 1%) { a: v3, b: gnd }
  let r2 = Resistor(value: 1kΩ ± 1%) { a: v3, b: lit }
  let d1 = Led(color: Red) { anode: lit, cathode: gnd }
  draws(v3, gnd, 20mA .. 50mA)
}

// --- case: models
/// Every model of `std::model` in a part of the project.
use std::units::*
use std::electrical::*
use std::model::*

component Reference() {
  port vin: Net
  port vout: Net
  port gnd: Net
  port nr: Net
  regulates(vin, vout, gnd, voltage: 2.5V ± 0.1%, quiescent: 1mA, dropout: 200mV, limit: 10mA)
  blocks(nr, gnd)
}

component Heater() {
  port a: Net
  port b: Net
  resists(a, b, 1kΩ ± 10%)
}

module Main() {
  net v5 is Supply
  net v25
  net nr
  net gnd is Return
  holds(v5, gnd, 5V)
  let u1 = Reference() { vin: v5, vout: v25, gnd: gnd, nr: nr }
  let h1 = Heater() { a: v25, b: gnd }
  draws(v25, gnd, 2mA)
}
