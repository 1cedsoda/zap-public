// --- case: ok
// An argument beats a binding, an inner binding beats an outer one, a binding beats the declaration value.
use std::units::*
use std::electrical::*
use std::iface::Power
use std::passive::Resistor

module Load(ambient rail: Power, ambient size: Resistance = 1kΩ) {
  let r = Resistor(value: size) { a: rail.vcc, b: rail.gnd }
}
module Group() {
  let deep = Load()
}
module Main() {
  net v3
  net v5
  net gnd
  let p3 = Power { vcc: v3, gnd: gnd }
  let p5 = Power { vcc: v5, gnd: gnd }
  with rail: p3
  let a = Load()
  let b = Load(rail: p5, size: 3kΩ)
  with rail: p5 {
    with size: 2kΩ { let c = Load() }
    let d = Group()
  }
}

// --- case: unbound
use std::electrical::*
use std::units::*
use std::iface::Power
use std::passive::Resistor

module Load(ambient rail: Power) {
  let r = Resistor(value: 1kΩ) { a: rail.vcc, b: rail.gnd }
}
module Main() {
  let a = Load() //~ error ambient.unbound
}

// --- case: wrong_type
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Load(ambient size: Resistance) {
  port a: Net
  let r = Resistor(value: size) { a: a, b: a }
}
module Main() {
  net x
  with size: 3V //~ error type.mismatch
  let l = Load() { a: x }
}

// --- case: no_name
// A binding creates no name in scope.
use std::units::*
module Main() {
  with size: 1kΩ
  assert size == 1kΩ //~ error name.unresolved
}
